// SPDX-License-Identifier: Unlicense

//! Byte-oriented bridge between the emulator core and the browser player.

use std::{fmt::Write as _, time::Duration};

use super_rust_boy_core::{
    AUDIO_SAMPLE_RATE, Button, CAMERA_HEIGHT, CAMERA_WIDTH, Cartridge, GameBoy, HardwareModel,
    LCD_HEIGHT, LCD_WIDTH, SGB_HEIGHT, SGB_WIDTH,
};
use super_rust_boy_display::DisplayFilter;
use wasm_bindgen::prelude::*;

mod screen;
use screen::Screen;

#[wasm_bindgen]
pub fn audio_sample_rate() -> u32 {
    AUDIO_SAMPLE_RATE
}

#[wasm_bindgen]
pub struct Rom(Cartridge);

#[wasm_bindgen]
impl Rom {
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>) -> Result<Rom, JsError> {
        Ok(Self(Cartridge::from_bytes(bytes)?))
    }

    pub fn fingerprint(&self) -> String {
        let mut hex = String::with_capacity(64);
        for byte in self.0.fingerprint() {
            write!(hex, "{byte:02x}").unwrap_or_else(|_| unreachable!("writing to a String"));
        }
        hex
    }

    pub fn has_battery(&self) -> bool {
        self.0.battery_save_size().is_some()
    }

    pub fn load_battery(&mut self, bytes: &[u8], now: u64) -> Result<(), JsError> {
        Ok(self.0.load_battery_save(bytes, now)?)
    }

    pub fn import_sav(&mut self, bytes: &[u8], now: u64) -> Result<(), JsError> {
        Ok(self.0.import_sav(bytes, now)?)
    }

    pub fn auto_model(&self) -> Model {
        match self.0.default_model() {
            HardwareModel::Cgb => Model::Cgb,
            HardwareModel::Dmg => Model::Dmg,
            _ => unreachable!("automatic selection returns the generic CGB or DMG"),
        }
    }

    pub fn boot(self, model: Model) -> Result<Player, JsError> {
        let mut game = GameBoy::with_builtin_boot(self.0, model.into())?;
        game.set_rtc_external_clock(true);
        Ok(Player {
            game,
            screen: Screen::default(),
            pcm: Vec::new(),
        })
    }
}

#[wasm_bindgen]
#[derive(Clone, Copy)]
pub enum Model {
    Dmg,
    Dmg0,
    DmgB,
    Mgb,
    Mgl,
    Sgb,
    Sgb2,
    Cgb,
    Cgb0,
    CgbB,
    CgbC,
    CgbD,
    CgbE,
}

impl From<Model> for HardwareModel {
    fn from(model: Model) -> Self {
        match model {
            Model::Dmg => Self::Dmg,
            Model::Dmg0 => Self::Dmg0,
            Model::DmgB => Self::DmgB,
            Model::Mgb => Self::Mgb,
            Model::Mgl => Self::Mgl,
            Model::Sgb => Self::Sgb,
            Model::Sgb2 => Self::Sgb2,
            Model::Cgb => Self::Cgb,
            Model::Cgb0 => Self::Cgb0,
            Model::CgbB => Self::CgbB,
            Model::CgbC => Self::CgbC,
            Model::CgbD => Self::CgbD,
            Model::CgbE => Self::CgbE,
        }
    }
}

#[wasm_bindgen]
pub fn grid_ink(filter: &str, handheld: bool) -> Option<Vec<u8>> {
    DisplayFilter::parse(filter)?
        .grid_ink(handheld)
        .map(Vec::from)
}

#[wasm_bindgen]
pub enum Key {
    Right,
    Left,
    Up,
    Down,
    A,
    B,
    Select,
    Start,
}

#[wasm_bindgen]
pub struct Player {
    game: GameBoy,
    screen: Screen,
    pcm: Vec<f32>,
}

