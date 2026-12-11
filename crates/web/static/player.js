// SPDX-License-Identifier: Unlicense

import init, { audio_sample_rate, Key, Model, Rom } from './emulator.js';
import { AudioOutput } from './audio.js';
import { Webcam } from './camera.js';
import { Display } from './display.js';
import { readBattery, readState, sameBytes, writeBattery, writeState } from './saves.js';
import { SpeedControls } from './speed.js';
import { TouchControls } from './touch.js';

const element = id => document.getElementById(id);
const lcd = element('lcd');
const display = new Display(lcd);
const status = element('status');
const error = element('error');
const saveStatus = element('save-status');
const openButton = element('open');
const resetButton = element('reset');
const soundButton = element('sound');
const modelSelect = element('model');
const filterSelect = element('filter');
const saveButton = element('save');
const autosaveToggle = element('autosave');
const autosaveStatus = element('autosave-status');
const saveStateButton = element('save-state');
const loadStateButton = element('load-state');
const stateStatus = element('state-status');
const importButton = element('import');
const exportNative = element('export-native');
const exportSav = element('export-sav');
const romFile = element('rom-file');
const saveFile = element('save-file');
const audio = new AudioOutput();
const webcam = new Webcam(element('camera-controls'), element('webcam'), element('webcam-status'));
const keys = new Map([
    ['ArrowRight', Key.Right], ['ArrowLeft', Key.Left], ['ArrowUp', Key.Up], ['ArrowDown', Key.Down],
    ['KeyZ', Key.A], ['KeyX', Key.B], ['ShiftRight', Key.Select], ['Enter', Key.Start],
]);
const held = new Set();
const touchHeld = new Set();
const unixSeconds = () => BigInt(Math.max(0, Math.floor(Date.now() / 1000)));
const message = cause => cause?.message ?? String(cause);
let session;
let ready = false;
let busy = false;
let sound = false;
let audioPending = false;
let sampleRate;
let modelSelection = modelSelect.value;
let lastFrame;
let tickBudget = 0;
const speed = new SpeedControls(resetClock);
const touch = new TouchControls(element('touch-controls'), (name, pressed) => {
    const key = Key[name];
    if (pressed) touchHeld.add(key);
    else touchHeld.delete(key);
    if (!held.has(key)) session.player.set_button(key, pressed);
});

function showError(cause) {
    error.textContent = message(cause);
    error.hidden = false;
}

function updateControls() {
    openButton.disabled = !ready || busy;
    resetButton.disabled = !session || busy;
    soundButton.disabled = !session || busy || audioPending;
    modelSelect.disabled = filterSelect.disabled = !ready || busy;
    if (!busy) modelSelect.value = modelSelection;
    const playing = Boolean(session && !busy && !session.faulted);
    webcam.update(session?.player.has_camera() ?? false, playing);
    speed.enabled = playing;
    touch.enabled = playing;
    saveButton.disabled = !session?.storage || busy;
    saveStateButton.disabled = !session || busy || session.faulted;
    loadStateButton.disabled = !session || busy;
    importButton.disabled = !session?.battery || busy;
    exportNative.disabled = !session?.battery || busy;
    exportSav.disabled = !session || busy || !session.player.supports_sav();
}

function releaseKeys() {
    touch.release();
    if (session) {
        for (const key of held) session.player.set_button(key, false);
    }
    held.clear();
}

function resetPresentation() {
    releaseKeys();
    speed.cancel();
    resetClock();
}

function resetClock() {
    // Do not apply the new rate to time or audio queued at the old rate.
    audio.stop();
    lastFrame = undefined;
    tickBudget = 0;
}

function syncRtc(game) {
    const now = performance.now();
    game.player.advance_rtc(now - game.rtcAt);
    game.rtcAt = now;
}

function snapshot(game) {
    syncRtc(game);
    return game.player.battery_save(unixSeconds());
}

