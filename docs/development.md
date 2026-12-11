# Development

## Workspace

- [`super-rust-boy-core`](../crates/core) owns the emulated hardware and accepts
  ROM and save bytes. It has no filesystem, wall-clock, or SDL dependency.
  Import it as `super_rust_boy_core` in Rust.
- [`super-rust-boy`](../crates/frontend) owns the CLI, save files, and optional
  SDL3 desktop, terminal play, and SDL3 or CPAL audio playback.
- [`super-rust-boy-display`](../crates/display) shares display filters between
  the desktop, terminal, and browser players.
- [`super-rust-boy-web`](../crates/web) exposes the emulator to the browser
  through WebAssembly.

## Checks

Fetch the locked dependencies first if they are not cached
(`cargo fetch --locked`).

```sh
cargo fmt --all --check
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
cargo test --locked --offline --workspace
```

Default tests need neither stock boot ROMs nor downloaded test ROMs. For the
[stock-ROM-free release matrix][release-matrix], stage the pinned fixtures and
run `testroms/release-matrix.sh`. With SDL3 installed, use
`testroms/release-matrix.sh --sdl` to include desktop, debugger, audio, and
local networking tests. Add `--all-features` to the Clippy command to lint the
optional frontends. That also enables CPAL, so install the
[ALSA development dependencies](terminal.md#audio-and-playback-speed) on Linux.

## GitHub Actions

[CI](../.github/workflows/ci.yml) runs the default core suite on Fedora,
Ubuntu, Windows, and macOS. The Fedora job also tests SDL3 with offscreen video
and dummy audio, and CPAL with a virtual ALSA device. The web job builds the WebAssembly player
and runs the [Chromium integration test](../crates/web/tests/README.md).

These jobs need no external ROMs. Use the [release matrix][release-matrix]
for the additional fixture-backed tests.

## Code conventions

Use explicit numeric conversions, explicitly decode signed hardware bytes, and
use wrapping operations where the hardware wraps. Document each unsafe block's
invariant and give a reason for any lint exception.

[release-matrix]: ../testroms/README.md#stock-rom-free-release-matrix
