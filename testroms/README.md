# Test ROMs

Run `cargo test --locked --workspace` from the workspace root. The default suite
generates its own ROMs, including the [serial smoke test](serial-smoke.rs).

## Stock-ROM-free release matrix

The release matrix runs the default tests and the external ROM suites using
built-in boot ROMs or skip-boot. For a fresh checkout, install Git, Python 3,
GNU Make, tar, Rust, ImageMagick 7 (`magick`), RGBDS v1.0.4, and WLA-DX
(`wla-gb` and `wlalink`). Keep RGBDS v1.0.4 on `PATH` and install v0.5.2
separately for `which.gb`.

```sh
git submodule update --init --recursive --depth 1
cargo fetch --locked
python3 testroms/stage-release-fixtures.py \
  --legacy-rgbds /path/to/rgbds-0.5.2/bin
testroms/release-matrix.sh
```

The submodules in [sources/](sources/) pin the test suites and their reference
data. Mooneye and SameSuite use the prebuilt ROMs in GameboyTestSuites. The
[staging script](stage-release-fixtures.py) also verifies SHA-256 hashes for the
Acid2 and MBC30 release ROMs and the v7.0 archive containing AGE, CGB Acid Hell,
rtc3test, and Strikethrough. It builds the source-only probes and
[rebuilds five GBMicrotest ROMs](rebuild-gbmicrotest-fixtures.sh) with corrected
delays or expected values.

Staging installs fixtures in `testroms/third-party/` for offline runs. After a
pin or build change, move the old directory aside, update the submodules, and
rerun staging. With SDL3 installed, run `testroms/release-matrix.sh --sdl` to
include the desktop, audio, debugger, and loopback tests.

### Model coverage

- **DMG.** Boot handoff and DMG Acid2 on revisions 0 and B, plus Mooneye,
  Blargg, GBMicrotest, and selected PPU timing probes.
- **Pocket and Light.** Built-in and skip-boot handoff, Acid2, and selected
  interrupt, timer, and PPU checks. Both profiles use CPU MGB expectations.
- **SGB and SGB2.** Boot signatures, logo tiles and map, multiplayer input, and
  SGB packet and border handling.
- **Native CGB.** CGB Acid2 on revisions 0, B, C, D, and E. CGB Acid Hell uses
  CGB C with skip-boot. Timing, DMA, speed-switch, and audio probes select
  revisions per case.
- **CGB in DMG compatibility mode.** DMG Acid2 on all five named CGB revisions,
  with boot-register and selected monochrome timing checks on CGB 0 and E.

The [Rust integration tests](../crates/core/tests/) specify the ROMs, hardware
revisions, boot paths, cycle limits, and pass conditions. For example,
[Acid2](../crates/core/tests/acid2.rs) compares pixels, while the
[Gambatte probes](../crates/core/tests/gambatte.rs) check timing-sensitive
results. To rerun a suite, select its Cargo test target:

```sh
cargo test --locked --offline -p super-rust-boy-core --release \
  --test mealybug -- --ignored
```

For stock boot comparisons, place the matching images in `bootroms/` and run:

```sh
cargo test --locked --offline -p super-rust-boy-core --release \
  --test boot --test acid2 -- stock_boot:: --ignored
```

## GBEmulatorShootout

The separate headless audit uses Shootout's ROMs, reference images, and
screenshot comparator. With Pillow, requests, and tqdm installed:

```sh
git submodule update --init --depth 1 -- testroms/sources/shootout
cargo build --locked --offline --release -p super-rust-boy-core \
  --example shootout_frames
python3 testroms/shootout.py testroms/sources/shootout \
  target/release/examples/shootout_frames /tmp/shootout.json
```

Use `--test SUBSTRING` to rerun matching cases. The JSON records the upstream
revision, verdicts, and captured frames. A mismatch or execution error returns a
nonzero exit status. `INFO` marks cases without a pass reference. For Mealybug,
the pinned Shootout uses DMG-blob images. The Rust suite uses DMG B captures
where available.

## WX=0 Mode 0 probe

Use RGBDS to build all three versions of the [DMG probe](wx-zero-mode0.asm).

```sh
for ref in 0 1 2; do
  probe="/tmp/wx-zero-mode0-$ref"
  rgbasm -D REFERENCE="$ref" -o "$probe.o" testroms/wx-zero-mode0.asm &&
  rgblink -o "$probe.gb" "$probe.o" &&
  rgbfix -v -p 0 -t "SRBWX0MODE0-$ref" "$probe.gb" || break
done
```

Run each ROM on the same DMG and photograph the result with the board revision.
Screen 1 measures from LCD enable. Screens 2 and 3 measure from the Mode 2
interrupt on the first and second frames respectively. Each row gives SCX (0–7),
then the first Mode 0 STAT and IF samples for WX=7 and WX=0. `FD` means already
active, `FE` reverted, and `FF` never active. The four result bytes per row also
appear at `$C000–$C01F` once `$C100` reads `$A5`.
