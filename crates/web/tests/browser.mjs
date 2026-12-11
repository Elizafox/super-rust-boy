// SPDX-License-Identifier: Unlicense

// Run after crates/web/build.sh, with Playwright and Chromium installed.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';
import { test } from 'node:test';

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright');
const site = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'web');
const mime = new Map([
    ['html', 'text/html'], ['js', 'text/javascript'], ['css', 'text/css'], ['wasm', 'application/wasm'],
    ['woff2', 'font/woff2'],
]);

// Paint tile 0 and play a tone. A writes RAM and sets the clock, B reads the
// latched RTC seconds back to RAM. Both change the DMG palette to mark success.
function makeRom(color = false, battery = true) {
    const rom = Buffer.alloc(32 * 1024);
    rom.set([0xc3, 0x50, 0x01], 0x100); // jp $0150
    rom.write('WEB SMOKE', 0x134);
    rom[0x143] = color ? 0xc0 : 0;
    rom[0x147] = battery ? 0x10 : 0;
    rom[0x149] = battery ? 2 : 0;
    for (const byte of rom.subarray(0x134, 0x14d)) rom[0x14d] -= byte + 1;
    rom.set([
        0xf3,                           // di
        0xaf, 0xe0, 0x40,               // LCD off
        0x3e, 0xe4, 0xe0, 0x47,         // DMG palette
        ...(color ? [                   // CGB BG color 3 = red
            0x3e, 0x86, 0xe0, 0x68, 0x3e, 0x1f, 0xe0, 0x69, 0xaf, 0xe0, 0x69,
        ] : []),
        0x21, 0x00, 0x80, 0x06, 16,     // hl = $8000; b = 16
        0x3e, 0xff, 0x22, 0x05, 0x20, 0xfc, // fill tile 0
        0x3e, 0x91, 0xe0, 0x40,         // LCD on
        0x3e, 0x80, 0xe0, 0x26, 0xe0, 0x11,
        0x3e, 0x77, 0xe0, 0x24, 0x3e, 0x11, 0xe0, 0x25,
        0x3e, 0xf0, 0xe0, 0x12, 0xaf, 0xe0, 0x13, 0x3e, 0x87, 0xe0, 0x14,
        0x3e, 0x0a, 0xea, 0x00, 0x00,   // enable RAM and RTC
        0x3e, 0x10, 0xe0, 0x00,         // select action buttons
        0xf0, 0x00, 0xcb, 0x47, 0x20, 0x19, // poll; if A is up, check B
        0xaf, 0xea, 0x00, 0x40,         // select RAM bank 0
        0x3e, 0x5a, 0xea, 0x00, 0xa0,   // store save marker
        0x3e, 0x08, 0xea, 0x00, 0x40,   // select RTC seconds
        0x3e, 20, 0xea, 0x00, 0xa0,     // write 20 seconds
        0x3e, 0x24, 0xe0, 0x47,         // white tile to signal the write
        0x18, 0xe1,                     // back to button polling
        0xcb, 0x4f, 0x20, 0xdd,         // loop while B is released
        0xaf, 0xea, 0x00, 0x60,         // write 0 then 1 to the RTC latch
        0x3c, 0xea, 0x00, 0x60,
        0x3e, 0x08, 0xea, 0x00, 0x40,   // select RTC seconds
        0xfa, 0x00, 0xa0, 0x47,         // read latched seconds into B
        0xaf, 0xea, 0x00, 0x40,         // select RAM bank 0
        0x78, 0xea, 0x01, 0xa0,         // save latched seconds in RAM
        0x3e, 0x24, 0xe0, 0x47,         // white tile to signal the read
        0x18, 0xbe,                     // back to button polling
    ], 0x150);
    return rom;
}

const file = (name, buffer) => ({ name, buffer, mimeType: 'application/octet-stream' });
const time = 1_800_000_000;
const savedSeconds = sav => sav.readUInt32LE(8192);

function makeCameraRom() {
    const rom = Buffer.alloc(128 * 1024);
    rom.set([0xc3, 0x50, 0x01], 0x100);
    rom.set([0xfc, 2, 4], 0x147);
    for (const byte of rom.subarray(0x134, 0x14d)) rom[0x14d] -= byte + 1;
    const program = [];
    const write = (address, value) => program.push(0x3e, value, 0xea, address & 255, address >> 8);
    write(0x0000, 0x0a);
    write(0x4000, 0x10);
    write(0xa002, 3);
    for (let i = 0; i < 48; i++) write(0xa006 + i, [64, 128, 192][i % 3]);
    write(0xa000, 1);
    // Wait for the shot to finish, then capture again.
    program.push(0xfa, 0x00, 0xa0, 0xe6, 1, 0x20, 0xf9, 0x18, 0xf2);
    rom.set(program, 0x150);
    return rom;
}