function persist(game, bytes) {
    // A previous failure is already visible in the save status. Let the next
    // caller try again, while keeping the writes serialized.
    const task = game.pending?.then(write, write) ?? write();
    game.pending = task;
    return task.finally(() => {
        if (game.pending === task) game.pending = undefined;
    });

    async function write() {
        try {
            bytes ??= snapshot(game);
            if (!sameBytes(game.saved, bytes)) {
                await writeBattery(game.key, game.saved, bytes);
                game.saved = bytes;
            }
            saveStatus.textContent = 'Save stored in this browser.';
        } catch (cause) {
            saveStatus.textContent = 'Save not written. ' + message(cause);
            throw cause;
        }
    }
}

function autosave() {
    if (autosaveToggle.checked && session?.storage && !busy && !session.pending) {
        // persist reports the failure in the save status without interrupting play.
        void persist(session).catch(() => {});
    }
}

async function transition(action, preserveKeys = false) {
    if (!ready || busy) return;
    busy = true;
    error.hidden = true;
    if (!preserveKeys) releaseKeys();
    speed.cancel();
    resetClock();
    updateControls();
    try {
        await action();
    } catch (cause) {
        showError(cause);
    } finally {
        busy = false;
        updateControls();
        if (session) lcd.focus();
    }
}

function install(game, details) {
    webcam.stop();
    session?.player.free();
    session = game;
    game.player.set_audio(sound);
    display.reset(game.player, filterSelect.value);
    element('game-name').textContent = game.name;
    const modelName = Array.from(modelSelect.options).find(option => Model[option.value] === game.model).text;
    status.textContent = `Playing ${game.name} · ${modelName}`;
    saveStatus.textContent = details;
    stateStatus.textContent = 'One save state per ROM and hardware model.';
}

async function readFile(file, maxMiB) {
    if (file.size > maxMiB * 1024 * 1024) throw new Error(`File exceeds ${maxMiB} MiB.`);
    return new Uint8Array(await file.arrayBuffer());
}

function openRom(file) {
    return transition(async () => {
        const bytes = await readFile(file, 64);
        let rom = new Rom(bytes);
        try {
            if (session?.storage && autosaveToggle.checked) await persist(session);
            const key = rom.fingerprint();
            const autoModel = rom.auto_model();
            const model = Model[modelSelection] ?? autoModel;
            const battery = rom.has_battery();
            let storage = battery;
            let saved;
            let details = 'This cartridge has no persistent save storage.';
            if (battery) {
                try {
                    saved = await readBattery(key);
                    details = saved ? 'Save restored.' : 'No browser save yet.';
                } catch (cause) {
                    storage = false;
                    details = 'Browser storage unavailable. Export your save before closing. ' + message(cause);
                }
                if (saved !== undefined) {
                    // Do not replace unreadable saves with a fresh game.
                    if (!(saved instanceof Uint8Array)) throw new Error('Invalid browser save data.');
                    rom.load_battery(saved, unixSeconds());
                }
            }
            const prepared = rom;
            rom = undefined; // boot consumes the parsed ROM, including on error.
            const player = prepared.boot(model);
            install({ player, key, battery, storage, saved, bytes, name: file.name, autoModel, model, rtcAt: performance.now() }, details);
        } finally {
            rom?.free();
        }
    });
}

function selectModel(selection) {
    const game = session;
    const model = Model[selection] ?? game?.autoModel;
    if (!game || model === game.model) {
        modelSelection = selection;
        return;
    }
    return transition(async () => {
        await restartGame(game, model);
        modelSelection = selection;
    });
}

async function restartGame(game, model) {
    let rom = new Rom(game.bytes);
    let replacement;
    try {
        syncRtc(game);
        const now = unixSeconds();
        const saved = game.player.battery_save(now);
        if (saved) rom.load_battery(saved, now);
        const prepared = rom;
        rom = undefined;
        replacement = prepared.boot(model);
        const rtcAt = performance.now();
        // Keep the current game if booting the replacement or writing its save fails.
        if (game.storage && autosaveToggle.checked) await persist(game, saved);
        for (const key of held) replacement.set_button(key, true);
        install({ ...game, player: replacement, model, rtcAt, faulted: false }, saveStatus.textContent);
        replacement = undefined;
    } finally {
        rom?.free();
        replacement?.free();
    }
}

