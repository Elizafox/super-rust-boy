# Browser guide

## Build and launch

From the workspace root, install the WebAssembly target and matching
wasm-bindgen CLI, then serve the built site:

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.130
./crates/web/build.sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/web
```

The contents of `target/web` can be served by any static host that serves
`.wasm` as `application/wasm`. For the browser integration test, see the
[web frontend test instructions](../crates/web/tests/README.md).

## Open a game

Open `http://127.0.0.1:8000`, then select or drop in a `.gb`, `.gbc`, or `.gbx`
ROM. **Model** defaults to auto-detecting Game Boy or Game Boy Color. You can
also select a hardware model or revision explicitly, including Game Boy Pocket,
Game Boy Light, and Super Game Boy. Changing the active model restarts the game
and preserves its in-game save.

**Reset** restarts the current game on the same model without clearing its
in-game save or cartridge clock.

## Controls and playback

The arrow keys are the D-pad, **Z** is A, **X** is B, **Enter** is Start, and
**Right Shift** is Select. On phones and tablets, **Touch controls** below the
screen provides a collapsible D-pad, A/B, Start, and Select. Use the **Sound**
toggle below the screen to enable audio. The desktop debugger is not available
in the browser.

With the game screen focused, use **−** and **= / +** to adjust speed in
25-point steps between 25% and 400%. The same controls are available as buttons.
Hold **Space** or the **Boost** button to temporarily run at 300% (or the base
speed if it is faster). **Boost settings** lets you change the target and set an
optional time limit. Audio pitch and tempo follow playback speed, while the
cartridge RTC still tracks real time.

## Display

**Display filter** changes the picture without restarting. The browser uses the
same handheld color profiles as desktop play, and also offers a neutral pixel
grid and smooth scaling. Handheld tints leave the Super Game Boy TV image
unchanged.

**Theme** changes the page colors independently of the model and display filter.
Choose LCD Green, DMG Original Gray, Pocket Silver, Light Gold, or Game Boy
Color Grape or Teal. The browser remembers your choice.

## Game Boy Camera

With a Game Boy Camera ROM loaded, select **Start Webcam** and allow camera
access in your browser. Webcam access requires HTTPS or localhost. The player
center-crops the latest webcam frame to 128×112 and converts it to grayscale
for the cartridge to use when you take a photo. Frames are processed locally.
The player does not request microphone access.

**Stop Webcam** releases the camera and returns the sensor to neutral gray.
Resetting, switching games or models, importing a save, loading a save state,
or navigating away also stops the webcam. A save state may restore a sensor
image, but it never reopens the webcam. Photos are part of the in-game save.

## Saves and save states

ROMs are read locally and not uploaded or retained by the site.
**Auto-save in-game saves** is on by default. It stores changes to
battery-backed saves in IndexedDB every two seconds and before switching ROMs or
restarting. Turn it off to save manually instead. Reopen the same ROM to resume
its stored save, even if the file was renamed. Saves and the auto-save
preference are specific to the browser profile and site origin.

Use **Save now** before closing if you just saved in-game. Use
**Export .srb-save** for a native backup, or **Export .sav** to exchange saves
with other emulators on cartridges that support it. Importing a save restarts
the game, so export current progress before replacing it if you want to keep it.

**Save State** captures the running game after boot, even on a cartridge without
a battery. There is one slot per ROM and hardware model in this browser.
**Load State** restores that moment, including in-game save RAM and the
cartridge clock. The clock resumes from the restored time, and the next in-game
save or auto-save will use the restored RAM and clock.
