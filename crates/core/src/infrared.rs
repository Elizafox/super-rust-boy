// SPDX-License-Identifier: Unlicense

use bincode::{Decode, de::Decoder, error::DecodeError};

use crate::{GameBoy, HardwareModel, cartridge::CartridgeStateContext};

pub(crate) const RP: u16 = 0xff56;
const ENABLE_RECEIVER: u8 = 0xc0;
const LED: u8 = 1;
const WRITABLE: u8 = ENABLE_RECEIVER | LED;
// Half-dot ticks. Approximate the analog warm-up and adaptation with fixed
// thresholds, so sampled pulses are independent of CPU speed and host time.
const WARMUP: u16 = 32_000;
const FADE: u16 = 23_000;
const MAX_EXPOSURE: u16 = 2 * FADE;

impl GameBoy {
    /// Whether the currently running software can access the built-in infrared port.
    pub fn infrared_available(&self) -> bool {
        self.bus.infrared_available()
    }

    /// The present output level of the built-in CGB infrared LED.
    ///
    /// A headless host can sample this after each machine cycle and deliver
    /// changes to another machine at the corresponding emulated time.
    pub fn infrared_output(&self) -> bool {
        self.bus.infrared_output()
    }

    /// Sets the light arriving from a source outside the console.
    ///
    /// The level persists until changed. The receiver processes it as the
    /// machine advances, together with light from its own LED.
    pub fn set_infrared_input(&mut self, light: bool) {
        self.bus.infrared.set_light(light);
    }
}

#[derive(Default, bincode::Encode)]
pub(crate) struct Infrared {
    control: u8,
    light: bool,
    warmup: u16,
    exposure: u16,
    cgb_e: bool,
}

impl Decode<CartridgeStateContext> for Infrared {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        if decoder.context().version < 4 {
            return Ok(Self::default());
        }
        Ok(Self {
            control: Decode::decode(decoder)?,
            light: Decode::decode(decoder)?,
            warmup: Decode::decode(decoder)?,
            exposure: Decode::decode(decoder)?,
            cgb_e: Decode::decode(decoder)?,
        })
    }
}

bincode::impl_borrow_decode_with_context!(Infrared, CartridgeStateContext);

impl Infrared {
    pub(crate) fn new(model: HardwareModel) -> Self {
        Self {
            cgb_e: model == HardwareModel::CgbE,
            ..Self::default()
        }
    }

    pub(crate) fn valid_state(&self, model: HardwareModel) -> bool {
        self.control & !WRITABLE == 0
            && self.warmup <= WARMUP
            && self.exposure <= MAX_EXPOSURE
            && self.cgb_e == (model == HardwareModel::CgbE)
    }

    pub(crate) fn emitting(&self) -> bool {
        self.control & LED != 0
    }

    pub(crate) fn light(&self) -> bool {
        self.light
    }

    pub(crate) fn set_light(&mut self, light: bool) {
        self.light = light;
    }

    fn receiver_enabled(&self) -> bool {
        self.control & ENABLE_RECEIVER == ENABLE_RECEIVER
    }

    fn illuminated(&self) -> bool {
        self.light || self.emitting()
    }

    pub(crate) fn read(&self) -> u8 {
        let receiving = self.receiver_enabled()
            && self.warmup == WARMUP
            && self.exposure < FADE
            && self.illuminated();
        let fixed = if self.cgb_e { 0x2c } else { 0x3c };
        self.control | fixed | (u8::from(!receiving) << 1)
    }

    pub(crate) fn write(&mut self, value: u8) {
        self.control = value & WRITABLE;
    }

