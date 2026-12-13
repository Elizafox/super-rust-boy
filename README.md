# Super Rust Boy

Super Rust Boy is a Game Boy-family emulator written in Rust. Play in an SDL3
window, a terminal, or a browser, or run ROMs headlessly. It includes
project-written boot ROMs for every supported model.

## Current features

- **Hardware.** Original Game Boy, Pocket, Light (same SoC as the Pocket, but
  a display filter exists for it), Color, Super Game Boy, and Super Game Boy 2.
  Game Boy Color supports native and monochrome compatibility modes. The Game
  Boy Advance is out of scope.
- **Desktop.** Keyboard and SDL gamepad input, in-game saves, save states, RTC
  editing, per-ROM cheats, display filters, speed controls, and game-supplied
  Super Game Boy borders.
- **Web.** Browser-local ROM loading, keyboard play, audio and speed controls,
  automatic saves with RTC persistence, and save file import and export.
- **Terminal.** Kitty graphics, Sixel, or Unicode half-block rendering, with
  keyboard play, battery saves, BGB link cables, CGB infrared, and optional audio.
- **Cartridges and peripherals.** GBX loading, MBC7 tilt, Game Boy Camera with
  PNG or webcam input, virtual Game Boy Printer, BGB-compatible two-player link,
  CGB network infrared, and a headless DMG-07 adapter.
- **Debugging and test automation.** A separate debugger with disassembly,
  breakpoints, watchpoints, and hardware inspectors. Headless runs support
  serial assertions and CPU bus tracing.

## Play in a window

From the workspace root, run with Rust 1.92 or newer and SDL 3.2 or newer:

```sh
cargo run --locked --release --features sdl3-frontend -- --play game.gb
```

Use the arrow keys for the D-pad, **Z** for A, **X** for B, **Enter** for Start,
and **Right Shift** for Select. The [desktop guide](docs/desktop.md) covers
setup, playback, and saves. Choose **Debugger** in the menu bar to open the
[debugger](docs/debugger.md).

## Play in a terminal

```sh
cargo run --locked --release -- --terminal game.gb
```

Use the arrow keys for the D-pad, **Z** for A, **X** for B, **Enter** for Start,
and **Backspace** for Select. The [terminal guide](docs/terminal.md) covers
rendering, filters, speed controls, saves, audio, and [link play](docs/terminal.md#link-cable).

## Play in a browser

Try the web frontend on the [live demo](https://super-rust-boy.elizafox.dev/).
Mobile and desktop web frontends are supported.

Install the [WebAssembly build tools](docs/browser.md#build-and-launch), then
serve the player from the workspace root:

```sh
./crates/web/build.sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/web
```

Open `http://127.0.0.1:8000` and choose or drop a ROM. The
[browser guide](docs/browser.md) covers touch controls, hardware selection, and
backing up saves.

## Headless runner

Run a ROM for a fixed number of machine cycles:

```sh
cargo run --locked -- game.gb --max-m-cycles 33000
```

See the [headless guide](docs/headless.md) for a serial smoke test, bus traces,
save files, and audio playback.

## Documentation

The [documentation index](docs/README.md) includes cartridge and hardware
references, developer setup, and the test ROM guide.

## License and contributions

Project-authored code is released under [The Unlicense](UNLICENSE). Bundled
[web fonts](crates/web/static/fonts/README.md) retain their own licenses.

Sign off each contribution commit with `git commit -s` to certify it under the
[Developer Certificate of Origin, version 1.1](DCO). To sign off the most recent
commit after creating it, use `git commit --amend --signoff`.