function importSave(file) {
    return transition(async () => {
        const game = session;
        if (!game?.battery) return;
        const bytes = await readFile(file, 4);
        const name = file.name.toLowerCase();
        let rom = new Rom(game.bytes);
        let replacement;
        try {
            const now = unixSeconds();
            if (name.endsWith('.srb-save')) {
                rom.load_battery(bytes, now);
            } else if (name.endsWith('.sav')) {
                // Raw .sav RAM does not contain a clock. Keep the current RTC.
                rom.load_battery(snapshot(game), now);
                rom.import_sav(bytes, now);
            } else {
                throw new Error('Choose a .sav or .srb-save file.');
            }
            const prepared = rom;
            rom = undefined;
            replacement = prepared.boot(game.model);
            const rtcAt = performance.now();
            if (game.storage) await persist(game, replacement.battery_save(now));
            install({ ...game, player: replacement, rtcAt, faulted: false }, game.storage
                ? 'Save imported and stored. Game restarted.'
                : 'Save imported for this session. Browser storage is unavailable.');
            replacement = undefined;
        } finally {
            rom?.free();
            replacement?.free();
        }
    });
}

function downloadSave(native) {
    try {
        syncRtc(session);
        const now = unixSeconds();
        const bytes = native ? session.player.battery_save(now) : session.player.export_sav(now);
        const url = URL.createObjectURL(new Blob([bytes], { type: 'application/octet-stream' }));
        const link = document.createElement('a');
        link.href = url;
        link.download = session.name.replace(/\.[^.]+$/, '') + (native ? '.srb-save' : '.sav');
        link.click();
        // Give the browser time to hand the URL off to its download manager.
        setTimeout(() => URL.revokeObjectURL(url), 30_000);
    } catch (cause) {
        showError(cause);
    }
}

function saveState() {
    return transition(async () => {
        const game = session;
        syncRtc(game);
        await writeState(game.key, game.model, game.player.save_state());
        stateStatus.textContent = 'State saved in this browser.';
    });
}

function loadState() {
    return transition(async () => {
        const game = session;
        const bytes = await readState(game.key, game.model);
        if (bytes === undefined) throw new Error('No save state for this ROM and hardware model.');
        if (!(bytes instanceof Uint8Array)) throw new Error('Invalid browser save state data.');
        game.player.load_state(bytes);
        // Keep the sensor image from the state, but never restore a live stream.
        webcam.stop(false);
        // Resume the restored RTC from now, not from when the state was saved.
        game.rtcAt = performance.now();
        if (game.faulted) status.textContent = 'Emulation resumed from save state.';
        game.faulted = false;
        game.player.set_audio(sound);
        display.reset(game.player, filterSelect.value);
        stateStatus.textContent = 'State loaded.';
    });
}

function animate(now) {
    requestAnimationFrame(animate);
    if (!session || busy || session.faulted || document.hidden) return;
    speed.expire();
    // Bound CPU catch-up after a stalled frame. The RTC uses full host elapsed time.
    const elapsed = lastFrame === undefined ? 0 : now - lastFrame;
    lastFrame = now;
    try {
        webcam.sample();
        syncRtc(session);
        const gameMs = Math.min(Math.min(elapsed, 50) * speed.ratio, 150);
        tickBudget += gameMs * session.player.half_dots_per_second() / 1000;
        if (tickBudget < 1) return;
        tickBudget -= session.player.advance(Math.floor(tickBudget));
        touch.afterAdvance();
        display.draw(session.player);
        if (sound) audio.push(session.player.audio(), sampleRate, speed.ratio);
    } catch (cause) {
        webcam.stop();
        session.faulted = true;
        resetPresentation();
        updateControls();
        status.textContent = 'Emulation stopped. You can reset, export the save, or open another ROM.';
        showError(cause);
    }
}

