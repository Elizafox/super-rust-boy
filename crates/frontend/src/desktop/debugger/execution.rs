// SPDX-License-Identifier: Unlicense

use super_rust_boy_core::{
    AccessKind, CpuError, CpuExecutionState, Cycle, GameBoy, InterruptEntryPhase,
};

use super::{Debugger, MAX_STEP_CYCLES, Step, Stop, TRACE_CAPACITY, timing::SOURCES};

impl Debugger {
    pub(in crate::desktop) fn active(&self) -> bool {
        self.open
            || !self.breakpoints.is_empty()
            || !self.watchpoints.is_empty()
            || self.interrupt_breakpoints.contains(&true)
    }

    pub(in crate::desktop) fn resume(&mut self) {
        let stop = self.stop.take();
        self.skip_breakpoint = match stop {
            Some(Stop::Breakpoint(pc)) => Some(pc),
            _ => None,
        };

        self.skip_interrupt |= matches!(stop, Some(Stop::Interrupt { .. }));
    }

    pub(in crate::desktop) fn before_cycle(&mut self, gb: &GameBoy) -> bool {
        if self.check_interrupt_breakpoint(gb) {
            return true;
        }
        if !self.breakpoints.is_empty()
            && gb.cpu_execution_state() == CpuExecutionState::InstructionBoundary
        {
            let pc = gb.cpu_registers().pc;
            if self.skip_breakpoint != Some(pc) && self.breakpoints.contains(&pc) {
                self.stop_at(Stop::Breakpoint(pc));
                return true;
            }
        }

        false
    }

    fn interrupt_breakpoint(&self, gb: &GameBoy) -> Option<Stop> {
        if gb.cpu_execution_state() != CpuExecutionState::InterruptEntry
            || !self.interrupt_breakpoints.contains(&true)
        {
            return None;
        }

        let InterruptEntryPhase::Vector { target, .. } = gb.inspect_timing().interrupts.entry?
        else {
            return None;
        };

        SOURCES
            .iter()
            .zip(self.interrupt_breakpoints)
            .find_map(|(&(source, vector), enabled)| {
                (enabled && vector == target).then_some(Stop::Interrupt { source, vector })
            })
    }

    fn check_interrupt_breakpoint(&mut self, gb: &GameBoy) -> bool {
        if !self.skip_interrupt
            && let Some(stop) = self.interrupt_breakpoint(gb)
        {
            self.stop_at(stop);
            return true;
        }

        false
    }

    pub(in crate::desktop) fn clock(&mut self, gb: &mut GameBoy) -> Result<Cycle, CpuError> {
        let started_mid_instruction = self.fetch_anchor.needs_boundary()
            && gb.cpu_execution_state() == CpuExecutionState::Instruction;
        let cycle = gb.step_machine_cycle()?;
        if let Some(access) = cycle.access
            && access.kind == AccessKind::Opcode
        {
            self.fetch_anchor.record(access, started_mid_instruction);
        }

        if let Some(byte) = cycle.serial {
            self.serial.record(byte);
        }

        if self.skip_breakpoint.is_some()
            && (cycle.access.is_some()
                || gb.cpu_execution_state() != CpuExecutionState::InstructionBoundary)
        {
            // A bus-less DMA cycle can leave the CPU on the same instruction
            // boundary. Keep the bypass until the CPU actually moves on.
            self.skip_breakpoint = None;
        }

        if self.skip_interrupt && gb.cpu_execution_state() != CpuExecutionState::InterruptEntry {
            // A DMA hold can leave the CPU at the vector phase for another cycle.
            self.skip_interrupt = false;
        }

        if self.active()
            && let Some(access) = cycle.access
        {
            if self.trace.len() == TRACE_CAPACITY {
                self.trace.pop_front();
            }

            self.trace.push_back(access);
            if self
                .watchpoints
                .get(&access.address)
                .is_some_and(|watch| watch.matches(access.kind))
            {
                self.stop_at(Stop::Watchpoint(access));
            }
        }

        Ok(cycle)
    }

    pub(in crate::desktop) fn stopped(&self) -> bool {
        self.stop.is_some()
    }

    pub(in crate::desktop) fn stop_fault(&mut self, error: CpuError) {
        self.stop_at(Stop::Fault(error));
    }

    pub(in crate::desktop) fn step(&mut self, gb: &mut GameBoy, step: Step, budget: u64) -> u64 {
        self.stop = None;
        self.skip_breakpoint = None;
        // A step from a dispatch stop must move past that dispatch. A step
        // reaching a new dispatch still honors the interrupt breakpoint.
        self.skip_interrupt = self.interrupt_breakpoint(gb).is_some();
        for count in 0..budget.min(MAX_STEP_CYCLES) {
            let start = gb.tick();
            let before = gb.cpu_execution_state();
            let cycle = match self.clock(gb) {
                Ok(cycle) => cycle,
                Err(error) => {
                    self.stop_fault(error);
                    return count + u64::from(gb.tick() != start);
                }
            };

            // A manual step generates sound state normally but does not play
            // samples from the paused machine or carry them into the next run.
            gb.take_monitored_audio_sample();
            let state = gb.cpu_execution_state();
            if self.stopped()
                || self.check_interrupt_breakpoint(gb)
                || step == Step::MachineCycle
                || matches!(
                    state,
                    CpuExecutionState::Halted | CpuExecutionState::Stopped
                )
                || state == CpuExecutionState::SpeedSwitch && before != state
                || state == CpuExecutionState::InstructionBoundary
                    && (before != state || cycle.access.is_some())
            {
                return count + 1;
            }
        }

        if budget >= MAX_STEP_CYCLES {
            self.stop_at(Stop::StepLimit);
        }

        budget.min(MAX_STEP_CYCLES)
    }

    fn stop_at(&mut self, stop: Stop) {
        self.stop = Some(stop);
        self.open();
    }
}
