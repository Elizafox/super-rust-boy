// SPDX-License-Identifier: Unlicense

use super::{AccessKind, Bus, Cpu, CpuError, Cycle, Phase};
use crate::ppu::CgbStop;

// Nintendo specifies approximately 16 ms to double and 32 ms back. Both
// correspond to $20000 T-cycles at the new speed, excluding entry phase details.
pub(super) const SPEED_SWITCH_CYCLES: u16 = 0x8000;

impl Cpu {
    pub(crate) fn is_stopped(&self) -> bool {
        matches!(self.phase, Phase::Stopped | Phase::CgbStopped(_))
    }

    pub(super) fn enter_stop(&mut self, bus: &mut Bus) -> Result<(Phase, Cycle), CpuError> {
        let tima_sample = bus.speed_switch_hdma_tima_sample();
        let cycle = bus.begin_machine_cycle();
        let wake = bus.joypad_wake_requested();
        let pending = bus.pending_interrupts() != 0;
        let cgb_stop = bus.cgb_stop();
        self.finish_instruction();

        if wake && pending {
            // STOP acts as a one-byte NOP. Its next byte is an ordinary fetch.
            return self.fetch_or_interrupt(bus, cycle);
        }

        let (padding, mut cycle) = if pending {
            // A pending request suppresses the padding fetch, even with IME off.
            (None, bus.finish_idle(cycle))
        } else {
            let (byte, cycle) = bus.finish_read(AccessKind::Read, self.regs.pc, true, cycle);
            (Some(byte), cycle)
        };
        // A request that becomes ready during the padding cycle takes the
        // bus at the switch. The byte already read is the next opcode.
        let collision = padding
            .filter(|_| !wake && bus.speed_switch_armed() && bus.speed_switch_hdma_pending());
        if padding.is_some() && collision.is_none() {
            self.regs.pc = self.regs.pc.wrapping_add(1);
        }

        let next = if wake {
            // A selected button is already down. Enter HALT without touching DIV.
            Phase::Halted
        } else if bus.speed_switch_armed() {
            let hblank_at_stop = bus.speed_switch_hdma_level();
            bus.switch_speed(&mut cycle, tima_sample);
            if !pending {
                bus.clock_speed_switch_gap();
            }
            if let Some(opcode) = collision {
                Phase::SpeedSwitchHdma {
                    left: SPEED_SWITCH_CYCLES,
                    opcode,
                }
            } else if pending {
                Phase::Fetch
            } else {
                Self::speed_switch_phase(SPEED_SWITCH_CYCLES, hblank_at_stop)
            }
        } else {
            bus.reset_divider(&mut cycle);
            cgb_stop.map_or(Phase::Stopped, Phase::CgbStopped)
        };

        Ok((next, cycle))
    }

    fn speed_switch_phase(left: u16, hblank_at_stop: Option<bool>) -> Phase {
        if let Some(hblank_at_stop) = hblank_at_stop {
            Phase::SpeedSwitchWithHdma {
                left,
                hblank_at_stop,
            }
        } else {
            Phase::SpeedSwitch(left)
        }
    }

    pub(super) fn speed_switch_wait(
        bus: &mut Bus,
        left: u16,
        hblank_at_stop: Option<bool>,
    ) -> (Phase, Cycle) {
        let cycle = bus.begin_machine_cycle();
        // As in ordinary CGB HALT, an interrupt releases the CPU only
        // after this idle cycle. It is not an opcode fetch.
        let waking = left == 1 || bus.pending_interrupts() != 0;
        let cycle = bus.finish_halted(cycle, false);
        let next = if waking {
            if let Some(hblank_at_stop) = hblank_at_stop {
                bus.wake_speed_switch_hdma(hblank_at_stop);
            }
            Phase::Fetch
        } else {
            Self::speed_switch_phase(left - 1, hblank_at_stop)
        };

        (next, cycle)
    }

    pub(super) fn speed_switch_hdma_wait(
        &mut self,
        bus: &mut Bus,
        left: u16,
        opcode: u8,
    ) -> Result<(Phase, Cycle), CpuError> {
        let ready = left == 0 || bus.pending_interrupts() != 0;
        // Switching to double speed copies within the pause. Switching back
        // holds the request until wake, then finishes it before decoding.
        if (bus.is_double_speed() || ready)
            && let Some(cycle) = bus.step_speed_switch_hdma()
        {
            return Ok((
                Phase::SpeedSwitchHdma {
                    left: left.saturating_sub(u16::from(bus.is_double_speed())),
                    opcode,
                },
                cycle,
            ));
        }

        let cycle = bus.begin_machine_cycle();
        if ready {
            return self.accept_speed_switch_prefetch(bus, cycle, opcode);
        }

        Ok((
            Phase::SpeedSwitchHdma {
                left: left - 1,
                opcode,
            },
            bus.finish_halted(cycle, false),
        ))
    }

    pub(super) fn stop_wait(
        &mut self,
        bus: &mut Bus,
        cgb_stop: Option<CgbStop>,
    ) -> Result<(Phase, Cycle), CpuError> {
        if bus.joypad_wake_requested() {
            let cycle = bus.begin_machine_cycle();
            self.fetch_or_interrupt(bus, cycle)
        } else {
            Ok((
                cgb_stop.map_or(Phase::Stopped, Phase::CgbStopped),
                bus.finish_stopped(Cycle::default(), cgb_stop),
            ))
        }
    }
}
