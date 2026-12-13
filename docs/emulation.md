# Emulation reference

Implementation notes and known limits for the emulated hardware. The
[test ROM guide](../testroms/README.md) is the reference for coverage and
verification by hardware model.

## Hardware selection and boot

Use `--model` with one of these hardware profiles:

| Hardware | Model names |
| --- | --- |
| Game Boy | `dmg`, `dmg0`, `dmg-b` |
| Game Boy Pocket | `mgb` |
| Game Boy Light | `mgl` |
| Game Boy Color | `cgb`, `cgb0`, `cgb-b`, `cgb-c`, `cgb-d`, `cgb-e` |
| Super Game Boy | `sgb`, `sgb2` |

Without a model override, the headless runner selects CGB for Color-enhanced and
Color-only cartridges and DMG for monochrome cartridges. An SGB enhancement flag
does not select SGB hardware. Choose `--model sgb` or `--model sgb2` explicitly,
or use `--sgb-border` for an optional border at handheld speed. The runner uses
a project-authored boot ROM by default.

In either mode, `--force-model dmg` attempts to run even a CGB-only ROM on the
original Game Boy model. It bypasses the emulator's header-based model
restriction without changing the ROM, providing missing hardware features, or
disabling boot ROM size checks. A game that needs the missing hardware may still
fail to run. Use either `--model` or `--force-model`, not both.

Built-in images cover every selectable model, including `dmg0`, `dmg-b`, Game
Boy Pocket (`mgb`), and Game Boy Light (`mgl`). They initialize the machine and
hand off to the cartridge at `$0100` without a logo animation, boot jingle, or
logo check. The later monochrome handheld and CGB images still leave the
registered-mark tile in VRAM, as stock boot does. The DMG and Pocket images
match their stock counterparts' CPU registers and divider and LCD phases at
handoff, but do not reproduce the full stock power-on sequence.

Select `--model mgl` in either runner mode for Game Boy Light. It shares the
Pocket's [CPU MGB SoC](https://gbhwdb.gekkio.fi/consoles/mgl/), so this profile
reuses Pocket emulation behavior, its built-in boot image, and its skip-boot
presets. The profile has not been compared directly with a Light unit or a
Light-sourced stock dump. The backlight effect is not emulated.

```sh
cargo run --release --features sdl3-frontend -- game.gb --play --model mgl
```

Use `--skip-boot` to start directly at `$0100` with the skip-boot presets.
Headless cycle limits include the boot ROM by default. Use `--skip-boot` when
reproducing a trace measured from the cartridge entry point.

Use `--boot-rom PATH` to select a local stock image in either runner mode. Stock
images are not bundled. Monochrome images must be 256 bytes. Boot starts at
`$0000` after one reset-release machine cycle, not an emulation of the earlier
oscillator warm-up.

```sh
cargo run --release --features sdl3-frontend -- game.gb --play --model dmg \
  --boot-rom bootroms/dmg_boot.bin
cargo run --release --features sdl3-frontend -- game.gb --play --model mgb \
  --boot-rom bootroms/mgb_boot.bin
```

The core does not read the filesystem. Use `GameBoy::with_builtin_boot` for the
authored image, or `GameBoy::new` with `Some(bytes)` for a custom image and
`None` to skip boot. Undefined opcodes fault explicitly.

Select `--model cgb` to run on Game Boy Color hardware. CGB-enhanced and
CGB-only cartridges use native CGB mode. DMG-only cartridges, such as Tetris,
use the CGB's monochrome compatibility mode with colorized output. The `cgb0`,
`cgb-b`, and `cgb-c` models select early APU quirks. The `cgb-d` and `cgb-e`
models retain late APU behavior and distinguish the restricted memory window
after sprite OAM. These differences also apply in DMG compatibility mode. Other
subsystems still share the CGB implementation.

```sh
cargo run --release --features sdl3-frontend -- game.gbc --play --model cgb
cargo run --release --features sdl3-frontend -- tetris.gb --play --model cgb
```

When playing a monochrome Game Boy game on a Game Boy Color model with the
built-in boot ROM, you have about two seconds after startup or reset to press
one D-pad direction, optionally with A or B, to choose one of the twelve
original CGB palettes. The boot ROM remembers the last valid shortcut even
after you release it. If you leave the controls alone, it uses the cartridge's
usual palette. Color games and skip-boot mode start without this wait.

