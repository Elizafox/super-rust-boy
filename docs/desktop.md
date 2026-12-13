# Desktop guide

## Build and launch

The desktop frontend requires Rust 1.92 or newer and SDL 3.2 or newer. On
Linux, the SDL3 runtime library is sufficient for linking. On other platforms,
make SDL3 available to both the linker and the application. Launch a game from
the workspace root:

```sh
cargo run --locked --release --features sdl3-frontend -- --play game.gb
```

Omit `--play game.gb` to open without a game, then choose **Open ROM…** or press
**Ctrl+O** (**Command+O** on macOS).

Open **Debugger** in the menu bar for breakpoints and hardware inspection. See
the [debugger guide](debugger.md).

## Controls

Use **Game → Pause** or **P** to stop emulated time, keep the last picture
visible, and silence playback. Press **P** again to resume. **Game → Reset** or
**Ctrl+R** (**Command+R** on macOS) saves battery RAM and RTC before restarting
with the current model and boot ROM. Reset leaves a paused game paused. If the
save or reload fails, the current game stays open.

The handheld window starts at 3× and keeps an integer scale when resized. It
uses nearest-neighbor sampling unless you select Smooth.

| Button | Default keyboard key | SDL gamepad |
| --- | --- | --- |
| D-pad | Arrow keys | D-pad |
| A | Z | East face button |
| B | X | South face button |
| Start | Enter | Start |
| Select | Right Shift | Back |

Open **Game → Keyboard Controls…** to remap the Game Boy buttons and MBC7
tilt keys. Select a binding and press the new key. If another control already
uses it, the two keys swap. Press **Escape** while choosing a key to cancel
that assignment. Use **Apply** to use the new bindings or **Restore Defaults**
and then **Apply** to reset them. Emulator shortcuts and **Tab** are reserved.
Bindings apply to all games and are saved on normal exit.

**Escape** asks before quitting. Choose **Cancel** or press **Escape** again to
return to the game. Closing the window quits directly.

## Audio and playback speed

Audio is on by default. The **Audio** menu controls volume and can mix both
stereo channels to mono without changing the emulated sound hardware.
`--no-audio` disables playback and its controls.

