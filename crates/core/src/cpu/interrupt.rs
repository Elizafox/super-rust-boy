// SPDX-License-Identifier: Unlicense

use super::{AccessKind, Bus, Cpu, CpuError, Cycle, HardwareModel, Phase};
use crate::{InterruptEnableDelay, InterruptEntryPhase, InterruptView, ppu::STAT_IRQ};

const TIMER_IRQ: u8 = 0x04;
const SERIAL_IRQ: u8 = 0x08;

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(super) enum EnableDelay {
    Idle,
    Armed,
    Finishing,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
pub(super) enum InterruptEntry {
    Wait,
    PushHigh,
    PushLow { enable: u8 },
    Vector { target: u16, deferred_ack: u8 },
}

impl Cpu {
    pub(crate) fn inspect_interrupts(&self, bus: &Bus) -> InterruptView {
        let entry = match self.phase {
            Phase::Interrupt(InterruptEntry::Wait) => Some(InterruptEntryPhase::Wait),
            Phase::Interrupt(InterruptEntry::PushHigh) => Some(InterruptEntryPhase::PushHigh),
            Phase::Interrupt(InterruptEntry::PushLow { enable }) => {
                Some(InterruptEntryPhase::PushLow { sampled_ie: enable })
            }
            Phase::Interrupt(InterruptEntry::Vector {
                target,
                deferred_ack,
            }) => Some(InterruptEntryPhase::Vector {
                target,
                deferred_ack,
            }),
            _ => None,
        };
        InterruptView {
            ime: self.regs.ime,
            enable_delay: match self.enable_delay {
                EnableDelay::Idle => InterruptEnableDelay::Idle,
                EnableDelay::Armed => InterruptEnableDelay::Armed,
                EnableDelay::Finishing => InterruptEnableDelay::Finishing,
            },
            ie: bus.interrupt_enable(),
            flags: bus.interrupt_flags(),
            pending: bus.pending_interrupts(),
            entry,
        }
    }

    pub(super) fn disable_interrupts(&mut self) {
        self.regs.ime = false;
        self.enable_delay = EnableDelay::Idle;
    }

    pub(super) fn schedule_enable(&mut self) {
        // A second EI cannot push back the enable scheduled by the first.
        if !self.regs.ime && matches!(self.enable_delay, EnableDelay::Idle) {
            self.enable_delay = EnableDelay::Armed;
        }
    }

    pub(super) fn finish_instruction(&mut self) {
        if matches!(self.enable_delay, EnableDelay::Finishing) {
            self.regs.ime = true;
            self.enable_delay = EnableDelay::Idle;
        }
    }

    pub(super) fn fetch_boundary(
        &mut self,
        bus: &mut Bus,
        model: HardwareModel,
    ) -> Result<(Phase, Cycle), CpuError> {
        let halted = matches!(self.phase, Phase::Halted);
        // The DMG timer and DMG/MGB serial requests can set IF at the
        // start of this cycle, after the HALT wake latch has sampled.
        // A running CPU still sees the request on the normal fetch path.
        let mut wake_mask = u8::MAX;
        if halted {
            let pending = bus.pending_interrupts();
            if model.is_dmg_b() && pending & TIMER_IRQ == 0 {
                wake_mask &= !TIMER_IRQ;
            }
            if (model.is_dmg_b() || model == HardwareModel::Mgb) && pending & SERIAL_IRQ == 0 {
                wake_mask &= !SERIAL_IRQ;
            }
        }

        let cycle = bus.begin_machine_cycle();
        if halted {
            if bus.pending_interrupts() & wake_mask == 0 {
                let sample_irq = bus.dmg_irq_near(1);
                if sample_irq != 0 {
                    let (opcode, cycle) =
                        bus.finish_dmg_irq_halt(self.regs.pc, self.regs.ime, sample_irq, cycle);
                    return match opcode {
                        Some(_) if self.regs.ime => Ok(self.commit_interrupt(self.regs.pc, cycle)),
                        Some(opcode) => self.decode_fetched(opcode, cycle, true),
                        None => Ok((Phase::Halted, cycle)),
                    };
                }

                // The early LY=0 comparison on line 153 can release CGB
                // HALT during this idle cycle without another idle cycle.
                let sample_ly_zero = bus.cgb_ly_zero_irq_near();
                // System clocks keep running, but OAM DMA shares the halted CPU clock.
                let cycle = bus.finish_halted(cycle, model == HardwareModel::Mgb);
                let phase = if sample_ly_zero && bus.pending_interrupts() & STAT_IRQ != 0 {
                    Phase::Fetch
                } else {
                    Phase::Halted
                };
                return Ok((phase, cycle));
            }

            if bus.is_cgb() {
                // CGB spends the wake cycle idle before fetching or entering
                // the interrupt, even in DMG compatibility mode.
                return Ok((Phase::Fetch, bus.finish_halted(cycle, false)));
            }
        }

        self.fetch_or_interrupt(bus, cycle)
    }

    pub(super) fn fetch_or_interrupt(
        &mut self,
        bus: &mut Bus,
        cycle: Cycle,
    ) -> Result<(Phase, Cycle), CpuError> {
        if self.regs.ime {
            if bus.pending_interrupts() != 0 {
                return Ok(self.start_interrupt(bus, cycle, self.regs.pc));
            }

            let sample_irq = bus.dmg_irq_near(3);
            if sample_irq != 0 {
                let (opcode, cycle, dispatch) =
                    bus.finish_dmg_irq_fetch(self.regs.pc, sample_irq, cycle);

                return if dispatch {
                    Ok(self.commit_interrupt(self.regs.pc, cycle))
                } else {
                    self.decode_fetched(opcode, cycle, true)
                };
            }
        }

        self.accept_opcode(bus, cycle, true)
    }

    pub(super) fn enter_halt(&mut self, bus: &mut Bus) -> Result<(Phase, Cycle), CpuError> {
        let cycle = bus.begin_machine_cycle();
        let pending = bus.pending_interrupts() != 0;
        self.finish_instruction(); // EI; HALT matures the pending enable here.
        if pending {
            if self.regs.ime {
                // The interrupt takes over HALT's fetch, which did not increment PC.
                Ok(self.start_interrupt(bus, cycle, self.regs.pc.wrapping_sub(1)))
            } else {
                // HALT bug: accept the opcode but leave PC on its byte.
                self.accept_opcode(bus, cycle, false)
            }
        } else {
            // Normal HALT performs a discarded read before going to sleep.
            let (_, cycle) = bus.finish_read(AccessKind::Read, self.regs.pc, false, cycle);

            Ok((Phase::Halted, cycle))
        }
    }

    fn accept_opcode(
        &mut self,
        bus: &mut Bus,
        cycle: Cycle,
        increment_pc: bool,
    ) -> Result<(Phase, Cycle), CpuError> {
        let (opcode, cycle) =
            bus.finish_read(AccessKind::Opcode, self.regs.pc, increment_pc, cycle);

        self.decode_fetched(opcode, cycle, increment_pc)
    }

    pub(super) fn accept_speed_switch_prefetch(
        &mut self,
        bus: &mut Bus,
        cycle: Cycle,
        opcode: u8,
    ) -> Result<(Phase, Cycle), CpuError> {
        if self.regs.ime && bus.pending_interrupts() != 0 {
            self.disable_interrupts();
            return Ok((
                Phase::Interrupt(InterruptEntry::Wait),
                bus.finish_idle(cycle),
            ));
        }

        self.decode_fetched(opcode, bus.finish_idle(cycle), true)
    }

    // Keep the completed bus cycle in the fetch caller while the opcode is decoded.
    #[inline]
    fn decode_fetched(
        &mut self,
        opcode: u8,
        cycle: Cycle,
        increment_pc: bool,
    ) -> Result<(Phase, Cycle), CpuError> {
        if matches!(self.enable_delay, EnableDelay::Armed) {
            self.enable_delay = EnableDelay::Finishing;
        }
        let address = self.regs.pc;
        if increment_pc {
            self.regs.pc = address.wrapping_add(1);
        }
        if let Some(next) = self.decode(opcode) {
            Ok((next, cycle))
        } else {
            let error = CpuError {
                opcode: u16::from(opcode),
                address,
            };
            self.phase = Phase::Fault(error);
            Err(error)
        }
    }

    fn start_interrupt(&mut self, bus: &mut Bus, cycle: Cycle, return_pc: u16) -> (Phase, Cycle) {
        // Interrupt entry replaces decoding the prefetched opcode. The read
        // still goes to the bus, but is not an executed instruction.
        let cycle = bus.finish_interrupt_fetch(self.regs.pc, cycle);
        self.commit_interrupt(return_pc, cycle)
    }

    fn commit_interrupt(&mut self, return_pc: u16, cycle: Cycle) -> (Phase, Cycle) {
        self.regs.pc = return_pc;
        self.disable_interrupts();
        (Phase::Interrupt(InterruptEntry::Wait), cycle)
    }

    pub(super) fn interrupt_cycle(
        &mut self,
        bus: &mut Bus,
        entry: InterruptEntry,
    ) -> (Phase, Cycle) {
        let (next, cycle) = match entry {
            InterruptEntry::Wait => {
                let cycle = bus.idle_with_idu(self.regs.sp);
                self.regs.sp = self.regs.sp.wrapping_sub(1);
                (InterruptEntry::PushHigh, cycle)
            }
            InterruptEntry::PushHigh => {
                let [high, _] = self.regs.pc.to_be_bytes();
                let cycle = bus.write(self.regs.sp, high);
                self.regs.sp = self.regs.sp.wrapping_sub(1);
                // IE is sampled after the high push. A stack wrapping into
                // IE here can redirect or cancel dispatch; the low push cannot.
                (
                    InterruptEntry::PushLow {
                        enable: bus.interrupt_enable(),
                    },
                    cycle,
                )
            }
            InterruptEntry::PushLow { enable } => {
                let [_, low] = self.regs.pc.to_be_bytes();
                let address = self.regs.sp;
                let cycle = bus.begin_machine_cycle();
                let flags_before_write = bus.interrupt_flags();
                let cycle = bus.finish_write(address, low, cycle);
                // A low push into IF updates the register, but arbitration
                // sees the requests latched before that write.
                let flags = if address == 0xff0f {
                    flags_before_write
                } else {
                    bus.interrupt_flags()
                };
                let pending = enable & flags;
                // Lowest set bit wins. A zero mask has no representable bit.
                let selected = 1u8.checked_shl(pending.trailing_zeros()).unwrap_or(0);
                let deferred_ack = if bus.is_cgb() {
                    selected
                } else {
                    bus.acknowledge_interrupt(selected);
                    0
                };
                let target = match selected {
                    0x01 => 0x0040,
                    0x02 => 0x0048,
                    TIMER_IRQ => 0x0050,
                    SERIAL_IRQ => 0x0058,
                    0x10 => 0x0060,
                    _ => 0x0000, // IE can cancel entry after it has started.
                };
                (
                    InterruptEntry::Vector {
                        target,
                        deferred_ack,
                    },
                    cycle,
                )
            }
            InterruptEntry::Vector {
                target,
                deferred_ack,
            } => {
                let cycle = bus.finish_interrupt_vector(deferred_ack);
                self.regs.pc = target;
                return (Phase::Fetch, cycle);
            }
        };
        (Phase::Interrupt(next), cycle)
    }
}