CGB mode starts at normal speed. For a local stock override, supply a 2,304-byte
address-aligned CGB image, with the unused `$0100–$01FF` page present in the
file. The cartridge header remains visible in that page during boot.

```sh
cargo run --release --features sdl3-frontend -- game.gbc --play --model cgb \
  --boot-rom bootroms/cgb_boot.bin
```

## CGB timing and DMA

CGB mode implements VRAM and WRAM banking, color palettes, background, window,
and object attributes and priority, and general-purpose and HBlank VRAM DMA.
General-purpose DMA models the initial two-dot setup and the CPU's resumption on
a machine-cycle boundary. For an armed HBlank transfer, the CPU can access VRAM
before the DMA request stalls it. CGB-04C probes cover this boundary and
general-purpose DMA duration at both speeds, including HBlank DMA on scanline
zero at normal speed. Open-bus values and other contention with rendering or OAM
DMA remain outside those checks.

Games switch between normal and double speed using KEY1 and STOP. The CPU,
timer, internal serial clock, and OAM DMA speed up while the LCD, audio, RTC,
and VRAM DMA keep their rates. On a timed switch, the LCD gains four dots
entering double speed and one returning to normal speed. The CPU divider holds
its value during the handoff.

HDMA usually skips HBlanks during the speed-switch pause. If a request becomes
ready during STOP's padding cycle, the CPU retains the byte already read as its
next opcode. A switch to double speed copies that block during the pause and
leaves the HDMA length unchanged. A switch back copies the pending block at wake
and counts it normally. Wake arbitration distinguishes a fresh HBlank from a
level already high at STOP.

Gambatte's CGB-04C probes cover LCD-off restarts, LY and TIMA when HDMA collides
with STOP, and WRAM-sourced OAM DMA overlapping the switch. Channel 2 length
probes check NR52 around the first double-speed APU edges. Channel 1 waveform
probes cover retriggers during the handoff. A pending duty edge can survive the
timer reload for the next step. Powering off the APU clears that handoff.

With stock images, CGB cold boot matches the
[WhichBoot hardware DIV and LY results][whichboot] in native mode and passes
Mooneye's divider-phase checks in compatibility mode. This does not validate
oscillator warm-up or every LCD edge during the logo animation. The built-in CGB
ROM matches the native and default-palette DMG compatibility reference DIV and
LCD phases at cartridge entry without playing the stock animation. In
compatibility mode, the cartridge header still selects the same default or
title-specific palettes as skip-boot, but does not vary the handoff timing as it
does on stock boot. The built-in CGB ROM omits the compatibility logo tilemap.

In the core API, `GameBoy::skip_boot` returns a `Result`, and `Frame::pixels()`
distinguishes DMG shade indices from 15-bit CGB colors in either CGB mode.

## Audio

The APU implements power control, divider-driven sequencing, and all four
channels on DMG and CGB. CGB-specific behavior applies in both native and DMG
compatibility modes. It includes PCM12/PCM34 readback, length counter reset on
power-off, access to the currently playing wave RAM byte, no DMG retrigger
corruption, and different pulse and noise trigger timing. Channel timers and the
frame sequencer retain their rates in double-speed mode.

The `GameBoy::channel_1_level()` through `channel_4_level()` methods expose
instantaneous digital levels. CGB pulse and noise timing is aligned to APU
power-on. Their envelopes model live writes and the DIV-APU reload window, and
channel 1 models delayed sweep overflow. The default CGB model uses
late-revision APU behavior. The early models cover the PCM read and pulse-period
write races, and CGB 0 and B also differ in extra length clocking. See the
[test ROM notes](../testroms/README.md) for the verified cases.

Enable headless audio with `GameBoy::set_audio_enabled(true)`, then call
`take_audio_sample()` after each machine cycle to collect normalized 48 kHz
stereo frames. The mixer applies NR51 routing, NR50 gain, DAC polarity, and the
model-specific high-pass response, then averages the dot signal into PCM frames.
VIN is unconnected, and the analog DAC power-on and power-off ramps are not
modeled. The core never opens a device.

## Cartridge support

