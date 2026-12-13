# Terminal guide

## Build and launch

Terminal play needs an interactive terminal. The default build runs without
SDL or CPAL and starts with sound off. From the workspace root:

```sh
cargo run --locked --release -- --terminal game.gb
```

See [hardware selection and boot](emulation.md#hardware-selection-and-boot)
for model names and local boot ROM overrides.

## Controls

A key legend appears below the game when there is enough room. Resizing
the terminal updates the legend without changing the space available for
the picture.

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

On Unix, the default renderer (`auto`) probes for Kitty graphics, then Sixel,
and falls back to color half-blocks. On Windows, `auto` selects half-blocks
and requires an ANSI-capable console. Choose `kitty`, `sixel`, or `blocks`
with `--terminal-renderer` to override detection, for example when a terminal
multiplexer doesn't forward capability queries.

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
half-block mode or when the terminal is too small.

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
