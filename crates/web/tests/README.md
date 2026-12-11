# Browser integration test

From the workspace root, with Node.js, npm, and the WebAssembly build tools from
the [browser setup guide](../../../docs/browser.md#build-and-launch):

```sh
./crates/web/build.sh
npm install --prefix target/web-test --no-save playwright@1.62.1
./target/web-test/node_modules/.bin/playwright install chromium
PLAYWRIGHT_MODULE="$PWD/target/web-test/node_modules/playwright/index.mjs" \
  node crates/web/tests/browser.mjs
```

The test starts an ephemeral server on loopback and launches headless Chromium.
It generates its own small Game Boy ROM, so it does not depend on stock boot
images or external test ROMs. It checks canvas output, reset, model switching
and rejection, display filters, nonzero Web Audio samples, measured emulation
speed, timed boost and release, keyboard-driven RAM writes, IndexedDB migration
and configurable autosave, in-game RTC reads and clock continuity, save import
and export, and persistent save states with and without battery RAM. It also
checks that touch controls stay hidden on desktop and tests mobile layout,
theming, taps, simultaneous inputs, and release on cancellation or collapse.
The camera test feeds a synthetic video stream through the player and checks
guest shutter captures in battery RAM, permission denial, and stream cleanup.
