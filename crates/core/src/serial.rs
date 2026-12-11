// SPDX-License-Identifier: Unlicense

use bincode::{Decode, de::Decoder, error::DecodeError};

use crate::{
    GameBoy, LinkDevice, PrinterPrint, SerialByte, cartridge::CartridgeStateContext,
    printer::Printer,
};

const START: u8 = 0x80;
const FAST_CLOCK: u8 = 0x02;
const INTERNAL_CLOCK: u8 = 0x01;
const TRANSFER_MASK: u8 = START | INTERNAL_CLOCK;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerialView {
    pub sb: u8,
    /// SC register readback, including the model's fixed bits.
    pub sc: u8,
    pub internal_clock: bool,
    /// Whether the native CGB fast clock is selected. It only drives internal transfers.
    pub fast_clock: bool,
    pub transfer: SerialTransfer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialTransfer {
    Idle,
    WaitingForExternalClock,
    Shifting { bits_left: u8, clock_high: bool },
}

/// An internally clocked transfer at the start of its first bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerialLinkRequest {
    pub outgoing: u8,
    pub fast_clock: bool,
    pub double_speed: bool,
}

impl GameBoy {
    /// Inspects the serial port without advancing clocks or performing bus reads.
    pub fn inspect_serial(&self) -> SerialView {
        self.bus.inspect_serial()
    }

    /// The byte and clock selection for a cable peer, before any bits shift.
    /// Unavailable while a printer is attached.
    pub fn serial_link_request(&self) -> Option<SerialLinkRequest> {
        self.bus.serial_link_request()
    }

    /// Supplies a cable peer's byte for the pending internal transfer. The
    /// divider still produces all eight shifts and the completion interrupt.
    pub fn set_serial_link_reply(&mut self, reply: u8) -> bool {
        self.bus.set_serial_link_reply(reply)
    }

    /// Shifts a single bit on an external falling SCK edge and returns the
    /// outgoing line level. An unarmed port reads high and does not shift.
    pub fn clock_external_serial_bit(&mut self, incoming: bool) -> bool {
        self.bus.clock_external_serial_bit(incoming)
    }
}

#[derive(bincode::Encode)]
pub(crate) struct Serial {
    pub(crate) data: u8,
    control: u8,
    transfer: Option<Transfer>,
    printer: Option<Box<Printer>>,
    external_bits: u8,
}

#[derive(bincode::Encode, bincode::Decode)]
struct Transfer {
    clock_high: bool,
    bits_left: u8,
    sent: u8,
    reply: u8,
}

impl Decode<CartridgeStateContext> for Serial {
    fn decode<D: Decoder<Context = CartridgeStateContext>>(
        decoder: &mut D,
    ) -> Result<Self, DecodeError> {
        let data = Decode::decode(decoder)?;
        let control = Decode::decode(decoder)?;
        let (transfer, printer) = if decoder.context().version == 1 {
            // Version 1 always read a high incoming line and had no accessory.
            let transfer: Option<(bool, u8, u8)> = Decode::decode(decoder)?;
            (
                transfer.map(|(clock_high, bits_left, sent)| Transfer {
                    clock_high,
                    bits_left,
                    sent,
                    reply: 0xff,
                }),
                None,
            )
        } else {
            (Decode::decode(decoder)?, Decode::decode(decoder)?)
        };

        let external_bits = if decoder.context().version >= 3 {
            Decode::decode(decoder)?
        } else {
            0
        };

        Ok(Self {
            data,
            control,
            transfer,
            printer,
            external_bits,
        })
    }
}

bincode::impl_borrow_decode_with_context!(Serial, CartridgeStateContext);

impl Default for Serial {
    fn default() -> Self {
        Self {
            data: 0,
            control: FAST_CLOCK,
            transfer: None,
            printer: None,
            external_bits: 0,
        }
    }
}

impl Serial {
    pub(crate) fn carry_accessory_from(&mut self, previous: &mut Self) {
        self.printer = previous.printer.take();
    }

    pub(crate) fn link_device(&self) -> LinkDevice {
        if self.printer.is_some() {
            LinkDevice::GameBoyPrinter
        } else {
            LinkDevice::Disconnected
        }
    }

    pub(crate) fn set_link_device(&mut self, device: LinkDevice) {
        match device {
            LinkDevice::Disconnected => self.printer = None,
            LinkDevice::GameBoyPrinter => {
                self.printer.get_or_insert_with(Box::default);
            }
        }
    }

    pub(crate) fn take_printer_print(&mut self) -> Option<PrinterPrint> {
        self.printer.as_mut()?.take_print()
    }

    pub(crate) fn inspect_printer(&self, tick: u64) -> Option<crate::PrinterView> {
        self.printer.as_ref().map(|printer| printer.inspect(tick))
    }

