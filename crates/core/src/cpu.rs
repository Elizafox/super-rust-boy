// SPDX-License-Identifier: Unlicense

mod alu;
mod decode;
mod interrupt;
mod power;
mod registers;

use crate::{AccessKind, CpuError, Cycle, HardwareModel, bus::Bus, ppu::CgbStop};
use alu::{Alu, Modify};
use interrupt::{EnableDelay, InterruptEntry};
pub use registers::CpuRegisters;
use registers::{Pair, Reg};

const Z: u8 = 0x80;
const N: u8 = 0x40;
const H: u8 = 0x20;
const C: u8 = 0x10;

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum Operand {
    Register(Reg),
    AtHl,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum Address {
    Direct(u16),
    HlIncrement,
    HlDecrement,
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum ByteOp {
    Load(Operand),
    Alu(Alu),
    HighLoad,
    HighStore,
    Relative(bool),
    SpOffset { to_sp: bool },
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum WordOp {
    LoadPair(Pair),
    LoadA,
    StoreA,
    StoreSp,
    Jump(bool),
    Call(bool),
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum ReadOp {
    Load(Reg),
    Alu(Alu),
    Modify(Modify),
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum PopOp {
    Pair(Pair),
    Return { enable_interrupts: bool },
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum Internal {
    SetPair(Pair, u16),
    AdjustPair(Pair, i16),
    AddHl(Pair),
    SpOffset(Pair, u8),
    Branch {
        target: u16,
        enable_interrupts: bool,
    },
    ConditionalReturn(bool),
}

#[derive(Clone, Copy, bincode::Encode, bincode::Decode)]
enum Phase {
    ResetRelease,
    Fetch,
    HaltEntry,
    Halted,
    StopEntry,
    Stopped,
    SpeedSwitch(u16),
    Interrupt(InterruptEntry),
    Prefix,
    Byte(ByteOp),
    WordLow(WordOp),
    WordHigh(WordOp, u8),
    Read(Address, ReadOp),
    Write(Address, u8),
    WriteSp(u16),
    Idle(Internal),
    SpOffsetDelay(u8),
    PushIdle { value: u16, target: Option<u16> },
    PushHigh { value: u16, target: Option<u16> },
    PushLow { low: u8, target: Option<u16> },
    PopLow(PopOp),
    PopHigh(PopOp, u8),
    Fault(CpuError),
    // Appended so existing save states retain their phase tags.
    SpeedSwitchHdma { left: u16, opcode: u8 },
    SpeedSwitchWithHdma { left: u16, hblank_at_stop: bool },
    StopDmaRelease,
    CgbStopped(CgbStop),
}

/// The CPU's current position in execution, sampled between machine cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuExecutionState {
    /// At the next instruction address, before decoding or interrupt arbitration.
    InstructionBoundary,
    /// An instruction has started but still has machine cycles to execute.
    Instruction,
    InterruptEntry,
    ResetRelease,
    Halted,
    Stopped,
    SpeedSwitch,
    Faulted,
}

#[derive(bincode::Encode, bincode::Decode)]
pub(crate) struct Cpu {
    pub(crate) regs: CpuRegisters,
    phase: Phase,
    enable_delay: EnableDelay,
}

impl Cpu {
    pub(crate) fn execution_state(&self) -> CpuExecutionState {
        match self.phase {
            Phase::Fetch => CpuExecutionState::InstructionBoundary,
            Phase::Interrupt(_) => CpuExecutionState::InterruptEntry,
            Phase::ResetRelease => CpuExecutionState::ResetRelease,
            Phase::Halted => CpuExecutionState::Halted,
            Phase::Stopped | Phase::CgbStopped(_) => CpuExecutionState::Stopped,
            Phase::SpeedSwitchHdma { left: 0, .. } => CpuExecutionState::InstructionBoundary,
            Phase::SpeedSwitch(_)
            | Phase::SpeedSwitchHdma { .. }
            | Phase::SpeedSwitchWithHdma { .. } => CpuExecutionState::SpeedSwitch,
            Phase::Fault(_) => CpuExecutionState::Faulted,
            _ => CpuExecutionState::Instruction,
        }
    }

    pub(crate) fn valid_state(&self, model: HardwareModel) -> bool {
        self.regs.f & 0xf == 0
            && match self.phase {
                Phase::CgbStopped(_) => model.is_cgb(),
                Phase::SpeedSwitchHdma { left, .. } => left <= power::SPEED_SWITCH_CYCLES,
                Phase::SpeedSwitch(left) | Phase::SpeedSwitchWithHdma { left, .. } => {
                    (1..=power::SPEED_SWITCH_CYCLES).contains(&left)
                }
                Phase::Read(
                    _,
                    ReadOp::Modify(
                        Modify::Rotate(bit)
                        | Modify::Bit(bit)
                        | Modify::Reset(bit)
                        | Modify::Set(bit),
                    ),
                ) => bit < 8,
                _ => true,
            }
    }

    pub(crate) fn power_on() -> Self {
        Self {
            regs: CpuRegisters::default(),
            phase: Phase::ResetRelease,
            enable_delay: EnableDelay::Idle,
        }
    }

    pub(crate) fn skip_boot(model: HardwareModel, header_checksum: u8) -> Self {
        let regs = match model {
            HardwareModel::Dmg0 => CpuRegisters {
                a: 0x01,
                b: 0xff,
                c: 0x13,
                e: 0xc1,
                h: 0x84,
                l: 0x03,
                ..CpuRegisters::default()
            },
            HardwareModel::Dmg | HardwareModel::DmgB | HardwareModel::Mgb | HardwareModel::Mgl => {
                CpuRegisters {
                    a: if matches!(model, HardwareModel::Mgb | HardwareModel::Mgl) {
                        0xff
                    } else {
                        1
                    },
                    // The final checksum addition sets H and C together unless the
                    // checksum byte was zero. Keep the generic model's old preset.
                    f: Z | if header_checksum != 0 || model == HardwareModel::Dmg {
                        H | C
                    } else {
                        0
                    },
                    c: 0x13,
                    e: 0xd8,
                    h: 0x01,
                    l: 0x4d,
                    ..CpuRegisters::default()
                }
            }
            HardwareModel::Sgb | HardwareModel::Sgb2 => CpuRegisters {
                a: if model == HardwareModel::Sgb { 1 } else { 0xff },
                c: 0x14,
                h: 0xc0,
                l: 0x60,
                ..CpuRegisters::default()
            },
            HardwareModel::Cgb
            | HardwareModel::Cgb0
            | HardwareModel::CgbB
            | HardwareModel::CgbC
            | HardwareModel::CgbD
            | HardwareModel::CgbE => CpuRegisters {
                a: 0x11,
                f: Z,
                d: 0xff,
                e: 0x56,
                l: 0x0d,
                ..CpuRegisters::default()
            },
        };
        Self {
            regs: CpuRegisters {
                sp: 0xfffe,
                pc: 0x0100,
                ..regs
            },
            phase: Phase::Fetch,
            enable_delay: EnableDelay::Idle,
        }
    }

    fn address(&mut self, mode: Address) -> u16 {
        let delta = match mode {
            Address::Direct(address) => return address,
            Address::HlIncrement => 1,
            Address::HlDecrement => -1,
        };
        let hl = self.pair(Pair::Hl);
        self.set_pair(Pair::Hl, hl.wrapping_add_signed(delta));
        hl
    }

    fn at_hl(&self) -> Address {
        Address::Direct(self.pair(Pair::Hl))
    }

    fn fetch(&mut self, bus: &mut Bus, kind: AccessKind) -> (u8, Cycle) {
        let result = bus.read_with_idu(kind, self.regs.pc);
        self.regs.pc = self.regs.pc.wrapping_add(1);
        result
    }

    fn pop_byte(&mut self, bus: &mut Bus, first: bool) -> (u8, Cycle) {
        // The first read also drives SP through the IDU. The second read
        // increments SP without the additional external drive.
        let result = if first {
            bus.read_with_idu(AccessKind::Read, self.regs.sp)
        } else {
            bus.read(AccessKind::Read, self.regs.sp)
        };
        self.regs.sp = self.regs.sp.wrapping_add(1);
        result
    }

    fn branch(target: u16) -> Phase {
        Phase::Idle(Internal::Branch {
            target,
            enable_interrupts: false,
        })
    }

    fn call(&self, target: u16) -> Phase {
        Phase::PushIdle {
            value: self.regs.pc,
            target: Some(target),
        }
    }

    fn load_byte(&mut self, to: Operand, value: u8) -> Phase {
        match to {
            Operand::Register(reg) => {
                *self.reg_mut(reg) = value;
                Phase::Fetch
            }
            Operand::AtHl => Phase::Write(self.at_hl(), value),
        }
    }

    fn apply_byte(&mut self, op: ByteOp, value: u8) -> Phase {
        match op {
            ByteOp::Load(to) => self.load_byte(to, value),
            ByteOp::Alu(op) => {
                self.alu(op, value);
                Phase::Fetch
            }
            ByteOp::HighLoad => Phase::Read(
                Address::Direct(0xff00 | u16::from(value)),
                ReadOp::Load(Reg::A),
            ),
            ByteOp::HighStore => {
                Phase::Write(Address::Direct(0xff00 | u16::from(value)), self.regs.a)
            }
            ByteOp::Relative(true) => {
                let offset = i8::from_ne_bytes([value]);
                Self::branch(self.regs.pc.wrapping_add_signed(i16::from(offset)))
            }
            ByteOp::Relative(false) => Phase::Fetch,
            ByteOp::SpOffset { to_sp: true } => Phase::SpOffsetDelay(value),
            ByteOp::SpOffset { to_sp: false } => Phase::Idle(Internal::SpOffset(Pair::Hl, value)),
        }
    }

    fn apply_word(&mut self, op: WordOp, value: u16) -> Phase {
        match op {
            WordOp::LoadPair(pair) => {
                self.set_pair(pair, value);
                Phase::Fetch
            }
            WordOp::LoadA => Phase::Read(Address::Direct(value), ReadOp::Load(Reg::A)),
            WordOp::StoreA => Phase::Write(Address::Direct(value), self.regs.a),
            WordOp::StoreSp => Phase::WriteSp(value),
            WordOp::Jump(true) => Self::branch(value),
            WordOp::Call(true) => self.call(value),
            WordOp::Jump(false) | WordOp::Call(false) => Phase::Fetch,
        }
    }

    fn internal(&mut self, op: Internal) -> Phase {
        match op {
            Internal::SetPair(pair, value) => self.set_pair(pair, value),
            Internal::AdjustPair(pair, delta) => {
                self.set_pair(pair, self.pair(pair).wrapping_add_signed(delta));
            }
            Internal::AddHl(pair) => self.add_hl(pair),
            Internal::SpOffset(pair, offset) => self.sp_offset(pair, offset),
            Internal::Branch {
                target,
                enable_interrupts,
            } => {
                self.regs.pc = target;
                self.regs.ime |= enable_interrupts;
            }
            Internal::ConditionalReturn(true) => {
                return Phase::PopLow(PopOp::Return {
                    enable_interrupts: false,
                });
            }
            Internal::ConditionalReturn(false) => {}
        }
        Phase::Fetch
    }

    /// Whether the CPU is HALTed for DMA arbitration, or None if DMA cannot run this cycle.
    pub(crate) fn vram_dma_halt_state(&self, bus: &Bus) -> Option<bool> {
        use Phase::*;
        (!matches!(self.phase, Stopped | CgbStopped(_) | Fault(_))).then(|| {
            matches!(self.phase, SpeedSwitchWithHdma { .. })
                || (matches!(self.phase, Halted | HaltEntry | SpeedSwitch(_))
                || matches!(self.phase, SpeedSwitchHdma { left: 1.., .. } if !bus.is_double_speed()))
                && bus.pending_interrupts() == 0
        })
    }

    fn arbitrate_vram_dma(&mut self, bus: &mut Bus) -> Option<Cycle> {
        use Phase::*;
        if matches!(self.phase, SpeedSwitchHdma { .. }) {
            return None;
        }
        let halted = self.vram_dma_halt_state(bus)?;
        let hdma_before_switch = matches!(self.phase, StopEntry)
            && bus.speed_switch_armed()
            && bus.speed_switch_hdma_pending();
        let cycle = bus.step_vram_dma(halted)?;
        if hdma_before_switch && !bus.speed_switch_hdma_pending() {
            // The CPU gets the bus back at the old speed before it
            // samples STOP's padding and releases the clock switch.
            self.phase = StopDmaRelease;
        }
        Some(cycle)
    }

    pub(crate) fn step(&mut self, bus: &mut Bus, model: HardwareModel) -> Result<Cycle, CpuError> {
        use Phase::*;
        if bus.vram_dma_needs_arbitration()
            && let Some(cycle) = self.arbitrate_vram_dma(bus)
        {
            return Ok(cycle);
        }
        let (next, cycle) = match self.phase {
            // Once the clock is ready, the divider runs for one M-cycle
            // before the CPU releases HALT and fetches the first boot opcode.
            ResetRelease => (Fetch, bus.idle()),
            Fetch | Halted => {
                // Commit the fetch result here to avoid copying it through
                // the shared multi-cycle instruction path on every opcode.
                let (next, cycle) = self.fetch_boundary(bus, model)?;
                self.advance_phase(next);
                return Ok(cycle);
            }
            HaltEntry => self.enter_halt(bus)?,
            StopDmaRelease => (StopEntry, bus.idle()),
            StopEntry => self.enter_stop(bus)?,
            // Older CGB states froze the beam during STOP and stored no gates.
            Stopped => self.stop_wait(bus, bus.cgb_stop())?,
            CgbStopped(stop) => self.stop_wait(bus, Some(stop))?,
            SpeedSwitch(left) => Self::speed_switch_wait(bus, left, None),
            SpeedSwitchWithHdma {
                left,
                hblank_at_stop,
            } => Self::speed_switch_wait(bus, left, Some(hblank_at_stop)),
            SpeedSwitchHdma { left, opcode } => self.speed_switch_hdma_wait(bus, left, opcode)?,
            Interrupt(entry) => self.interrupt_cycle(bus, entry),
            Prefix => {
                let (opcode, cycle) = self.fetch(bus, AccessKind::Opcode);
                (self.decode_cb(opcode), cycle)
            }
            Byte(op) => {
                let (value, cycle) = self.fetch(bus, AccessKind::Read);
                (self.apply_byte(op, value), cycle)
            }
            WordLow(op) => {
                let (low, cycle) = self.fetch(bus, AccessKind::Read);
                (WordHigh(op, low), cycle)
            }
            WordHigh(op, low) => {
                let (high, cycle) = self.fetch(bus, AccessKind::Read);
                (self.apply_word(op, u16::from_le_bytes([low, high])), cycle)
            }
            Read(mode, op) => {
                let address = self.address(mode);
                let (value, cycle) = match mode {
                    Address::Direct(_) => bus.read(AccessKind::Read, address),
                    Address::HlIncrement | Address::HlDecrement => {
                        bus.read_with_idu(AccessKind::Read, address)
                    }
                };
                let next = match op {
                    ReadOp::Load(reg) => {
                        *self.reg_mut(reg) = value;
                        Fetch
                    }
                    ReadOp::Alu(op) => {
                        self.alu(op, value);
                        Fetch
                    }
                    ReadOp::Modify(op) => match self.modify(op, value) {
                        Some(value) => Write(Address::Direct(address), value),
                        None => Fetch,
                    },
                };
                (next, cycle)
            }
            Write(mode, value) => (Fetch, bus.write(self.address(mode), value)),
            WriteSp(address) => {
                let [low, high] = self.regs.sp.to_le_bytes();
                (
                    Write(Address::Direct(address.wrapping_add(1)), high),
                    bus.write(address, low),
                )
            }
            Idle(op) => {
                let cycle = match op {
                    Internal::AdjustPair(pair, _) => bus.idle_with_idu(self.pair(pair)),
                    _ => bus.idle(),
                };
                (self.internal(op), cycle)
            }
            SpOffsetDelay(offset) => (Idle(Internal::SpOffset(Pair::Sp, offset)), bus.idle()),
            PushIdle { value, target } => {
                let cycle = bus.idle_with_idu(self.regs.sp);
                self.regs.sp = self.regs.sp.wrapping_sub(1);
                (PushHigh { value, target }, cycle)
            }
            PushHigh { value, target } => {
                let [high, low] = value.to_be_bytes();
                let cycle = bus.write(self.regs.sp, high);
                self.regs.sp = self.regs.sp.wrapping_sub(1);
                (PushLow { low, target }, cycle)
            }
            PushLow { low, target } => {
                let cycle = bus.write(self.regs.sp, low);
                if let Some(target) = target {
                    self.regs.pc = target;
                }
                (Fetch, cycle)
            }
            PopLow(op) => {
                let (low, cycle) = self.pop_byte(bus, true);
                (PopHigh(op, low), cycle)
            }
            PopHigh(op, low) => {
                let (high, cycle) = self.pop_byte(bus, false);
                let value = u16::from_le_bytes([low, high]);
                let next = match op {
                    PopOp::Pair(pair) => {
                        self.set_pair(pair, value);
                        Fetch
                    }
                    PopOp::Return { enable_interrupts } => Idle(Internal::Branch {
                        target: value,
                        enable_interrupts,
                    }),
                };
                (next, cycle)
            }
            Fault(error) => return Err(error),
        };
        self.advance_phase(next);
        Ok(cycle)
    }

    fn advance_phase(&mut self, next: Phase) {
        if matches!(next, Phase::Fetch) {
            self.finish_instruction();
            // Fetch has no payload to copy at an instruction boundary.
            self.phase = Phase::Fetch;
        } else {
            self.phase = next;
        }
    }
}