async function checkWebcam(page, url, rom) {
    try {
        await page.addInitScript(() => {
            navigator.mediaDevices.getUserMedia = async constraints => {
                if (!constraints.video || constraints.audio !== false) throw new Error('Expected video only.');
                if (window.cameraMode === 'denied') throw new DOMException('Permission denied', 'NotAllowedError');
                if (window.cameraMode === 'pending') {
                    await new Promise(resolve => { window.allowCamera = resolve; });
                }
                const canvas = document.createElement('canvas');
                canvas.width = 256;
                canvas.height = 112;
                const ctx = canvas.getContext('2d');
                const stream = canvas.captureStream(30);
                const [track] = stream.getVideoTracks();
                window.cameraTrack = track;
                function draw() {
                    if (track.readyState === 'ended') return;
                    ctx.fillStyle = 'black';
                    ctx.fillRect(0, 0, 256, 112);
                    ctx.fillStyle = 'red';
                    ctx.fillRect(64, 0, 64, 112);
                    ctx.fillStyle = 'white';
                    ctx.fillRect(128, 0, 64, 112);
                    requestAnimationFrame(draw);
                }
                draw();
                return stream;
            };
        });
        await page.goto(url);
        await openRom(page, 'ordinary.gb', rom);
        assert.ok(!(await page.locator('#camera-controls').isVisible()));
        await openRom(page, 'camera.gb', makeCameraRom());
        const start = page.getByRole('button', { name: 'Start Webcam' });
        const stop = page.getByRole('button', { name: 'Stop Webcam' });
        const cancel = page.getByRole('button', { name: 'Cancel Webcam' });
        const assertTrackStopped = async () => {
            assert.equal(await page.evaluate(() => window.cameraTrack.readyState), 'ended');
        };
        const photo = async expected => {
            let actual;
            for (let i = 0; i < 10; i++) {
                const save = await download(page, '#export-native');
                assert.equal(save.subarray(0, 7).toString(), 'SRBSAVE');
                const ram = save.subarray(-128 * 1024); // Camera RAM is the final field.
                actual = [ram[0x100], ram[0x101], ram[0x180], ram[0x181]];
                if (expected.every((byte, index) => byte === actual[index])) return;
            }
            assert.deepEqual(actual, expected);
        };

        await page.evaluate(() => { window.cameraMode = 'denied'; });
        await start.click();
        await page.getByText(/Webcam unavailable.*Permission denied/).waitFor();
        await page.evaluate(() => { window.cameraMode = 'allowed'; });
        await start.click();
        await stop.waitFor();
        await photo([0, 255, 0, 0]); // cropped red and white become shades 2 and 0.
        await stop.click();
        await assertTrackStopped();
        await photo([255, 0, 255, 0]); // neutral sensor becomes shade 1.

        await start.click();
        await stop.waitFor();
        await page.locator('#save-state').click();
        await page.getByText('State saved in this browser.').waitFor();
        await page.locator('#load-state').click();
        await page.getByText('State loaded.').waitFor();
        await assertTrackStopped();
        await photo([0, 255, 0, 0]); // restore the sensor image, not the stream.

        await start.click();
        await stop.waitFor();
        await page.locator('#reset').click();
        await start.waitFor();
        await assertTrackStopped();

        await page.evaluate(() => {
            window.cameraMode = 'pending';
            window.cameraTrack = undefined;
        });
        await start.click();
        await cancel.waitFor();
        await openRom(page, 'other.gb', rom);
        await page.evaluate(() => window.allowCamera());
        await page.waitForFunction(() => window.cameraTrack?.readyState === 'ended');
        assert.ok(!(await page.locator('#camera-controls').isVisible()));
    } finally {
        await page.close();
    }
}

async function download(page, selector) {
    const event = page.waitForEvent('download');
    await page.locator(selector).click();
    return readFile(await (await event).path());
}

async function openRom(page, filename, rom) {
    await page.locator('#open').waitFor();
    await page.waitForFunction(() => !document.getElementById('open').disabled);
    await page.locator('#rom-file').setInputFiles(file(filename, rom));
    await page.waitForFunction(name => document.getElementById('game-name').textContent === name, filename);
}

async function screenHasPixel(page, rgb, x = 0, y = 0) {
    function pixel({ x, y }) {
        const canvas = document.querySelector('canvas');
        return Array.from(canvas.getContext('2d').getImageData(x, y, 1, 1).data);
    }
    try {
        await page.waitForFunction(({ expected, x, y }) => {
            const dot = document.querySelector('canvas').getContext('2d').getImageData(x, y, 1, 1).data;
            return expected.every((value, i) => dot[i] === value);
        }, { expected: rgb, x, y }, { timeout: 5000 });
    } catch (cause) {
        throw new Error(`Expected screen pixel ${rgb}, got ${await page.evaluate(pixel, { x, y })}. `
            + `${await page.locator('#status').textContent()} ${await page.locator('#error').textContent()}`, { cause });
    }
}

