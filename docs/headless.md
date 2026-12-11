# Headless runner

The default build runs without SDL. Supply a ROM and a machine-cycle limit
without `--play`. Run this smoke test from the workspace root in Bash or Zsh:

```sh
cargo run --locked --example serial-smoke-rom > testroms/serial-smoke.gb
cargo run --locked -- testroms/serial-smoke.gb --max-m-cycles 33000 \
  --expect-serial $'PASS\n' --trace
```

Serial bytes go to stdout and the optional bus trace goes to stderr. With
`--expect-serial`, the run succeeds as soon as the expected prefix arrives and
fails on a mismatch or if the cycle limit is reached first. Without it, reaching
the cycle limit is successful. The limit includes boot unless you pass
`--skip-boot`.

## Saves and audio

Headless runs do not read or write saves unless you pass `--save PATH`. Create
the parent directory first. An existing save loads before boot and is replaced
only after a successful run. To play audio, build with `--features sdl3-audio`
or `--features cpal-audio` and pass `--audio`. This paces emulation to the
audio device without opening a window. If both backends are built, SDL3 is
the default. Pass `--audio-backend cpal` to choose CPAL. The
[terminal audio guide](terminal.md#audio-and-playback-speed) lists Linux
build requirements for CPAL.

Run `cargo run --locked -- --help` for all CLI options. See
[hardware selection and boot](emulation.md#hardware-selection-and-boot) for
model names and local boot ROM overrides.
