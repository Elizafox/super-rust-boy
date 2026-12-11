# Documentation

- [Desktop guide](desktop.md) for controls, saves, cheats, and peripherals.
- [Terminal guide](terminal.md) for renderers, filters, speed, and audio.
- [Browser guide](browser.md) for setup, touch controls, and browser saves.
- [Headless guide](headless.md) for serial assertions, bus tracing, and saves.
- [Debugger guide](debugger.md) for execution controls and hardware inspectors.
- [Emulation reference](emulation.md) for hardware models, boot ROMs, cartridge
  support, and timing.
- [Test ROM guide](../testroms/README.md) for fixtures, test commands, and
  verification coverage.
- [Developer guide](development.md) for the workspace layout and checks.

## Hardware references

Local snapshots under `docs/reference/` are not build dependencies. The
directories retain the source layouts and upstream license files.

- [Pan Docs](https://github.com/gbdev/pandocs) in `reference/pandocs/`, revision
  `37e1ddd3a73a9ca958f875df435943211226daec`.
- [GB: Complete Technical Reference][gb-ctr] in
  `reference/gb-ctr/`, revision `8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21`.
- [gb-opcodes](https://github.com/gbdev/gb-opcodes) in `reference/gb-opcodes/`,
  revision `376f61c86fdac2048f7ce5fe838ae756b306017e`.

Start with `pandocs/src/Memory_Map.md` and the relevant peripheral chapter. Use
`gb-ctr/appendix/external-bus.typ` and the SM83 chapters for timing detail, and
`gb-opcodes/Opcodes.json` to cross-check opcode coverage. GB-CTR is available
locally as Typst source. Its
[rendered PDF](https://gekkio.fi/files/gb-docs/gbctr.pdf) is available upstream.

[gb-ctr]: https://github.com/Gekkio/gb-ctr