async function checkTouchControls(browser, url, rom) {
    const page = await browser.newPage({ viewport: { width: 320, height: 720 }, isMobile: true, hasTouch: true });
    try {
        await page.goto(url);
        const panel = page.locator('#touch-controls');
        const key = name => panel.locator(`[data-key="${name}"]`);
        await panel.waitFor();
        assert.ok(await key('A').isDisabled());
        assert.equal(await panel.evaluate(panel => getComputedStyle(panel).userSelect), 'none');
        const tapHighlights = await panel.locator('summary, fieldset, button').evaluateAll(elements =>
            elements.map(element => getComputedStyle(element).webkitTapHighlightColor));
        assert.ok(tapHighlights.every(color => color === 'rgba(0, 0, 0, 0)'));
        await openRom(page, 'touch.gb', rom);
        await screenHasPixel(page, [0, 0, 0]);
        assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
        const color = () => key('A').evaluate(button => getComputedStyle(button).backgroundColor);
        await page.locator('#theme').selectOption('dmg');
        const dmgColor = await color();
        await page.locator('#theme').selectOption('cgb-grape');
        assert.notEqual(await color(), dmgColor);

        await panel.locator('summary').tap();
        assert.ok(!(await key('A').isVisible()));
        await panel.locator('summary').tap();
        await key('A').tap();
        await screenHasPixel(page, [255, 255, 255]);

        const cdp = await page.context().newCDPSession(page);
        const scale = () => page.evaluate(() => visualViewport.scale);
        const touch = (type, ...touchPoints) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints });
        const center = async (target, id = 0) => {
            const { x, y, width, height } = await target.boundingBox();
            return { x: Math.round(x + width / 2), y: Math.round(y + height / 2), id };
        };
        const pinch = async target => {
            await target.scrollIntoViewIfNeeded();
            const { x, y } = await center(target);
            const points = distance => [{ x: x - distance, y, id: 1 }, { x: x + distance, y, id: 2 }];
            await touch('touchStart', ...points(20));
            for (const distance of [35, 50, 65]) await touch('touchMove', ...points(distance));
            await touch('touchEnd');
        };
        const lcd = page.locator('#lcd');
        await lcd.scrollIntoViewIfNeeded();
        const { x, y } = await center(lcd);
        for (let i = 0; i < 2; i++) await page.touchscreen.tap(x, y);
        for (let i = 0; i < 2; i++) await key('A').tap();
        await pinch(lcd);
        assert.equal(await scale(), 1);

        await panel.scrollIntoViewIfNeeded();
        const up = await center(key('Up'), 1);
        const left = await center(key('Left'), 1);
        const b = await center(key('B'), 2);
        // A swipe beginning in the shell between buttons belongs to the pad too.
        const pad = panel.locator('fieldset');
        const shell = await pad.boundingBox();
        await pad.evaluate(pad => {
            document.addEventListener('touchstart', event => {
                pad.dataset.touchStartCanceled = String(event.defaultPrevented);
            }, { once: true });
        });
        const gap = { x: Math.round(shell.x + 5), y: Math.round(shell.y + shell.height / 2), id: 1 };
        await touch('touchStart', gap);
        await touch('touchMove', { ...gap, x: gap.x + 50 });
        await touch('touchEnd');
        assert.equal(await pad.getAttribute('data-touch-start-canceled'), 'true');
        const face = name => key(name).evaluate(button =>
            getComputedStyle(button, button.closest('.system-buttons') ? '::before' : null).backgroundColor);
        const resting = await Promise.all(['Up', 'B', 'Start'].map(face));
        await touch('touchStart', up);
        await touch('touchStart', up, b);
        await touch('touchMove', { x: left.x, y: up.y, id: up.id }, b);
        const held = () => panel.locator('[data-held]').evaluateAll(buttons => buttons.map(button => button.dataset.key));
        await page.waitForFunction(() => document.querySelectorAll('#touch-pad [data-held]').length === 3);
        assert.deepEqual(await held(), ['Up', 'Left', 'B']);
        assert.notEqual(await face('Up'), resting[0]);
        assert.notEqual(await face('B'), resting[1]);
        await touch('touchCancel');
        assert.deepEqual(await held(), []);
        assert.equal(await face('Up'), resting[0]);
        assert.equal(await face('B'), resting[1]);

        await touch('touchStart', await center(key('Start'), 1));
        assert.notEqual(await face('Start'), resting[2]);
        await touch('touchCancel');
        assert.equal(await face('Start'), resting[2]);

        await touch('touchStart', up);
        await panel.evaluate(panel => { panel.open = false; });
        await page.waitForFunction(() => !document.querySelector('#touch-pad [data-held]'));
        await touch('touchEnd');

        const playback = page.locator('#playback-speed');
        const speedValue = () => playback.locator('output').textContent();
        assert.equal(await playback.evaluate(group => getComputedStyle(group).userSelect), 'none');
        await playback.locator('#faster').tap();
        assert.equal(await speedValue(), '125%');
        const boost = playback.locator('#boost');
        await boost.scrollIntoViewIfNeeded();
        await touch('touchStart', await center(boost, 1));
        assert.equal(await speedValue(), '300%');
        await touch('touchEnd');
        assert.equal(await speedValue(), '125%');
        await playback.locator('summary').tap();
        const target = playback.locator('#boost-target');
        assert.equal(await target.evaluate(input => getComputedStyle(input).userSelect), 'text');
        await target.tap();
        assert.ok(await target.evaluate(input => input === document.activeElement));

        await pinch(page.locator('h1'));
        await page.waitForFunction(() => visualViewport.scale > 1, null, { timeout: 2000 });
    } finally {
        await page.close();
    }
}

