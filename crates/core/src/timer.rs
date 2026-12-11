// SPDX-License-Identifier: Unlicense

use crate::{HardwareModel, TimerReload, TimerView};

// Divider tap masks in TAC selector order. The counter is in CPU T-cycles.
const CLOCK_MASKS: [u16; 4] = [1 << 9, 1 << 3, 1 << 5, 1 << 7];
const ENABLE: u8 = 0x04;
const SERIAL_NORMAL_TAP: u16 = 1 << 7;
const SERIAL_FAST_TAP: u16 = 1 << 2;
const APU_TAP: u16 = 1 << 12;

pub(crate) struct DividerEdges {
    pub(crate) apu: bool,
    pub(crate) apu_rise: bool,
}

pub(crate) struct DividerEvents {
    pub(crate) timer_interrupt: bool,
    pub(crate) edges: DividerEdges,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, bincode::Encode, bincode::Decode)]
enum Reload {
    #[default]
    Idle,
    Pending,
    Loading,
}

#[derive(Default, bincode::Encode, bincode::Decode)]
pub(crate) struct Timer {
    divider: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    reload: Reload,
}

impl Timer {
    pub(crate) fn new(divider: u16) -> Self {
        Self {
            divider,
            ..Self::default()
        }
    }

    pub(crate) fn inspect(&self) -> TimerView {
        let mask = CLOCK_MASKS[usize::from(self.tac & 3)];
        TimerView {
            divider: self.divider,
            tima: self.tima(),
            tma: self.tma(),
            tac: self.tac(),
            enabled: self.tac & ENABLE != 0,
            tap: mask.trailing_zeros().to_le_bytes()[0],
            tap_high: self.divider & mask != 0,
            input_high: self.timer_signal(),
            reload: match self.reload {
                Reload::Idle => TimerReload::Idle,
                Reload::Pending => TimerReload::Pending,
                Reload::Loading => TimerReload::Loading,
            },
        }
    }

    /// Clocks the system counter once per CPU machine cycle.
    pub(crate) fn clock(&mut self, double_speed: bool) -> DividerEvents {
        // TIMA spends the overflow cycle at zero. The reload on the next
        // cycle stays active through the bus write phase.
        self.reload = match self.reload {
            Reload::Pending => {
                self.tima = self.tma;
                Reload::Loading
            }
            Reload::Idle | Reload::Loading => Reload::Idle,
        };

        let edges = self.change_divider(self.divider.wrapping_add(4), double_speed);
        DividerEvents {
            timer_interrupt: self.reload == Reload::Loading,
            edges,
        }
    }

    pub(crate) fn serial_clock_high(&self, fast: bool, native_cgb: bool) -> bool {
        // Native CGB observes its serial tap one M-cycle ahead of the
        // divider phase used by TIMA. CGB in DMG mode uses the DMG phase.
        let phase = self.divider.wrapping_add(if native_cgb { 4 } else { 0 });
        let mask = if fast {
            SERIAL_FAST_TAP
        } else {
            SERIAL_NORMAL_TAP
        };

        phase & mask != 0
    }

    pub(crate) fn div(&self) -> u8 {
        self.divider.to_be_bytes()[0]
    }

    pub(crate) fn apu_tap_high(&self, double_speed: bool) -> bool {
        self.divider & (APU_TAP << u8::from(double_speed)) != 0
    }

    /// A software reset can produce the same divider tap edge as a counter tick.
    pub(crate) fn reset_divider(&mut self, double_speed: bool) -> DividerEdges {
        self.change_divider(0, double_speed)
    }

    pub(crate) fn switch_tima_sample(&self) -> bool {
        self.timer_signal()
    }

    pub(crate) fn reset_divider_for_speed_switch(
        &mut self,
        model: HardwareModel,
        double_speed: bool,
        tima_sample: Option<bool>,
    ) -> DividerEdges {
        // Some taps can register a rise one M-cycle ahead of the reset.
        // CGB E samples the 65 and 16 kHz taps at the reset itself.
        // An armed HDMA on the double-to-normal path can latch the older
        // sample, from before the padding fetch, instead.
        let look_ahead = match self.tac & 3 {
            0 => false,
            1 => true,
            _ => model != HardwareModel::CgbE,
        };
        let tima_edge = tima_sample.unwrap_or_else(|| {
            self.timer_signal() || look_ahead && self.timer_signal_at(self.divider.wrapping_add(4))
        });

        self.change_divider_with_tima(0, double_speed, tima_edge)
    }

    fn change_divider(&mut self, value: u16, double_speed: bool) -> DividerEdges {
        self.change_divider_with_tima(value, double_speed, self.timer_signal())
    }

    fn change_divider_with_tima(
        &mut self,
        value: u16,
        double_speed: bool,
        was_high: bool,
    ) -> DividerEdges {
        let falling = self.divider & !value;
        let rising = !self.divider & value;
        let apu_tap = APU_TAP << u8::from(double_speed);
        self.divider = value;
        self.falling_edge(was_high);
        DividerEdges {
            apu: falling & apu_tap != 0,
            apu_rise: rising & apu_tap != 0,
        }
    }

    pub(crate) fn tima(&self) -> u8 {
        self.tima
    }

    pub(crate) fn set_tima(&mut self, value: u8) {
        if self.reload != Reload::Loading {
            // A write in the overflow cycle prevents the reload and its IRQ.
            self.tima = value;
            self.reload = Reload::Idle;
        }
    }

    pub(crate) fn tma(&self) -> u8 {
        self.tma
    }

    pub(crate) fn set_tma(&mut self, value: u8) {
        self.tma = value;
        if self.reload == Reload::Loading {
            self.tima = value;
        }
    }

    pub(crate) fn tac(&self) -> u8 {
        self.tac | 0xf8
    }

    pub(crate) fn set_tac(&mut self, value: u8) {
        let was_high = self.timer_signal();
        self.tac = value & 7;
        self.falling_edge(was_high);
    }

    fn timer_signal(&self) -> bool {
        // On DMG the enable gate is before the falling-edge detector.
        self.timer_signal_at(self.divider)
    }

    fn timer_signal_at(&self, divider: u16) -> bool {
        self.tac & ENABLE != 0 && divider & CLOCK_MASKS[usize::from(self.tac & 3)] != 0
    }

    fn falling_edge(&mut self, was_high: bool) {
        if was_high && !self.timer_signal() && self.reload != Reload::Loading {
            let (next, overflow) = self.tima.overflowing_add(1);
            self.tima = next;
            if overflow {
                self.reload = Reload::Pending;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_distinguishes_the_selected_tap_from_the_enable_gate() {
        for (select, tap) in [9, 3, 5, 7].into_iter().enumerate() {
            let mut timer = Timer::new(1 << tap);
            let select = select.to_le_bytes()[0];
            timer.set_tac(select);
            let disabled = timer.inspect();
            assert_eq!(disabled.tap, tap);
            assert!(disabled.tap_high);
            assert!(!disabled.input_high);

            timer.set_tac(select | ENABLE);
            let enabled = timer.inspect();
            assert_eq!(enabled.tap, tap);
            assert!(enabled.tap_high);
            assert!(enabled.input_high);
            assert_eq!(enabled.divider, disabled.divider);
        }
    }
}