SDL3 is the default audio backend. To use CPAL for sound, add the
`cpal-audio` feature alongside `sdl3-frontend` and launch with
`--audio-backend cpal`. SDL3 still provides the window and gamepad support.
The [terminal audio guide](terminal.md#audio-and-playback-speed) lists Linux
build requirements for CPAL.

Use **Speed** to set the global base emulation speed from 25% to 400%. Use **−**
and **= / +** to adjust the loaded game's base speed by 25 percentage points.
Hold **Space** to boost temporarily. The boost target defaults to 300% and never
slows a faster base setting. Set a boost time limit in milliseconds to end the
boost even if you keep holding Space. Releasing Space always ends it. A time
limit of 0 (the default) means there is no limit while held. Pausing or
switching focus also cancels the boost.

For example, start at 75% and boost to 400% for up to 1.5 seconds.

```sh
cargo run --release --features sdl3-frontend -- game.gb --play --speed 75 \
  --boost-speed 400 --boost-duration-ms 1500
```

Audio tempo and pitch follow the selected speed. Above 100% speed, desktop
playback mixes audio on a worker thread. These settings do not affect headless
runs or CGB hardware double-speed mode.

Open **Game → Game Settings** to override base speed, boost speed, boost time
limit, or display filter for the loaded ROM. Each setting can return to its
global default independently. Overrides follow the ROM's contents, so moving or
renaming the ROM keeps its settings, but a patched ROM has its own. The
**Speed** and **Display** menus edit global defaults. Command-line speed and
filter flags take priority for that launch, including when switching games. With
`--speed`, the speed hotkeys adjust only the temporary launch speed.

## Display filters and palettes

Use the **Display** menu to change the filter without restarting the game, or
pass `--display-filter FILTER` to select it at launch.

| Filter | Appearance |
| --- | --- |
| `none` (default) | Original colors and sharp pixels |
| `dmg` | Olive-green Game Boy LCD |
| `mgb` | Near-gray Game Boy Pocket LCD |
| `mgl` | Cyan Game Boy Light with the backlight on |
| `cgb` | Softer colors and contrast like the reflective Color LCD |
| `lcd-grid` | Neutral pixel grid with the original colors |
| `smooth` | Bilinear scaling with the original colors |

For example, launch a Color game with the reflective panel look using
`game.gbc --play --model cgb --display-filter cgb`. The handheld presets are
visual approximations, not calibrated panel simulations. Their grid is hidden at
1× so it does not obscure pixels. The presets affect only the handheld LCD
viewport, including when a handheld has an optional SGB border. On SGB and SGB2,
the hardware presets leave the TV image unchanged, and the neutral grid and
smooth filters apply to the full TV image. Filters do not change the hardware
model, emulated palettes, debugger pixels, save states, or headless output.

Under **Display → Monochrome palette**, choose **Default**,
**Pokémon Red-inspired**, **Pokémon Blue-inspired**, or **Custom**. For Custom,
drag each RGB value or click it to enter a number. Shades 0–3 run from the
lightest to the darkest emulated shade. The four custom colors are remembered
when switching presets. Default keeps the selected filter's colors. An explicit
palette replaces its tint on four-shade handheld video while keeping the
filter's grid or scaling. Native CGB, CGB compatibility colors, and
game-supplied SGB colors and borders are unaffected, as are save states,
debugger pixels, and headless output.

## VSync

Under **Display → VSync**, **Off** is the default and keeps native pacing.
**Match fixed refresh** uses [RetroArch-style rate control][rate-control] and
matches the reported refresh rate (or a supported whole-number divisor) only if
it is within 1% of the current hardware model's frame rate. A Game Boy at
roughly 59.73 fps runs about 0.46% faster on a 60 Hz display in this mode. Audio
is resampled with a small queue-based correction, so pitch also shifts slightly.
The timing of emulated hardware relative to the rest of the console is
unchanged. If there is no close match, or the renderer cannot sustain it, VSync
stays on at native speed and the display may repeat or skip frames.

Choose **Native cadence (VRR)** to request VSync without matching a fixed rate.
Variable refresh must be enabled and supported by the display, graphics driver
and compositor. SDL does not activate VRR for the app. Both modes suspend during
non-100% playback or a connected network link. Presentation depends on the
renderer and compositor.

## Hardware model and boot ROM

Choose **Game → Hardware model** to select the model. Changing it restarts the
current game after saving battery RAM and RTC. If the game cannot run on the new
model, it stays open on the previous one. **Automatic** selects CGB for
Color-enhanced or Color-only cartridges and DMG for monochrome cartridges based
on the cartridge header, not the filename. This applies each time you open a
ROM. A manual menu selection is saved and takes precedence over detection.
`--model` overrides the saved setting for that launch. Use `--force-model MODEL`
instead to allow a model the cartridge header declares incompatible. This choice
applies for the launch only and is not saved in desktop preferences.

Under **Game → Boot ROM**, choose **Built-in** or **Choose file…** for the
current model. A successful change restarts the current game after saving
battery RAM and RTC. The selected path is remembered for that exact model.
Choose an image that matches the model. The frontend checks the file size, but
not the image's hardware revision. If a saved path is no longer usable, the
frontend reports it and uses the built-in boot ROM instead.

`--boot-rom PATH` sets the initial model's file. In Automatic mode it must match
the detected model of the first ROM you open. Use `--model` to run a
Color-enhanced cartridge with a monochrome boot image. `--skip-boot` remains a
command-line option and applies to models whose boot choice you haven't changed
in the menu.

## Preferences

The desktop app saves preference changes on normal exit. It remembers the
hardware model, custom boot ROM paths per model, SGB border preference, display
filter, monochrome palette, VSync mode, volume and mono mix, speed and boost
settings, per-ROM overrides, keyboard bindings, real-time RTC preference, and
link device. It does not reopen the last game or move any per-ROM files.
Command-line options override saved settings for that launch without rewriting
them. Headless runs do not read or write desktop preferences.

On Linux, preferences live in `$XDG_CONFIG_HOME/super-rust-boy/settings.conf`
(or `~/.config/super-rust-boy/settings.conf`). On macOS the same directory is
under `~/Library/Application Support`, and on Windows it is under `%APPDATA%`.
Remove the file while the emulator is closed to restore the defaults.

## Saves and cartridge clocks

For games with persistent saves, play mode loads and writes the save beside the
ROM by default. For example, `game.gb` uses `game.gb.srb-save` for both
cartridge RAM and RTC. The file is replaced on a normal exit or before switching
games. If saving the current game or loading the next one fails, the current
game stays open. Use `--save PATH` to choose another location for the ROM named
at launch, for example if that ROM's directory is read-only. Other games opened
from the chooser use their own sidecars.

**Game → Import Save…** imports a `.sav` for the open ROM and restarts the game
after replacing its native save. The source file is left alone.
**Game → Export Save…** writes a separate `.sav` without changing the active
save.

These commands support raw battery SRAM for ROM+RAM, MBC1, MBC3/MBC30, and MBC5
cartridges. RTC cartridges can also import the 44- and 48-byte
[BGB/VBA clock footers](https://bgb.bircd.org/rtcsave.html) and export the
48-byte version. A raw SRAM import keeps the current cartridge clock. Match the
save to the ROM yourself. Raw saves carry no cartridge ID, so the emulator can
validate their size and any RTC footer but cannot identify the game that wrote
them. MBC2 and other mapper-specific formats continue to use the native save.

**Game → Adjust Cartridge Clock…** opens a paused editor for games with an RTC.
It shows the cartridge's own day counter or calendar. Applying an edit changes
the live clock without changing its running or halted state. A game that reads a
latched copy sees the change the next time it refreshes that copy. The change is
included in the next save.

Enable **Game → Real-time RTC** to keep the cartridge clock at one second per
real second through slow motion, fast-forward, and pauses. It preserves the time
set in the game and still honors a cartridge's own halt flag. The setting is off
by default and is remembered between desktop sessions. Loading a save state
restores the saved clock value and resumes counting from there. Headless runs
continue to use emulated time.

## Save states

**Game → Save State** and **Game → Load State** share one slot beside each ROM,
such as `game.gb.srb-state`. Saving replaces that slot and is available after
the boot ROM finishes. Loading requires the same ROM bytes and hardware model.
It restores the game in place without changing whether it is paused. Loading
also rewinds cartridge RAM and the RTC in memory. It does not write the in-game
save immediately, but the next save will use the restored RAM and RTC.
Save-state compatibility across emulator versions is not guaranteed. Live
network sessions and webcams are not restored.

## Cheats

**Game → Cheats…** opens a separate, resizable window for the current ROM. Add a
description and enter six- or nine-digit Game Boy Game Genie codes (with or
without dashes) or eight-digit GameShark codes. Use **Paste codes** or paste
directly into the code field with Ctrl+V (Command+V on macOS). Enter one code
per line or separate codes with `+` to group up to 128 codes under one checkbox.
New manual entries start disabled. Select an entry to edit or remove it, and
choose **Save & Apply** to activate the edited list without closing the window.

**Import .cht…** appends supported entries from
[RetroArch's cheat database][cheat-database]. Choose a file from
`Nintendo - Game Boy` or `Nintendo - Game Boy Color`. Match the file to the
exact version of your ROM. The import preserves descriptions, code groups,
order, and enabled flags in the draft, and reports unsupported entries and
duplicates. RetroArch's own memory-search cheats are not supported. A group with
an invalid or unsupported code is skipped as a whole. Nothing is enabled in the
game until you save.

Nine-digit Game Genie codes only affect ROM reads that match their original
byte. If several enabled codes match one read, the first one in the list wins. A
code that doesn't match the current bank can still match after a bank switch.
The selected cheat's **Runtime status** distinguishes a current mapping match
from a code that has actually supplied a byte.

GameShark codes write cartridge RAM, work RAM, its echoes, or high RAM once per
VBlank after boot, in list order. No writes occur while the LCD is off. Selector
`01` uses the currently mapped bank. Selectors `80`–`8F` target a specific
standard cartridge RAM bank at `A000`–`BFFF`, and `90`–`97` can target a
specific work RAM bank on Game Boy Color. A missing cartridge RAM bank is
skipped. Cheats do not write RTC or other cartridge peripheral registers.
Changes to battery-backed RAM are included in normal saves. Disabling a code
stops future writes without undoing earlier ones.

Cheat lists are stored beside the ROM in `game.gb.srb-cheats` and tied to the
exact cartridge image. Existing single-code sidecars still load. Neither cheat
format rewrites the ROM. Loading a save state keeps the enabled cheat list and
restores RAM until the next GameShark write.

## Super Game Boy

Select **Game → Hardware model → Super Game Boy** or **Super Game Boy 2**, or
pass `--model sgb` or `--model sgb2`. The first model uses the faster NTSC SGB
clock (about 4.295 MHz). SGB2 uses the handheld rate (about 4.194 MHz). Both can
start with the built-in boot ROM, a matching local 256-byte boot image, or
`--skip-boot`.

To keep the selected handheld's clock and color behavior, use
**Game → SGB border at handheld speed** or pass `--sgb-border`. Enabling or
disabling this for a running SGB-enhanced game saves its battery state and
restarts it so it can detect the adapter. On DMG and in CGB monochrome
compatibility mode, the border comes from the running game and can update live.
For a dual-mode game running in native CGB mode, the emulator briefly boots a
separate SGB2 copy to capture the initial border, then displays it around the
live CGB picture. The capture can add a short delay when loading. It has a
three-emulated-second budget, never writes to the real save, and does not change
CGB palettes or clocks. Borders captured this way are static. If the game does
not upload one during capture, the CGB picture is shown on its own.

SGB models support game-supplied borders, palettes, regional coloring, screen
masks, and multiplayer requests. Desktop SDL gamepads fill up to four player
slots in connection order. Their D-pad, east and south face buttons, Start, and
Back map to the Game Boy controls. The keyboard continues to control player one.

This is high-level SGB emulation. It does not run SNES firmware, emulate the
SNES menu or its built-in borders, execute uploaded SNES code, or play SNES
sound effects. The default palette and transfer timing are approximated.

## Game Boy Printer

Choose **Link Port → Game Boy Printer**, then use the game's own print command.
Choose **Link Port → Save Print as PNG…** to save the paper through a native
file dialog. Multiple print strips are joined in order, including their paper
margins. Use **Clear Printer Feed** after exporting to start a new roll. The
feed stays in this window until cleared, including when you disconnect the
printer or switch games. It is separate from save states, which retain the
emulated printer and in-progress serial exchange.

The printer is virtual. Physical printers are not supported. Print time and
thermal exposure are approximations, and PNG output is independent of the
selected display filter. [Game Boy Printer protocol][printer]

## Network link cable

Load a ROM in both emulators. In one, choose **Link Port → Listen for BGB…**. In
the other, choose **Link Port → Connect to BGB…** and enter the first emulator's
IP address and port. Both can use `127.0.0.1:8765` on the same computer. Across
a LAN, listen on the host's LAN address and connect to that address. Start the
game's link mode after both ends connect.

The cable uses BGB 1.4 over TCP for two players and supports normal and CGB fast
serial, including double speed. The sender shifts at its selected hardware rate.
The receiver applies the incoming byte as a unit at the mapped transfer time and
acknowledges it only after completing the receive. The network cable does not
reproduce individual external clock timings. Play uses 100% speed while the
cable is attached. A reset, ROM or model change, save-state load, or debugger
step disconnects the cable. The printer and the network cable cannot be attached
at the same time. [BGB 1.4 link protocol](https://bgb.bircd.org/bgblink.html)

## Network infrared

For desktop play, load a CGB game on each side. Choose
**Link Port → Listen for Infrared…** on one side and
**Link Port → Connect via Infrared…** on the other. Use `127.0.0.1:8766` on the
same machine, or enter the listening machine's LAN address on both sides. Once
connected, start the game's IR feature on both machines. Use
**Disconnect Network Link** when finished.

Network IR uses a Super Rust Boy protocol over TCP. It runs one peer at a time
and targets 100% speed. Both games wait for confirmed peer progress, so higher
latency can slow emulation. A reset, ROM or model change, state load, or
debugger step disconnects the session.

## Tilt and camera

On an MBC7 cartridge, tilt with **WASD** by default or the first controller's
**left analog stick**. Tilt is separate from the Game Boy D-pad. Held tilt keys
take priority on their axes. Releasing the controls or leaving the window
centers the sensor.

With a Game Boy Camera cartridge loaded, choose **Game → Import Camera PNG…**.
The desktop center-crops the image to 128×112, converts it to grayscale, and
uses it for subsequent shots. Transparent areas blend onto neutral gray.
**Clear Camera Input** restores the neutral image. Reopening or resetting the
cartridge also clears the source. Photos are stored in the normal save.

For live input, choose **Game → Choose Webcam…**, select an SDL3 camera, and
approve access if prompted. The menu bar shows when the webcam is pending or on.
The game uses the latest frame when it takes a shot. **Stop Webcam** returns to
neutral gray. Importing a PNG, resetting, loading a state, switching games, or
quitting closes the webcam. A saved state can contain the current input image,
but restoring it does not reopen the webcam.

[rate-control]:
  https://docs.libretro.com/development/cores/dynamic-rate-control/
[cheat-database]:
  https://github.com/libretro/libretro-database/tree/master/cht
[printer]:
  https://raw.githubusercontent.com/gbdev/pandocs/master/src/Gameboy_Printer.md