Cartridge support includes ROM-only, ROM + RAM, MBC1/MBC1M, MBC2, MBC3/MBC30,
MBC5, MMM01, MBC6, MBC7, HuC1, HuC3, Game Boy Camera, and TAMA5. Other boards
include M161, Wisdom Tree, Sachen MMC1 and MMC2, and TPP1 1.0. EMS and Bung use
the documented multicart banking model, which has not been verified here on
physical boards. The [Cartridge debugger](debugger.md#memory-and-cartridge)
shows the active mapper and its bank or peripheral registers. See the
[desktop guide](desktop.md#tilt-and-camera) for tilt and camera controls.

- MBC6 stores flash alongside battery-backed SRAM. Flash command timings are
  approximate.
- MBC7 persists its EEPROM. Headless hosts can supply raw readings with
  `GameBoy::set_cartridge_tilt`.
- The Game Boy Camera sensor model approximates exposure and omits analog edge
  processing. Headless hosts can provide grayscale samples with
  `GameBoy::set_camera_frame`.
- Open `.gbx` files like other ROMs. A GBX 1.x footer supplies the mapper,
  ROM/RAM sizes, and hardware flags for supported boards without changing the
  ROM. Sachen dumps require a `SAM1` or `SAM2` footer. MMC2 respects the
  footer's solder-pad flags, and stock boot ROMs exercise the logo switch. The
  built-in boot ROMs skip the animation but preserve the logo tiles that some
  games check at startup. Sachen cartridge SRAM is not emulated.
- Nintendo Power GB Memory (G-MMC1) uses a full 1 MiB flash dump and its
  separate 256-byte hidden map. Put the two files together (for example,
  `pack.gb` and `pack.map`), then open the ROM normally. A map named
  `pack.gb.map` takes precedence if both names exist. The original menu can
  switch games in place on DMG or reboot into a game on CGB. The whole pack
  shares one save file. Flash and map reads are supported, but kiosk programming
  and the physical map-read and reset delays are not emulated.
- Cartridge IR link behavior, HuC3/TAMA5 sound output, and physical rumble are
  not emulated. Many unlicensed mappers and the non-power-of-two ROM-size codes
  are not supported.

See [Pan Docs][pan-docs],
[the Nintendo Power GB Memory hardware notes][gb-memory],
[the GBX format](https://hhug.me/gbx/1.0),
[the GBX mapper registry](https://hhug.me/gbx/mappers),
[the Sachen mapper hardware notes][sachen], and the [TPP1 specification][tpp1].

## Battery RAM and RTC

The versioned save file checks the cartridge header. See the
[desktop guide](desktop.md#saves-and-cartridge-clocks) for interoperable `.sav`
import and export. Cartridge clocks advance with emulated time by default and
catch up for elapsed wall time when reloading saves. They don't catch up when
loading a save state. A halted clock stays halted, and an earlier host timestamp
never rewinds the clock. The core takes caller-supplied timestamps without
choosing paths or reading a host clock.

## DMG-07 four-player adapter

Headless hosts can connect up to four handheld cores with `Dmg07::step`. Pass
the cores in port order with `None` for any empty port. Port 1 supplies power
and the adapter supplies the external serial clock. Step the attached cores
through the adapter so that they share an emulated timeline. For example, with
four cores in a `[GameBoy; 4]` array:

```rust
let mut adapter = Dmg07::default();
adapter.step(players.each_mut().map(Some))?;
```

The adapter sends discovery pings and broadcasts the previous packet's data in
port order. Transfer timing uses the measured clock and packet intervals, with
an approximate trailing gap and a zero-filled first data packet. Desktop
controls, network sessions, and adapter save states are outside the headless
implementation. [Pan Docs DMG-07 protocol][pan-docs-dmg-07-protocol] ·
[Den of Snakes hardware measurements][adapter-timing]

## CGB infrared

The core emulates the built-in CGB infrared port. A host can run two cores on a
common emulated timeline, sample each core's `infrared_output()` after each
machine cycle, and pass changes to the other core with `set_infrared_input()`.
The receiver models warm-up and fading under sustained light using fixed timing
thresholds.

See the [desktop guide](desktop.md#network-infrared) for network sessions.

## CPU, interrupts, and timers

The SM83 implements the defined base and CB-prefixed instructions.

DMG interrupt entry takes five machine cycles, including the discarded fetch and
two stack writes. `EI` takes effect after the next instruction and `DI` can
cancel it. `HALT` leaves the divider, timer, serial clock, and LCD running.
Enabled requests wake the CPU even if IME is off, and entering `HALT` with IME
off and a request already pending models the lost PC increment. On CGB, the CPU
clears the selected IF bit midway through the vector cycle at either speed. A
request at the clear is consumed, but a later request survives. During
normal-speed VBlank, the LYC interrupt request leads the STAT coincidence
readback by two LCD dots.

Headless callers can press or release buttons with
`GameBoy::set_button(Button::A, true)` or `false` at the current emulated time.
`JOYP` reads active-low lines from the selected rows. The DMG-CPU B joypad
interrupt filter uses the current machine-cycle sample and the sample two cycles
earlier. STOP wake uses the raw selected lines.
[DMG joypad measurements][joypad]

On DMG, a pending interrupt means `IE & IF` is nonzero.

| Button held | IRQ pending | DMG `STOP` behavior |
| --- | --- | --- |
| No | No | Consume the next byte, reset `DIV`, and stop |
| No | Yes | Leave the next byte unread, reset `DIV`, and stop |
| Yes | No | Consume the next byte and enter HALT without resetting `DIV` |
| Yes | Yes | Act as a one-byte NOP without resetting `DIV` |

During true STOP, `GameBoy::is_stopped()` is true and the CPU and divider are
frozen. A monochrome handheld's LCD goes blank during STOP.
`GameBoy::lcd_frame()` reports the visible image while `GameBoy::frame()`
retains the last completed frame. On CGB the LCD keeps scanning with the video
access gates held at their STOP entry state. Entering STOP during VBlank can
produce a black frame, while entering during Mode 3 can leave rendering intact.
A selected button wakes the CPU even if joypad interrupts are disabled. The core
does not model analog oscillator startup or unstable wake-up interrupt behavior.
For native CGB speed switches, see [CGB timing and DMA](#cgb-timing-and-dma).
[Pan Docs STOP behavior][stop]

A shared DMG divider drives `DIV` and all four `TIMA` rates. The timer models
the extra ticks from writes to `DIV` or `TAC`, the one-cycle delay before reload
and the timer interrupt request, and writes during that window. The minimal
skip-boot state starts the divider at zero.

## DMG PPU and OAM DMA

The DMG PPU advances in dots on the same timeline as CPU bus accesses. It
implements `LCDC`, the four `STAT` modes, `LY`/`LYC`, VBlank, and the shared
edge-triggered STAT interrupt line. This includes the short first line at LCD
enable, early LY rollover on line 153, and the DMG STAT write pulse. On DMG,
VBlank requests, the LYC comparator, and the STAT Mode 1 source have separate
handoff phases, as do Mode 2 readback and its interrupt source on scanline zero.
Later VBlank lines can briefly report the preceding LY on DMG B. CPU VRAM and
OAM access follows the LCD timing, including different read and write windows at
mode boundaries. `GameBoy::peek` still inspects the underlying memory.

The dot-stepped PPU fetches background and window tile rows into a FIFO. Window
activation restarts that fetcher and advances the internal window row. On DMG,
the window must be enabled on the line matching WY to latch that match. Enabling
it during HBlank on that line still counts. Once latched, disabling the window
can insert a color-zero pixel at a background tile boundary until VBlank.
The window can start offscreen at `WX=0–6`. At `WX=0`, fine scroll shifts the
window pixels themselves and adds a dot when nonzero. Clearing the window-enable
bit lets an in-flight window tile finish and resumes the background at the next
tile-map fetch. On DMG B the WX compare sees the new enable bit before the tile
fetcher does. Moving WX ahead and re-enabling the window can start it again on
the same scanline, using its next row. A second WX match during an active window
can insert a color-zero pixel at a FIFO tile boundary without consuming a queued
pixel. On CGB this can expose a sprite with background priority.

OAM scan selects the first ten Y-matching sprites. Sprite fetches stall pixel
output, then mix through a separate FIFO with DMG transparency, palette
selection, and priority. Fine scroll and these fetch stalls extend Mode 3 and
shorten HBlank. `GameBoy::frame()` exposes the latest completed 160×144 frame at
VBlank as row-major shades from 0 (white) to 3 (black), with a sequence number
that increments for every completed frame.

Sprite arbitration and the Mode 3 handoff are modeled at dot resolution. Sub-dot
behavior and edge cases such as `WX=166` remain outside this model. The CGB C
and D compatibility-mode window-restart probes match their reference frames. The
DMG B window-restart, `WX=0` fine-scroll, and `m3_wx_5_change` probes match the
full reference frames. The first scanned line after LCD enable passes
GBMicrotest's aligned and fractional `WX=0` STAT boundaries and the first Mode 2
IF boundary. The full physical Mode 0 IF sweep and other mid-line WX write cases
still need follow-up. Minimal skip-boot starts with the LCD enabled but does not
reproduce a specific hardware boot phase. [Pan Docs pixel FIFO][pixel-fifo]

While the DMG PPU scans OAM, CPU accesses in the `$FE00–$FEFF` range can corrupt
the row being scanned. The core distinguishes reads, writes, and reads combined
with the CPU's 16-bit increment/decrement unit. An internal address drive can
corrupt OAM without appearing as a read or write in the trace. The documented
row patterns use the modeled scan and bus phases, not revision-specific
electrical behavior. [Pan Docs OAM corruption bug][oam-corruption]

DMG OAM DMA starts copying two machine cycles after a write to `$FF46`. It
copies one byte per cycle for 160 cycles, and a restart resets the offset only
after that same delay. CPU reads from OAM return `$FF` during the transfer, and
reads on the DMA source bus see the byte being copied. HRAM and I/O remain
accessible. During active copies, the PPU skips sprite selection when DMA owns
OAM in Mode 2. In Mode 3 it uses the DMA destination word for sprite tile and
attribute reads. This is a machine-cycle approximation. DMA pauses in HALT and
STOP. During HALT the LCD keeps running and DMA still owns OAM. On Game Boy
Pocket, the held source byte and destination word can produce a phantom sprite,
as verified by Mooneye's reference frame. Other revisions use an approximate
held-bus model. Conflicting CPU writes to the transferred byte remain unmodeled.
[Game Boy Complete Technical Reference][gb-ctr] ·
[Pan Docs OAM DMA conflicts][dma-conflicts]

## Bus traces and serial timing

A trace row records the machine-cycle start, the modeled read or write phase,
the access kind, address and byte. Time is counted in half-dots so a
double-speed CGB CPU can share the timeline with devices that stay in the dot
clock domain. A machine cycle is eight half-dots at normal speed and four at
double speed. The current access phases use the
[external bus timing diagrams][bus-timing] as a starting point. The same phases
on internal RAM and I/O remain provisional.

The internal serial clock toggles on falling edges of divider bit 7 by default
and bit 2 when native CGB software selects fast serial through `SC`. Falling
serial clock edges shift the data at 8,192 or 262,144 bits per second,
respectively. Both rates double at double CPU speed. DMG and CGB compatibility
mode ignore the fast-clock bit. Writing `SC` does not reset the system divider.
A `DIV` write can rephase the clock or cause an immediate edge. The virtual
printer and the network cable can reply when the Game Boy drives the clock. A
cable peer can also clock the Game Boy externally. See the
[DMG-CPU B serial clock netlist][serial-netlist], lines 11585–11595.

[whichboot]:
  https://github.com/nitro2k01/whichboot.gb#reference-values-for-hardware
[pan-docs]:
  https://gbdev.io/pandocs/The_Cartridge_Header.html#0147--cartridge-type
[gb-memory]: https://iceboy.a-singer.de/doc/np_gb_memory.html
[sachen]: https://wiki.tauwasser.eu/view/Sachen_Mappers
[tpp1]: https://github.com/aaaaaa123456789/tpp1/blob/master/specification.md
[pan-docs-dmg-07-protocol]: https://gbdev.io/pandocs/Four_Player_Adapter.html
[adapter-timing]:
  https://github.com/bbbbbr/gbdk-gb-4-player/tree/main/hardware_data_and_notes
[joypad]:
  https://gekkio.fi/blog/2017/game-boy-research-status/#joypad-interrupts
[stop]: https://gbdev.io/pandocs/Reducing_Power_Consumption.html
[pixel-fifo]: https://github.com/gbdev/pandocs/blob/master/src/pixel_fifo.md
[oam-corruption]:
  https://github.com/gbdev/pandocs/blob/master/src/OAM_Corruption_Bug.md
[gb-ctr]: https://gekkio.fi/files/gb-docs/gbctr.pdf#page=137
[dma-conflicts]:
  https://gbdev.io/pandocs/OAM_DMA_Transfer.html#oam-dma-bus-conflicts
[bus-timing]:
  https://github.com/Gekkio/gb-ctr/blob/8a7a0128/appendix/external-bus.typ
[serial-netlist]:
  https://github.com/msinger/dmg-sim/blob/786f8c8a/dmg_cpu_b/dmg_cpu_b.sv#L11585