async function checkPlaybackSpeed(page, url, rom) {
    await page.addInitScript(() => {
        const start = AudioBufferSourceNode.prototype.start;
        AudioBufferSourceNode.prototype.start = function (...args) {
            document.documentElement.dataset.audioRate = this.playbackRate.value;
            return start.apply(this, args);
        };
    });
    await page.clock.install();
    await page.goto(url);
    await openRom(page, 'speed.gb', rom);
    await screenHasPixel(page, [0, 0, 0]);
    const speed = () => page.locator('#speed-value').textContent();
    const sound = page.getByRole('button', { name: 'Sound', exact: true });
    assert.equal(await sound.textContent(), 'Sound off');
    assert.equal(await sound.getAttribute('aria-pressed'), 'false');
    const offColor = await sound.evaluate(button => getComputedStyle(button).backgroundColor);
    await sound.click();
    await page.waitForFunction(() => document.getElementById('sound').textContent === 'Sound on');
    assert.equal(await sound.getAttribute('aria-pressed'), 'true');
    assert.notEqual(await sound.evaluate(button => getComputedStyle(button).backgroundColor), offColor);
    await page.keyboard.press('-');
    assert.equal(await speed(), '75%');
    await page.waitForFunction(() => document.documentElement.dataset.audioRate === '0.75');
    await page.keyboard.press('=');
    assert.equal(await speed(), '100%');
    await page.locator('#slower').click();
    assert.equal(await speed(), '75%');
    await page.locator('#faster').click();
    assert.equal(await speed(), '100%');

    await page.locator('#boost').hover();
    await page.mouse.down();
    assert.equal(await speed(), '300%');
    await page.mouse.move(0, 0);
    await page.mouse.up();
    assert.equal(await speed(), '100%');

    await sound.click();
    assert.equal(await sound.textContent(), 'Sound off');
    assert.equal(await sound.getAttribute('aria-pressed'), 'false');
    assert.equal(await sound.evaluate(button => getComputedStyle(button).backgroundColor), offColor);
    await page.clock.pauseAt(new Date(await page.evaluate(() => Date.now() + 1000)));
    await page.evaluate(async () => {
        const { Player } = await import('/emulator.js');
        const advance = Player.prototype.advance;
        window.steps = [];
        Player.prototype.advance = function (ticks) {
            const actual = advance.call(this, ticks);
            window.steps.push(actual);
            return actual;
        };
    });
    async function cyclesPerFrame() {
        await page.evaluate(() => { window.steps.length = 0; });
        await page.clock.runFor(160);
        const steps = await page.evaluate(() => window.steps.slice());
        assert.ok(steps.length >= 8);
        // The first RAF can straddle the clock pause or a playback rebase.
        return steps.slice(1).reduce((a, b) => a + b, 0) / (steps.length - 1);
    }
    const normal = await cyclesPerFrame();
    await page.keyboard.press('-');
    assert.equal(await speed(), '75%');
    const slow = await cyclesPerFrame();
    assert.ok(Math.abs(slow / normal - 0.75) < 0.01, `75% speed: ${slow} ticks vs ${normal} at 100%`);
    const rtcBefore = savedSeconds(await download(page, '#export-sav'));
    await page.locator('#lcd').focus();
    await page.keyboard.down('Space');
    assert.equal(await speed(), '300%');
    const boosted = await cyclesPerFrame();
    assert.ok(Math.abs(boosted / normal - 3) < 0.01, `300% speed: ${boosted} ticks vs ${normal} at 100%`);
    await page.clock.runFor(2000);
    const rtcAfter = savedSeconds(await download(page, '#export-sav'));
    await page.locator('#lcd').focus();
    assert.equal(rtcAfter - rtcBefore, 2);
    await page.keyboard.up('Space');
    assert.equal(await speed(), '75%');

    // A browser stall skips animation frames, but must not skip cartridge time.
    await page.clock.fastForward(3000);
    const rtcAfterStall = savedSeconds(await download(page, '#export-sav'));
    assert.equal(rtcAfterStall - rtcAfter, 3);
    await page.locator('#lcd').focus();

    for (let i = 0; i < 16; i++) await page.keyboard.press('=');
    assert.equal(await speed(), '400%');
    await page.keyboard.down('Space');
    assert.equal(await speed(), '400%');
    await page.keyboard.up('Space');
    for (let i = 0; i < 16; i++) await page.keyboard.press('-');
    assert.equal(await speed(), '25%');
    await page.locator('#normal-speed').evaluate(button => button.click());
    assert.equal(await speed(), '100%');

    for (const [id, value] of [['boost-target', '450'], ['boost-limit', '150']]) {
        await page.locator('#' + id).evaluate((input, value) => {
            input.value = value;
            input.dispatchEvent(new Event('change'));
        }, value);
    }
    await page.keyboard.down('Space');
    assert.equal(await speed(), '450%');
    await page.clock.runFor(200);
    assert.equal(await speed(), '100%');
    await page.keyboard.down('Space');
    assert.equal(await speed(), '100%');
    await page.keyboard.up('Space');
    await page.keyboard.down('Space');
    assert.equal(await speed(), '450%');
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    assert.equal(await speed(), '100%');
    await page.keyboard.up('Space');
}

