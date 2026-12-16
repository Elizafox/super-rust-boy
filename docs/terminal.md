# Terminal guide

## Build and launch

Terminal play needs Rust 1.95 or newer and an interactive terminal. The
default build runs without SDL or CPAL and starts with sound off. From
the workspace root:

```sh
cargo run --locked --release -- --terminal game.gb
```

See [hardware selection and boot](emulation.md#hardware-selection-and-boot)
for model names and local boot ROM overrides.

## Controls

When there is room below the game, the key legend shows the current playback
speed beside **+/−** and the configured boost speed beside **Space**. Timed
boosts also show their duration. The speed display follows key presses,
releases and timer expiry. Resizing the terminal updates the legend without
changing the space available for the picture.

| Button | Keyboard   |
| ------ | ---------- |
| D-pad  | Arrow keys |
| A      | Z          |
| B      | X          |
| Start  | Enter      |
| Select | Backspace  |

Press **Q**, **Escape**, or **Ctrl+C** to save and restore the terminal.
Rendering and keyboard capabilities are independent. Unix terminals without
enhanced keyboard reports approximate held keys using auto-repeat. Short taps
remain visible to the game for one emulated frame, even if the terminal
delivers the press and release together.

## Display

[graphitty](https://crates.io/crates/graphitty) renders the game picture.
On Unix, the default renderer (`auto`) probes for Kitty graphics, then Sixel,
and falls back to color half-blocks. On Windows, `auto` selects half-blocks
and requires an ANSI-capable console. Use `--terminal-renderer` to select
`kitty`, `sixel`, or one of these text renderers.

| Renderer | Samples per cell | Glyphs |
| --- | --- | --- |
| `spaces` | 1×1 | ASCII spaces with colored backgrounds |
| `blocks` | 1×2 | Half-blocks |
| `quadrants` | 2×2 | Quarter blocks |
| `sextants` | 2×3 | Sextants |
| `octants` | 2×4 | Octants |
| `braille` | 2×4 | Eight-dot Braille |

Text modes assume cells twice as tall as they are wide. At 80×36 cells,
`octants` and `braille` can sample all 160×144 Game Boy pixels. Each cell
uses at most two colors. If glyphs are missing or take two columns, try
`blocks` or `spaces`.

`--terminal-color-depth` sets a limit of `16`, `256`, or `truecolor` (default).
Sixel uses at most 256 colors. Kitty requires truecolor, so `auto` skips
Kitty at lower depths.

```sh
cargo run --locked --release -- --terminal game.gb \
  --terminal-renderer octants --terminal-color-depth 256
```

All renderers skip unchanged frames. Text renderers update changed cells.
By default, Kitty and Sixel send full images when pixels change. Kitty
alternates between two RGB images to keep the previous frame visible
during uploads.

Kitty uses lossless zlib compression for uploads and partial updates when
it saves bandwidth. Updates smaller than 256 bytes stay uncompressed.
The terminal probe checks only plain RGB uploads. If your terminal lacks
compression support, select Sixel or a text renderer.

Use `--terminal-partial-updates` to reduce traffic on compatible terminals.
Kitty then edits a single image in place and requires root-frame replacement
support. Each frame sends one rectangle enclosing all changed pixels to
avoid stalling Kitty with many small edits. Sixel needs isolated color
registers and must preserve unset bits.
These features cannot be detected automatically. If pixels stay stale or
change color unexpectedly, omit the flag.

For Kitty and Sixel, `--terminal-scale` accepts integer factors from 1 to 8.
The default is 1, and the image shrinks to fit when needed.
`--terminal-position center` centers the display with any renderer.
The default is `top-left`. The other positions are `top-right`,
`bottom-left`, and `bottom-right`. Pixel placement is aligned to text cells
and may be approximate if the terminal doesn't report pixel dimensions.

```sh
cargo run --locked --release -- --terminal game.gb --terminal-scale 2 \
  --terminal-position center --display-filter dmg
```

`--display-filter` accepts the same choices as desktop and web play. Use `none`
(the default) for sharp pixels, `dmg`, `mgb`, `mgl`, or `cgb` to approximate
a handheld panel, and `smooth` for bilinear sampling when the image is resized.
`lcd-grid` adds a neutral pixel grid. Panel colors work with every renderer,
but grid lines need at least 2× effective pixel scale. They won't appear in
text modes or when the terminal is too small.

## Audio and playback speed

Press **=** or **-** to change the base speed by 25 percentage points, or hold
**Space** to boost. Set launch values with `--speed` (25–400%, default 100%),
`--boost-speed` (100–800%, default 300%), and `--boost-duration-ms`. A zero
duration (the default) boosts until release. Terminals without release events
rely on key auto-repeat.

To enable sound without SDL, build with `cpal-audio` and pass `--audio`.
On Linux, CPAL needs the ALSA development files and `pkg-config` at build
time (`alsa-lib-devel` on Fedora or `libasound2-dev` on Debian and Ubuntu).

```sh
cargo run --locked --release --features cpal-audio -- --terminal game.gb \
  --audio --volume 60
```

To use SDL3 instead, build with `sdl3-audio` and follow the
[SDL3 setup instructions](desktop.md#build-and-launch). If both backends are
built, SDL3 is the default. Pass `--audio-backend cpal` to choose CPAL.

Use `--volume` (0–100%) to set the volume and `--mono` to mix the stereo
channels to mono. Audio plays on the host running the emulator.

## Link cable

The default build supports the same [BGB 1.4 cable](desktop.md#network-link-cable)
as the desktop frontend. To play on one computer, run these commands in
separate terminals. Use separate save files if both players use the same ROM.

```sh
super-rust-boy --terminal game.gb --save player1.srb-save --link-listen 127.0.0.1:8765
super-rust-boy --terminal game.gb --save player2.srb-save --link-connect 127.0.0.1:8765
```

Either end can also be a desktop or other BGB-compatible TCP peer. Use a
numeric IP address and port. The listener accepts one peer and runs the game
while waiting. Use loopback or a trusted network since the protocol has no
authentication or encryption.

When the key legend fits, it shows the cable status. Wait for **Connected**
before starting the game's link mode. While attached, the emulator runs at
100% and ignores speed and boost keys. If the cable drops, the game continues
at the configured speed and reports the error when you quit.

## Network infrared

Run a game in native Game Boy Color mode on each side. The terminal and
[desktop](desktop.md#network-infrared) frontends use the same Super Rust Boy
infrared protocol. To connect two terminals on the same computer, run

```sh
super-rust-boy --terminal game.gbc --save player1.srb-save --infrared-listen 127.0.0.1:8766
super-rust-boy --terminal game.gbc --save player2.srb-save --infrared-connect 127.0.0.1:8766
```

Wait for **[IR] Connected** in the key legend before starting the game's
infrared feature. Both emulators lock the speed setting to 100% and wait
for each other's clock updates to preserve pulse timing. Network latency
can slow play. If the peer disconnects, speed controls become available again.

## Server-arranged links on Unix

Use `--link-socket PATH` for BGB or `--infrared-socket PATH` for infrared.
Both connect to an existing Unix stream listener. Choose one link option per
process. Audio can use a separate `--audio-socket` at the same time.

```sh
super-rust-boy --terminal game.gb --link-socket "$session_dir/link.sock"
super-rust-boy --terminal game.gbc --infrared-socket "$session_dir/ir.sock"
```

The launcher must pair two players using the same protocol and relay their
streams in both directions. Each emulator sends its protocol's handshake
first, using the same eight-byte packets as TCP. The stream carries no pairing
metadata. Arrange the pair before launching the emulators so the handshake
can finish within five seconds.

## Play over SSH with local audio

On Unix, `--audio-socket PATH` sends raw 48 kHz, signed 16-bit little-endian
stereo PCM to a listening Unix socket. It works with the default build and
supports `--volume`, `--mono`, and the speed controls. Audio can drop if the
receiver falls behind. If the connection breaks, the game continues silently
and reports the error when you exit.

With OpenSSH, `socat`, and FFplay installed on the client, run the following
from a local terminal. Replace `host` with your SSH host and `game.gb` with
the path to the ROM there. The SSH server must allow reverse Unix socket
forwarding.

```sh
(
    local_dir=$(mktemp -d) || exit 1
    remote_dir=$(ssh host mktemp -d /tmp/srb-audio.XXXXXXXX) || {
        rmdir "$local_dir"
        exit 1
    }

    socat -u UNIX-LISTEN:"$local_dir/audio.sock" \
        EXEC:'ffplay -nodisp -autoexit -probesize 32 -analyzeduration 1 -f s16le -ar 48000 -ch_layout stereo -i -' &
    listener=$!

    ssh -t -o ExitOnForwardFailure=yes \
        -R "$remote_dir/audio.sock:$local_dir/audio.sock" \
        "super-rust-boy --terminal game.gb --audio-socket '$remote_dir/audio.sock'"

    kill "$listener" 2>/dev/null || true
    wait "$listener" 2>/dev/null || true
    rmdir "$local_dir"
    ssh host "rm -f '$remote_dir/audio.sock' && rmdir '$remote_dir'"
)
```

## Battery saves

Terminal and desktop play use the same battery save sidecar by default, such
as `game.gb.srb-save`. Pass `--save PATH` to use a different file.