    pub(crate) fn inspect(&self, native_cgb: bool) -> SerialView {
        let transfer = match &self.transfer {
            Some(transfer) => SerialTransfer::Shifting {
                bits_left: transfer.bits_left,
                clock_high: transfer.clock_high,
            },
            None if self.control & START != 0 => SerialTransfer::WaitingForExternalClock,
            None => SerialTransfer::Idle,
        };
        SerialView {
            sb: self.data,
            sc: self.control(native_cgb),
            internal_clock: self.control & INTERNAL_CLOCK != 0,
            fast_clock: self.fast_clock(native_cgb),
            transfer,
        }
    }

    pub(crate) fn valid_state(&self) -> bool {
        self.control & !(TRANSFER_MASK | FAST_CLOCK) == 0
            && self.external_bits <= 7
            && (self.external_bits == 0 || self.control & TRANSFER_MASK == START)
            && self.transfer.is_some() == (self.control & TRANSFER_MASK == TRANSFER_MASK)
            && self
                .transfer
                .as_ref()
                .is_none_or(|transfer| (1..=8).contains(&transfer.bits_left))
            && self
                .printer
                .as_ref()
                .is_none_or(|printer| printer.valid_state())
    }

    pub(crate) fn control(&self, native_cgb: bool) -> u8 {
        self.control | if native_cgb { 0x7c } else { 0x7e }
    }

    pub(crate) fn fast_clock(&self, native_cgb: bool) -> bool {
        native_cgb && self.control & FAST_CLOCK != 0
    }

    pub(crate) fn has_internal_transfer(&self) -> bool {
        self.transfer.is_some()
    }

    pub(crate) fn set_control(&mut self, value: u8, native_cgb: bool) {
        // SC resets the serial clock and bit counter, not the system divider.
        // If the outgoing clock was high, bringing it low shifts SB as well.
        if let Some(transfer) = self.transfer.as_ref()
            && transfer.clock_high
        {
            self.data = (self.data << 1) | ((transfer.reply >> (transfer.bits_left - 1)) & 1);
        }

        let mask = TRANSFER_MASK | if native_cgb { FAST_CLOCK } else { 0 };
        self.control = (self.control & !mask) | (value & mask);
        self.external_bits = 0;
        self.transfer = (self.control & TRANSFER_MASK == TRANSFER_MASK).then_some(Transfer {
            clock_high: false,
            bits_left: 8,
            sent: 0,
            reply: 0xff,
        });
    }

    pub(crate) fn link_request(
        &self,
        native_cgb: bool,
        double_speed: bool,
    ) -> Option<SerialLinkRequest> {
        (self.printer.is_none() && self.transfer.as_ref()?.bits_left == 8).then(|| {
            SerialLinkRequest {
                outgoing: self.data,
                fast_clock: self.fast_clock(native_cgb),
                double_speed,
            }
        })
    }

    pub(crate) fn set_link_reply(&mut self, reply: u8) -> bool {
        if self.printer.is_none()
            && let Some(transfer) = self.transfer.as_mut()
            && transfer.bits_left == 8
        {
            transfer.reply = reply;
            return true;
        }

        false
    }

    /// Returns the outgoing line level and whether a transfer just completed.
    pub(crate) fn clock_external_bit(&mut self, incoming: bool) -> (bool, bool) {
        if self.control & TRANSFER_MASK != START || self.printer.is_some() {
            return (true, false);
        }

        let outgoing = self.data & 0x80 != 0;
        self.data = (self.data << 1) | u8::from(incoming);
        self.external_bits += 1;
        let complete = self.external_bits == 8;
        if complete {
            self.control &= !START;
            self.external_bits = 0;
        }

        (outgoing, complete)
    }

    pub(crate) fn clock_divider_edge(&mut self, tick: u64) -> Option<SerialByte> {
        let transfer = self.transfer.as_mut()?;
        // Each fall of the selected divider tap toggles SCK.
        // Only the falling SCK edge shifts SB.
        transfer.clock_high = !transfer.clock_high;
        if transfer.clock_high {
            if transfer.bits_left == 8
                && let Some(printer) = &mut self.printer
            {
                transfer.reply = printer.reply(tick);
            }
            return None;
        }

        transfer.sent = (transfer.sent << 1) | (self.data >> 7);
        transfer.bits_left -= 1;
        self.data = (self.data << 1) | ((transfer.reply >> transfer.bits_left) & 1);
        if transfer.bits_left != 0 {
            return None;
        }

        let event = SerialByte {
            tick,
            value: transfer.sent,
        };
        self.control &= !START;
        self.transfer = None;
        if let Some(printer) = self.printer.as_mut() {
            printer.receive(event.value, tick);
        }

        Some(event)
    }
}

#[cfg(test)]
mod tests;
