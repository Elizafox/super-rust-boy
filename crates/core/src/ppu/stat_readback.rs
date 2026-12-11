// SPDX-License-Identifier: Unlicense

use super::{
    AFTER_SPEED_DOWN, HardwareModel, LCD_CONTINUOUS_SINCE_SPEED_UP, LCD_DMG_RUNNING_AFTER_ENABLE,
    LCD_START_LINE_ONE, LCD_START_LINE_ZERO, LCD_WIDTH, MODE_HANDOFF, Mode, Ppu, SCAN_END,
    VBLANK_LINE,
};

impl Ppu {
    fn cgb_late_stat_mode_sample(&self) -> bool {
        // On return to normal speed, the late sample requires the LCD
        // to have been running continuously through both switches.
        self.cgb_lcd_enable_phase()
            && (self.lcd_startup & AFTER_SPEED_DOWN == 0
                || self.lcd_startup & LCD_CONTINUOUS_SINCE_SPEED_UP != 0)
    }

    pub(crate) fn cgb_stat_mode_sample_tail(&self) -> Option<u64> {
        // Sample the mode bits at the end of the CPU cycle. At double
        // speed, the first enabled line and sprite handoff sample a dot earlier.
        self.cgb_late_stat_mode_sample().then_some(
            if self.double_speed && (self.starting() || self.objects.fetched_on_line()) {
                2
            } else {
                0
            },
        )
    }

    pub(crate) fn cpu_stat_mode(&self, late_cgb_sample: bool) -> u8 {
        // This readback neither opens memory access nor drives the STAT IRQ.
        if late_cgb_sample {
            self.cgb_cpu_stat_mode() as u8
        } else if self.model.0.is_dmg_b()
            && matches!(
                self.lcd_phase(),
                LCD_START_LINE_ZERO | LCD_START_LINE_ONE | LCD_DMG_RUNNING_AFTER_ENABLE
            )
        {
            self.dmg_cpu_stat_mode() as u8
        } else {
            self.stat_mode() as u8
        }
    }

    fn cgb_cpu_stat_mode(&self) -> Mode {
        let starting = self.starting();
        if self.line >= VBLANK_LINE {
            if self.line == VBLANK_LINE && self.dot == 0 {
                Mode::HBlank
            } else {
                Mode::VBlank
            }
        } else if !starting && self.dot < 2 {
            // Early CGBs expose a normal-speed Mode 0 sample between
            // VBlank and the next frame's first Mode 2.
            if self.line == 0
                && (self.double_speed
                    || matches!(self.model.0, HardwareModel::Cgb | HardwareModel::CgbE))
            {
                Mode::VBlank
            } else {
                Mode::HBlank
            }
        } else if !starting && self.dot < SCAN_END + 2 {
            Mode::OamScan
        } else if self.dot < self.transfer_start() {
            if starting {
                Mode::HBlank
            } else {
                Mode::Transfer
            }
        } else if self.objects.fetched_on_line() {
            // With an object fetch, STAT follows the end of the fetcher's
            // output, including the extra OBJ dot, ahead of the bus handoff.
            if self.transfer_dots_left() <= usize::from(self.fetch_lead()) {
                Mode::HBlank
            } else {
                Mode::Transfer
            }
        } else {
            // Mode 0 becomes visible before the last pixels leave the
            // FIFO on scanned lines, with a different lead at each speed.
            let lead = if starting {
                0
            } else if self.double_speed {
                2
            } else {
                3
            };
            let threshold = LCD_WIDTH - lead;
            let window_pending = match self.background.window {
                Some((origin, _)) => usize::try_from(origin).is_ok_and(|x| {
                    x >= threshold
                        && LCD_WIDTH - self.background.x + self.background.cgb_window_restart_dots()
                            > lead
                }),
                None => {
                    // WX=167 does not match a drawable pixel.
                    let x = usize::from(self.wx.saturating_sub(7));
                    self.wy_matched
                        && self.lcdc & 0x20 != 0
                        && (self.background.x..LCD_WIDTH).contains(&x)
                }
            };

            if self.transfer_dots_left() <= lead && (self.background.complete() || !window_pending)
            {
                Mode::HBlank
            } else {
                Mode::Transfer
            }
        }
    }

    fn dmg_cpu_stat_mode(&self) -> Mode {
        let mut mode = self.stat_mode();
        let fetch_lead = usize::from(self.dmg_fetch_lead());
        if self.line == VBLANK_LINE && self.dot >= MODE_HANDOFF {
            mode = Mode::VBlank;
        } else if self.line < VBLANK_LINE
            && self.dot >= self.transfer_start()
            && self.dmg_hidden_window()
        {
            // With background output masked, the WX=0 shifter can reach
            // its HBlank signal while the offscreen pixels still drain.
            let clipped = self
                .background
                .window
                .is_some_and(|(origin, _)| origin <= -7);
            let lead = if clipped {
                5 + usize::from(self.background.fine_scroll() != 0)
            } else {
                0
            };

            mode = if self.transfer_dots_left() <= fetch_lead + lead {
                Mode::HBlank
            } else {
                self.mode()
            };
        } else if mode == Mode::Transfer && self.lcdc & 1 == 0 && self.objects.fetched_on_line() {
            if self.transfer_dots_left() <= fetch_lead {
                mode = Mode::HBlank;
            }
        } else if mode == Mode::Transfer && self.background.window.is_none() {
            let lead = if self.starting() {
                1
            } else if self.lcdc & 2 != 0 && fetch_lead != 0 {
                // The steady OBJ handoff holds the bus an extra dot.
                // STAT still advances independently of that hold.
                4
            } else {
                3
            };
            // A sprite at the right edge can stall the last pixels even after
            // X has reached the readback threshold.
            if !self.objects.has_pending_visible_fetch(self.lcdc, false)
                && self.transfer_dots_left() + self.objects.fetch_dots_left() <= lead
            {
                mode = Mode::HBlank;
            }
        }

        mode
    }
}