#[wasm_bindgen]
impl Player {
    pub fn has_camera(&self) -> bool {
        self.game.inspect_camera().is_some()
    }

    /// Supplies a 128×112 row-major grayscale sensor frame.
    pub fn set_camera_frame(&mut self, pixels: &[u8]) -> Result<(), JsError> {
        let frame = pixels
            .try_into()
            .map_err(|_| JsError::new("Invalid camera frame size."))?;
        if !self.game.set_camera_frame(frame) {
            return Err(JsError::new("No camera cartridge loaded."));
        }
        Ok(())
    }

    pub fn clear_camera_frame(&mut self) {
        self.game
            .set_camera_frame(&[128; CAMERA_WIDTH * CAMERA_HEIGHT]);
    }

    pub fn half_dots_per_second(&self) -> u32 {
        self.game.model().dot_clock_hz() * 2
    }

    pub fn advance_rtc(&mut self, elapsed_ms: f64) -> Result<(), JsError> {
        self.game
            .advance_external_rtc(Duration::try_from_secs_f64(elapsed_ms / 1000.0)?);
        Ok(())
    }

    /// Runs until the relative budget is reached, returning the actual advance
    /// so the host can retain cycle granularity across display refreshes.
    pub fn advance(&mut self, half_dots: u32) -> Result<u32, JsError> {
        self.pcm.clear();
        let start = self.game.tick();
        let target = start + u64::from(half_dots);
        while self.game.tick() < target {
            let previous = self.game.tick();
            self.game.step_machine_cycle()?;
            if self.game.tick() < previous {
                // A cartridge-triggered reset starts a new timeline.
                self.screen.invalidate();
                return Ok(half_dots);
            }
            if let Some(sample) = self.game.take_audio_sample() {
                self.pcm.extend([sample.left, sample.right]);
            }
        }
        Ok(u32::try_from(self.game.tick() - start)?)
    }

    pub fn tv(&self) -> bool {
        Screen::tv(&self.game)
    }

    pub fn frame_width(&self) -> usize {
        if self.tv() { SGB_WIDTH } else { LCD_WIDTH }
    }

    pub fn frame_height(&self) -> usize {
        if self.tv() { SGB_HEIGHT } else { LCD_HEIGHT }
    }

    pub fn set_filter(&mut self, filter: &str) -> Result<(), JsError> {
        let filter =
            DisplayFilter::parse(filter).ok_or_else(|| JsError::new("Unknown display filter."))?;
        self.screen.set_filter(filter, self.tv());
        Ok(())
    }

    /// Returns a new RGBA frame or a blank transition, and nothing otherwise.
    pub fn frame(&mut self) -> Option<Vec<u8>> {
        self.screen.frame(&self.game)
    }

    pub fn set_audio(&mut self, enabled: bool) {
        self.game.set_audio_enabled(enabled);
    }

    pub fn audio(&self) -> Vec<f32> {
        self.pcm.clone()
    }

    pub fn set_button(&mut self, key: Key, pressed: bool) {
        let button = match key {
            Key::Right => Button::Right,
            Key::Left => Button::Left,
            Key::Up => Button::Up,
            Key::Down => Button::Down,
            Key::A => Button::A,
            Key::B => Button::B,
            Key::Select => Button::Select,
            Key::Start => Button::Start,
        };
        self.game.set_button(button, pressed);
    }

    pub fn battery_save(&self, now: u64) -> Option<Vec<u8>> {
        self.game.battery_save(now)
    }

    pub fn save_state(&self) -> Result<Vec<u8>, JsError> {
        Ok(self.game.save_state()?)
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.game.load_state(bytes)?;
        self.screen.invalidate();
        self.pcm.clear();
        Ok(())
    }

    pub fn supports_sav(&self) -> bool {
        self.game.supports_sav()
    }

    pub fn export_sav(&self, now: u64) -> Option<Vec<u8>> {
        self.game.export_sav(now)
    }
}