openButton.onclick = () => romFile.click();
element('webcam').onclick = () => {
    if (!session || busy || session.faulted) return;
    webcam.toggle(session.player);
    lcd.focus();
};
resetButton.onclick = () => void transition(() => restartGame(session, session.model), true);
modelSelect.onchange = () => void selectModel(modelSelect.value);
filterSelect.onchange = () => display.setFilter(session?.player, filterSelect.value);
importButton.onclick = () => saveFile.click();
romFile.onchange = () => {
    const file = romFile.files[0];
    romFile.value = '';
    if (file) void openRom(file);
};
saveFile.onchange = () => {
    const file = saveFile.files[0];
    saveFile.value = '';
    if (file) void importSave(file);
};
saveButton.onclick = () => void transition(() => persist(session));
saveStateButton.onclick = () => void saveState();
loadStateButton.onclick = () => void loadState();
exportNative.onclick = () => downloadSave(true);
exportSav.onclick = () => downloadSave(false);
soundButton.onclick = async () => {
    audioPending = true;
    error.hidden = true;
    updateControls();
    try {
        if (sound) audio.stop();
        else await audio.enable();
        sound = !sound;
        session.player.set_audio(sound);
        soundButton.textContent = sound ? 'Sound on' : 'Sound off';
        soundButton.setAttribute('aria-pressed', sound);
        if (!busy) lcd.focus();
    } catch (cause) {
        showError(cause);
    } finally {
        audioPending = false;
        updateControls();
    }
};

window.addEventListener('dragover', event => {
    if (event.dataTransfer.types.includes('Files')) event.preventDefault();
});
window.addEventListener('drop', event => {
    if (!event.dataTransfer.types.includes('Files')) return;
    event.preventDefault();
    if (event.dataTransfer.files[0]) void openRom(event.dataTransfer.files[0]);
});
window.addEventListener('keydown', event => {
    if (!session || busy || session.faulted || event.ctrlKey || event.altKey || event.metaKey) return;
    if (event.target.closest?.('#touch-controls') && event.code === 'Space') return;
    if (speed.keyDown(event)) {
        event.preventDefault();
        return;
    }
    const key = keys.get(event.code);
    if (key === undefined || event.target.closest?.('button, input, select, a, summary')) return;
    event.preventDefault();
    held.add(key);
    if (!touchHeld.has(key)) session.player.set_button(key, true);
});
window.addEventListener('keyup', event => {
    speed.keyUp(event);
    const key = keys.get(event.code);
    if (held.delete(key) && !touchHeld.has(key)) session.player.set_button(key, false);
});
window.addEventListener('blur', () => {
    releaseKeys();
    speed.cancel();
});
document.addEventListener('visibilitychange', () => {
    resetPresentation();
    if (document.hidden) autosave();
});
window.addEventListener('pagehide', () => {
    webcam.stop();
    autosave();
});

const autosavePreference = 'super-rust-boy.autosave';
try {
    autosaveToggle.checked = localStorage.getItem(autosavePreference) !== 'off';
} catch {
    // Use the default if the browser does not expose preferences.
}
autosaveToggle.onchange = () => {
    try {
        localStorage.setItem(autosavePreference, autosaveToggle.checked ? 'on' : 'off');
        autosaveStatus.hidden = true;
    } catch (cause) {
        autosaveStatus.textContent = 'This browser could not remember the auto-save setting. ' + message(cause);
        autosaveStatus.hidden = false;
    }
    autosave();
};

try {
    await init();
    sampleRate = audio_sample_rate();
    ready = true;
    status.textContent = 'Ready. Open a .gb, .gbc, or .gbx ROM.';
    updateControls();
    requestAnimationFrame(animate);
    setInterval(autosave, 2000);
} catch (cause) {
    status.textContent = 'Could not start the emulator.';
    showError(cause);
}
