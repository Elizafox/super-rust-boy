# Debugger

## Execution

Open **Debugger** from the play window's menu bar. It opens a resizable window
and leaves the game running unless you pause or hit a breakpoint. Closing the
debugger does not close the game or clear its breakpoints and watchpoints.
Select **Debugger** again to reopen or raise it.

The Execution view shows CPU registers, interrupt flags, LCD line and status,
and the last 256 CPU bus accesses. Pause to **Step instruction** or
**Step M-cycle**. Instruction stepping finishes an in-progress instruction or
interrupt entry, or advances one cycle if the CPU remains halted or stopped.
Manual steps are silent.

The Execution disassembly shows mapped instruction bytes, mnemonics, and direct
branch targets from PC. If the debugger observed the start of an in-flight
instruction, the listing stays anchored to that instruction while you step its
machine cycles. Click an instruction row to toggle its PC breakpoint. The
listing uses the currently mapped memory, not a record of the bytes fetched by
the CPU.

PC breakpoints stop at instruction boundaries before fetch or interrupt
arbitration. Read/write watchpoints stop after the matching CPU bus access.
Enter hexadecimal addresses such as `0150` or `FF40`, and click an entry's × to
remove it. Breakpoints and watchpoints still work when the debugger is closed.
They reset when switching ROMs. Reset and state loading clear the trace but keep
those settings for the current ROM.

## Memory and cartridge

The **Memory** tab shows the full mapped address space in hex and ASCII. Jump to
a hex address, PC, SP, or a memory region. Select a byte and pause to edit
mapped RAM. Edits use the current bank, bypass LCD/DMA access restrictions, and
do not advance time or trigger CPU watchpoints. ROM, I/O, and unmapped addresses
are read-only. Cartridge RAM must be enabled and mapped by the game, and any
edits to it are included in normal saves.

The **Cartridge** tab shows the ROM header, cartridge type, storage sizes, and
live mapper registers. It distinguishes the raw bank registers from the physical
banks mapped into the CPU address space. Click an address range to inspect it in
**Memory**. On timer-equipped MBC3 cartridges the tab also shows live and
latched RTC registers without latching or advancing the clock.

## PPU and APU

The **PPU** tab has five views:

- **BG / Window Map** shows either map selected by LCDC or either raw map. The
  Background view outlines the scrolling LCD viewport, including wrapping.
  Enable **Grid** to mark the boundaries between 8×8 tiles. Hover or click a
  cell to inspect its tile address and attributes.
- **Tiles** shows the full tileset for either available VRAM bank, with raw
  shades or a background palette.
- **Sprites (OAM)** previews all 40 entries using the current sprite size,
  flips, banks, palettes, and transparency. Hover or click to see the raw OAM
  bytes and screen position.
- **Palettes** shows the effective background and object colors.
- **Registers** shows the PPU register values, current LCD mode, scanline, and
  dot.

The graphics views inspect current VRAM and OAM without changing emulation. They
do not reconstruct earlier pixels or mid-scanline register writes from the
displayed frame.

The **APU** tab shows the live state of all four channels, including DAC and
length status, routing, digital levels, channel-specific settings, and wave RAM.
**Mute** and **Solo** control the desktop monitoring mix only and do not change
emulated registers, timing, or save states. Solo overrides mutes until cleared.
The inspector still works with `--no-audio`.

## Timing and interrupts

The **Timing & Interrupts** tab shows the current CPU speed, the full divider,
DIV/TIMA/TMA/TAC, the selected divider tap and its gated signal, and the TIMA
reload phase. It lists each interrupt's request and enable bits, pending
priority, IME and delayed EI state, and the next phase of any in-flight
interrupt entry. **Break on dispatch** pauses before the selected interrupt's
vector cycle, after the CPU has pushed the return address and resolved the
handler. These breakpoints apply while the debugger window is closed. Run or
step from a dispatch stop to continue through that interrupt.

The DMA section shows OAM startup, restart, and copy progress. In native CGB
mode it also shows GDMA or HDMA progress and whether VRAM DMA takes the next CPU
cycle. Use machine-cycle stepping to follow those transitions without changing
the machine through the inspector.

## Serial and peripherals

The **Serial** tab shows SB and SC, clock selection, and transfer progress. Its
text and timestamped byte views retain the last 1,024 transmitted bytes,
including output from before the debugger window opened. Copy and Clear work on
the debugger log only. Resetting, loading a state, or switching games clears the
log. External-clock transfers still wait for an external clock, which the
virtual printer does not supply.

The **Link** tab shows the BGB cable or network IR connection, its endpoint,
queued input, and the attached serial accessory. In native CGB mode it also
shows the RP register, IR LED, and receiver state.

The **Printer** tab shows the printer status and error bits, buffered bytes, and
remaining busy time. It previews the latest 160 rows of paper.
**Save Print as PNG…** exports the entire feed.

The **Camera** tab shows the active PNG or webcam source, a grayscale sensor
preview, and the current capture registers and timing. It also offers the
desktop's camera input controls.

The **Joypad** tab shows held buttons, the selected JOYP rows, and the
active-low contact levels that feed the interrupt filter and STOP wake. It also
shows the active SGB controller and distinguishes controller ID readback from
button contacts. Send inputs to the game window while it is running to watch
them change.