async function checkSaving(page, url, rom) {
    const errors = [];
    page.on('pageerror', error => errors.push(error));
    await page.clock.install({ time: new Date(time * 1000) });
    await page.goto(url);
    const autosave = page.getByRole('checkbox', { name: 'Auto-save in-game saves' });
    const saveState = page.getByRole('button', { name: 'Save State', exact: true });
    const loadState = page.getByRole('button', { name: 'Load State', exact: true });
    const error = page.locator('#error');
    const key = createHash('sha256').update(rom).digest('hex');
    const storedBatteryByte = key => page.evaluate(async key => {
        const { readBattery } = await import('/saves.js');
        return (await readBattery(key))?.[36];
    }, key);
    const stateStatus = text => page.waitForFunction(text =>
        document.getElementById('state-status').textContent.startsWith(text), text);

    assert.ok(await autosave.isChecked());
    assert.ok(await saveState.isDisabled());
    assert.ok(await loadState.isDisabled());
    // Seed the old database before opening the first game.
    await page.evaluate(() => new Promise((resolve, reject) => {
        const request = indexedDB.open('super-rust-boy', 1);
        request.onupgradeneeded = () => request.result.createObjectStore('battery');
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            const db = request.result;
            const tx = db.transaction('battery', 'readwrite');
            tx.objectStore('battery').put(Uint8Array.of(42), 'migration-test');
            tx.oncomplete = () => { db.close(); resolve(); };
            tx.onabort = () => reject(tx.error);
        };
    }));
    await autosave.uncheck();
    await openRom(page, 'state.gb', rom);
    await screenHasPixel(page, [0, 0, 0]);
    assert.equal(await page.evaluate(async () => {
        const { readBattery } = await import('/saves.js');
        return (await readBattery('migration-test'))[0];
    }), 42);
    await loadState.click();
    await error.waitFor({ state: 'visible' });
    assert.match(await error.textContent(), /No save state/);
    await saveState.click();
    await stateStatus('State saved');

    await page.keyboard.down('z');
    await screenHasPixel(page, [255, 255, 255]);
    await page.keyboard.up('z');
    await page.clock.fastForward(2500);
    assert.equal(await storedBatteryByte(key), undefined);
    await page.getByRole('button', { name: 'Save now' }).click();
    await page.waitForFunction(() => !document.getElementById('save').disabled);
    assert.equal(await storedBatteryByte(key), 0x5a);
    const beforeReload = savedSeconds(await download(page, '#export-sav'));
    assert.ok(beforeReload >= 20, `RTC before reload: ${beforeReload}`);

    await page.reload();
    assert.ok(!(await autosave.isChecked()));
    await openRom(page, 'renamed-state.gb', rom);
    await screenHasPixel(page, [0, 0, 0]);
    const live = await download(page, '#export-sav');
    assert.equal(live[0], 0x5a);
    assert.ok(savedSeconds(live) >= beforeReload - 1, `RTC after reload: ${savedSeconds(live)}, was ${beforeReload}`);
    await loadState.click();
    await stateStatus('State loaded');
    const rewound = await download(page, '#export-sav');
    assert.equal(rewound[0], 0);
    assert.ok(savedSeconds(rewound) < 5);
    await page.clock.fastForward(3000);
    const resumed = savedSeconds(await download(page, '#export-sav'));
    assert.equal(resumed - savedSeconds(rewound), 3);
    assert.equal(await storedBatteryByte(key), 0x5a);

    const model = page.getByLabel('Model', { exact: true });
    await model.selectOption('Mgb');
    await page.waitForFunction(() => document.getElementById('status').textContent.endsWith('Game Boy Pocket'));
    await loadState.click();
    await error.waitFor({ state: 'visible' });
    assert.match(await error.textContent(), /No save state/);
    assert.equal(await storedBatteryByte(key), 0x5a);
    await autosave.check();
    await page.waitForFunction(async key => {
        const { readBattery } = await import('/saves.js');
        return (await readBattery(key))?.[36] === 0;
    }, key);

    // Volatile state can be restored even for a game without battery RAM.
    await model.selectOption('Auto');
    const noBattery = makeRom(false, false);
    await openRom(page, 'no-battery.gb', noBattery);
    await screenHasPixel(page, [0, 0, 0]);
    assert.ok(await page.getByRole('button', { name: 'Save now' }).isDisabled());
    await loadState.click();
    await error.waitFor({ state: 'visible' });
    assert.match(await error.textContent(), /No save state/);
    await saveState.click();
    await stateStatus('State saved');
    await page.keyboard.down('z');
    await screenHasPixel(page, [255, 255, 255]);
    await page.keyboard.up('z');
    await loadState.click();
    await stateStatus('State loaded');
    await screenHasPixel(page, [0, 0, 0]);

    await page.evaluate(async key => {
        const { Model } = await import('/emulator.js');
        const { writeState } = await import('/saves.js');
        await writeState(key, Model.Dmg, Uint8Array.of(1, 2));
    }, createHash('sha256').update(noBattery).digest('hex'));
    await page.keyboard.down('z');
    await screenHasPixel(page, [255, 255, 255]);
    await page.keyboard.up('z');
    await loadState.click();
    await error.waitFor({ state: 'visible' });
    assert.match(await error.textContent(), /save state is corrupt or invalid/);
    await screenHasPixel(page, [255, 255, 255]);
    assert.deepEqual(errors, []);
}