    pub(crate) fn clock(&mut self, ticks: u64) {
        if !self.receiver_enabled() && self.warmup == 0 && self.exposure == 0 {
            return;
        }

        let ticks = u16::try_from(ticks).unwrap_or(u16::MAX);
        if self.receiver_enabled() {
            let remaining = WARMUP - self.warmup;
            self.warmup = self.warmup.saturating_add(ticks).min(WARMUP);
            if self.illuminated() {
                let exposed = ticks.saturating_sub(remaining);
                self.exposure = self.exposure.saturating_add(exposed).min(MAX_EXPOSURE);

                return;
            }
        } else {
            self.warmup = self.warmup.saturating_sub(ticks);
        }

        self.exposure = self.exposure.saturating_sub(ticks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cartridge, ROM_ONLY_SIZE};

    fn game(model: HardwareModel, color: bool, program: &[u8]) -> GameBoy {
        let mut rom = vec![0; ROM_ONLY_SIZE];
        rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
        rom[0x143] = if color { 0x80 } else { 0 };
        rom[0x14d] = 0xe7_u8.wrapping_sub(rom[0x143]);
        rom[0x150..0x150 + program.len()].copy_from_slice(program);
        GameBoy::new(Cartridge::from_bytes(rom).unwrap(), model, None).unwrap()
    }

    fn step_until(gb: &mut GameBoy, tick: u64) {
        while gb.tick() < tick {
            gb.step_machine_cycle().unwrap();
        }
    }

    #[test]
    fn rp_masks_writes_and_is_unmapped_in_dmg_modes() {
        // Start emitting with only one of the two receiver enable bits set.
        let program = [0x3e, 0x7f, 0xe0, 0x56, 0x18, 0xfe];
        for (model, color, initial, written) in [
            (HardwareModel::Dmg, false, 0xff, 0xff),
            (HardwareModel::Cgb, false, 0xff, 0xff),
            (HardwareModel::Cgb, true, 0x3e, 0x7f),
            (HardwareModel::CgbE, true, 0x2e, 0x6f),
        ] {
            let mut gb = game(model, color, &program);
            assert_eq!(gb.peek(RP), initial);
            assert!(!gb.infrared_output());
            gb.set_infrared_input(true);
            step_until(&mut gb, u64::from(WARMUP) * 2);
            assert_eq!(gb.peek(RP), written);
            assert_eq!(gb.infrared_output(), initial != 0xff);
        }
    }

    #[test]
    fn headless_peers_can_send_a_pulse_and_restore_the_receiver_mid_pulse() {
        // The sender switches its LED off after a short software delay.
        let send = [
            0x3e, 1, 0xe0, 0x56, 0x06, 25, 0x05, 0x20, 0xfd, 0xaf, 0xe0, 0x56, 0x18, 0xfe,
        ];
        let receive = [0x3e, 0xc0, 0xe0, 0x56, 0x18, 0xfe];
        let mut sender = game(HardwareModel::Cgb, true, &send);
        let mut receiver = game(HardwareModel::Cgb, true, &receive);
        step_until(&mut receiver, u64::from(WARMUP) + 80);
        assert_eq!(receiver.peek(RP), 0xfe);
        for _ in 0..16 {
            sender.step_machine_cycle().unwrap();
            receiver.set_infrared_input(sender.infrared_output());
            receiver.step_machine_cycle().unwrap();
        }
        assert!(sender.infrared_output());
        assert_eq!(receiver.peek(RP), 0xfc);
        let snapshot = receiver.save_state().unwrap();
        for _ in 0..120 {
            sender.step_machine_cycle().unwrap();
            receiver.set_infrared_input(sender.infrared_output());
            receiver.step_machine_cycle().unwrap();
        }
        assert!(!sender.infrared_output());
        assert_eq!(receiver.peek(RP), 0xfe);
        receiver.load_state(&snapshot).unwrap();
        assert_eq!(receiver.peek(RP), 0xfc);
    }

    #[test]
    fn receiver_warms_up_sees_its_own_led_and_recovers_after_fade() {
        let mut port = Infrared::new(HardwareModel::Cgb);
        port.write(0xc1);
        port.clock(u64::from(WARMUP) - 1);
        assert_eq!(port.read(), 0xff);
        port.clock(1);
        assert_eq!(port.read(), 0xfd);
        port.clock(u64::from(FADE));
        assert_eq!(port.read(), 0xff);
        port.write(0xc0);
        port.clock(64);
        port.set_light(true);
        assert_eq!(port.read(), 0xfc);
        port.write(0);
        assert_eq!(port.read(), 0x3e);
    }
}