test('browser player renders, saves, and supports playback, touch, and Game Boy Camera input', { timeout: 45_000 }, async () => {
    const server = createServer(async (request, response) => {
        const path = request.url === '/' ? '/index.html' : request.url;
        const type = mime.get(path.split('.').at(-1));
        if (!type || !/^\/(?:fonts\/)?[\w.-]+$/.test(path)) return response.writeHead(404).end();
        try {
            const data = await readFile(join(site, path));
            response.writeHead(200, { 'Content-Type': type }).end(data);
        } catch {
            response.writeHead(404).end();
        }
    });
    await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve));
    try {
        const browser = await chromium.launch();
        try {
            const url = `http://127.0.0.1:${server.address().port}`;
            const page = await browser.newPage();
            const errors = [];
            page.on('pageerror', error => errors.push(error));
            await page.addInitScript(() => {
                const start = AudioBufferSourceNode.prototype.start;
                AudioBufferSourceNode.prototype.start = function (...args) {
                    if (this.buffer.getChannelData(0).some(sample => Math.abs(sample) > 0.001)) {
                        document.documentElement.dataset.heardTone = 'yes';
                    }
                    return start.apply(this, args);
                };
            });
            await page.clock.setFixedTime(new Date(time * 1000));
            await page.goto(url);
            assert.ok(!(await page.locator('#touch-controls').isVisible()));
            assert.ok(await page.getByText(/Your ROM will stay in this browser\./).isVisible());
            await page.evaluate(() => document.fonts.ready);
            const lcd = await page.locator('#lcd').boundingBox();
            const legend = await page.locator('#bindings').boundingBox();
            const open = await page.locator('#open').boundingBox();
            const resetButton = page.getByRole('button', { name: 'Reset', exact: true });
            const reset = await resetButton.boundingBox();
            const sound = await page.locator('#sound').boundingBox();
            assert.ok(legend.y >= lcd.y + lcd.height);
            assert.ok(open.y >= legend.y + legend.height && reset.y === open.y && sound.y === open.y);
            assert.equal(open.x, legend.x);
            assert.ok(open.x < reset.x && reset.x < sound.x);
            assert.ok(await resetButton.isDisabled());
            for (const button of ['#open', '#sound']) {
                assert.ok((await page.locator(button).boundingBox()).y >= lcd.y + lcd.height);
            }
            assert.ok(await page.getByRole('region', { name: 'Saves', exact: true }).isVisible());
            const faces = await page.evaluate(async () => {
                await document.fonts.ready;
                return Array.from(document.fonts, ({ family, status, weight }) => [family, status, weight]);
            });
            assert.deepEqual(faces, [
                ['Pixelify Sans', 'loaded', '600'],
                ['IBM Plex Mono', 'loaded', '400'],
                ['IBM Plex Mono', 'loaded', '600'],
            ]);
            assert.match(await page.locator('header p').last().evaluate(p => getComputedStyle(p).fontFamily), /^Verdana/);
            assert.match(await page.locator('#open').evaluate(button => getComputedStyle(button).fontFamily), /^Tahoma/);
            assert.equal(await page.locator('meta[name="darkreader-lock"]').count(), 1);
            const theme = page.getByLabel('Theme', { exact: true });
            const themeColors = new Set();
            for (const value of await theme.locator('option').evaluateAll(options => options.map(option => option.value))) {
                await theme.selectOption(value);
                const chrome = await page.evaluate(() => {
                    const style = getComputedStyle(document.documentElement);
                    return { scheme: style.colorScheme, background: style.backgroundColor };
                });
                assert.equal(chrome.scheme, 'dark');
                themeColors.add(chrome.background);
            }
            assert.equal(themeColors.size, 6);
            await theme.selectOption('cgb-grape');
            const rom = makeRom();
            await openRom(page, 'original.gb', rom);
            await screenHasPixel(page, [0, 0, 0]);
            await theme.selectOption('mgl');
            await screenHasPixel(page, [0, 0, 0]);
            assert.match(await page.locator('#status').textContent(), /Game Boy \(DMG\)$/);
            assert.match(await page.locator('#status').textContent(), /Game Boy \(DMG\)$/);
            const filter = page.getByLabel('Display filter');
            for (const [value, rgb] of [['dmg', [24, 43, 25]], ['mgb', [30, 36, 35]], ['mgl', [12, 48, 58]]]) {
                await filter.selectOption(value);
                await screenHasPixel(page, rgb);
            }
            await filter.selectOption('lcd-grid');
            await screenHasPixel(page, [0, 0, 0]);
            const grid = page.locator('#lcd-grid');
            assert.ok(await grid.isVisible());
            assert.match(await grid.evaluate(grid => getComputedStyle(grid).backgroundImage), /repeating-linear-gradient/);
            const viewport = page.viewportSize();
            await page.setViewportSize({ width: 320, height: 720 });
            assert.ok(!(await grid.isVisible()));
            assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
            await page.setViewportSize(viewport);
            await filter.selectOption('smooth');
            assert.equal(await page.locator('#lcd').evaluate(lcd => getComputedStyle(lcd).imageRendering), 'auto');
            await filter.selectOption('none');
            assert.equal(await page.locator('#lcd').evaluate(lcd => getComputedStyle(lcd).imageRendering), 'pixelated');
            await page.locator('#sound').click();
            await page.waitForFunction(() => document.documentElement.dataset.heardTone === 'yes');
            await page.keyboard.down('z');
            await screenHasPixel(page, [255, 255, 255]);
            const key = createHash('sha256').update(rom).digest('hex');
            await page.waitForFunction(async key => {
                const { readBattery } = await import('/saves.js');
                // Native save magic + cartridge header, then byte zero of RAM.
                return (await readBattery(key))?.[8 + (0x150 - 0x134)] === 0x5a;
            }, key, { timeout: 8000 });
            await page.keyboard.up('z');
            await resetButton.click();
            await screenHasPixel(page, [0, 0, 0]);
            assert.equal(await page.locator('#game-name').textContent(), 'original.gb');
            assert.match(await page.locator('#status').textContent(), /Game Boy \(DMG\)$/);
            assert.equal(await page.locator('#sound').getAttribute('aria-pressed'), 'true');
            const original = await download(page, '#export-sav');
            assert.equal(original[0], 0x5a);
            assert.equal(savedSeconds(original), 20);
            await page.locator('#save').click();
            await page.waitForFunction(() => !document.getElementById('save').disabled);

            await page.goto('about:blank');
            await page.clock.setFixedTime(new Date((time + 7) * 1000));
            await page.goto(url);
            assert.ok(await resetButton.isDisabled());
            await openRom(page, 'renamed.gb', rom);
            assert.equal(await theme.inputValue(), 'mgl');
            assert.equal(await page.locator('#save-status').textContent(), 'Save restored.');
            await screenHasPixel(page, [0, 0, 0]);
            await page.locator('#lcd').focus();
            await page.keyboard.down('x');
            await screenHasPixel(page, [255, 255, 255]);
            await page.keyboard.up('x');
            const restored = await download(page, '#export-sav');
            assert.equal(restored[0], 0x5a);
            assert.equal(restored[1], 27); // the ROM read the clock through the MBC3 latch
            assert.equal(savedSeconds(restored), 27);
            const native = await download(page, '#export-native');

            const imported = Buffer.from(restored);
            imported[0] = 0x75;
            await page.locator('#save-file').setInputFiles(file('desktop.sav', imported));
            await page.waitForFunction(() => document.getElementById('save-status').textContent.startsWith('Save imported and stored'));
            const fromDesktop = await download(page, '#export-sav');
            assert.equal(fromDesktop[0], 0x75);
            assert.equal(savedSeconds(fromDesktop), 27);
            const raw = Buffer.from(fromDesktop.subarray(0, 8192));
            raw[0] = 0x76;
            await page.locator('#save-file').setInputFiles(file('ram-only.sav', raw));
            await page.waitForFunction(() => !document.getElementById('import').disabled);
            const fromRawRam = await download(page, '#export-sav');
            assert.equal(fromRawRam[0], 0x76);
            assert.ok(savedSeconds(fromRawRam) >= 27);
            await page.locator('#save-file').setInputFiles(file('bad.sav', Buffer.from([1, 2])));
            await page.locator('#error').waitFor({ state: 'visible' });
            assert.equal((await download(page, '#export-sav'))[0], 0x76);
            await page.locator('#save-file').setInputFiles(file('backup.srb-save', native));
            await page.waitForFunction(() => document.getElementById('save-status').textContent.startsWith('Save imported and stored'));
            assert.equal((await download(page, '#export-sav'))[0], 0x5a);

            const model = page.getByLabel('Model', { exact: true });
            await model.selectOption('Mgb');
            await page.waitForFunction(() => document.getElementById('status').textContent.endsWith('Game Boy Pocket'));
            const switched = await download(page, '#export-sav');
            assert.equal(switched[0], 0x5a);
            assert.ok(savedSeconds(switched) >= 27);
            await model.selectOption('Sgb2');
            await page.waitForFunction(() => document.getElementById('status').textContent.endsWith('Super Game Boy 2'));
            assert.equal(await page.locator('#lcd').getAttribute('width'), '256');
            assert.equal(await page.locator('#lcd').getAttribute('height'), '224');
            await screenHasPixel(page, [0, 0, 0], 48, 40);
            await filter.selectOption('mgl');
            await screenHasPixel(page, [0, 0, 0], 48, 40);
            assert.ok(!(await grid.isVisible()));
            await filter.selectOption('none');
            await model.selectOption('Auto');
            await page.waitForFunction(() => document.getElementById('status').textContent.endsWith('Game Boy (DMG)'));
            assert.equal(await page.locator('#lcd').getAttribute('width'), '160');

            // Drop a CGB-only image with the old name and a .gb suffix.
            await page.evaluate(bytes => {
                const dataTransfer = new DataTransfer();
                dataTransfer.items.add(new File([new Uint8Array(bytes)], 'renamed.gb'));
                window.dispatchEvent(new DragEvent('drop', { dataTransfer, cancelable: true }));
            }, [...makeRom(true)]);
            await screenHasPixel(page, [255, 0, 0]);
            assert.equal((await download(page, '#export-sav'))[0], 0);
            await filter.selectOption('cgb');
            await screenHasPixel(page, [197, 31, 23]);
            await model.selectOption('Dmg');
            await page.locator('#error').waitFor({ state: 'visible' });
            assert.match(await page.locator('#error').textContent(), /CGB-only cartridge/);
            assert.equal(await model.inputValue(), 'Auto');
            await screenHasPixel(page, [197, 31, 23]);

            // A held Right+B at reset selects CGB's inverted palette for a DMG cart.
            const paletteRom = makeRom(false, false);
            const lcdOn = Buffer.from([0x3e, 0x91, 0xe0, 0x40]);
            // Stop after drawing the tile so the ROM does not react to the held B.
            paletteRom.set([0x18, 0xfe], paletteRom.indexOf(lcdOn, 0x150) + lcdOn.length);
            await filter.selectOption('none');
            await openRom(page, 'palette.gb', paletteRom);
            await model.selectOption('Cgb');
            await page.waitForFunction(() => document.getElementById('status').textContent.endsWith('Game Boy Color (CGB)'));
            await screenHasPixel(page, [0, 0, 0]);
            await page.keyboard.down('ArrowRight');
            await page.keyboard.down('x');
            await resetButton.click();
            await screenHasPixel(page, [255, 255, 255]);
            await page.keyboard.up('x');
            await page.keyboard.up('ArrowRight');
            await resetButton.click();
            await screenHasPixel(page, [0, 0, 0]);

            const storedAfterConflict = await page.evaluate(async () => {
                const { readBattery, writeBattery } = await import('/saves.js');
                const stale = await readBattery('conflict-test');
                await writeBattery('conflict-test', stale, Uint8Array.of(1));
                try {
                    await writeBattery('conflict-test', stale, Uint8Array.of(2));
                    throw new Error('Expected stale save to fail');
                } catch (cause) {
                    if (!cause.message.includes('Another tab changed this save')) throw cause;
                }
                return (await readBattery('conflict-test'))[0];
            });
            assert.equal(storedAfterConflict, 1);
            assert.deepEqual(errors, []);
            await checkPlaybackSpeed(await browser.newPage(), url, rom);
            await checkSaving(await browser.newPage(), url, rom);
            await checkTouchControls(browser, url, rom);
            await checkWebcam(await browser.newPage(), url, rom);
        } finally {
            await browser.close();
        }
    } finally {
        server.close();
    }
});
