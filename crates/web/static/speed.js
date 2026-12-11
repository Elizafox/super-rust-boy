// SPDX-License-Identifier: Unlicense

// Match the desktop speed controls without changing the cartridge clock.
const NORMAL = 100;
const BASE_STEP = 25;
const MIN_BASE = 25;
const MAX_BASE = 400;

export class SpeedControls {
    #base = NORMAL;
    #effective = NORMAL;
    #target = 300;
    #limit = 0;
    #hold;
    #controls = document.getElementById('playback-speed');
    #output = document.getElementById('speed-value');
    #boost = document.getElementById('boost');
    #changed;

    constructor(changed) {
        this.#changed = changed;
        document.getElementById('slower').onclick = () => this.#step(-BASE_STEP);
        document.getElementById('faster').onclick = () => this.#step(BASE_STEP);
        document.getElementById('normal-speed').onclick = () => {
            this.#base = NORMAL;
            this.#apply();
        };
        const target = document.getElementById('boost-target');
        target.onchange = () => {
            if (target.validity.valid) this.#target = target.valueAsNumber;
            target.value = this.#target;
            this.#apply();
        };
        const limit = document.getElementById('boost-limit');
        limit.onchange = () => {
            if (limit.validity.valid) this.#limit = limit.valueAsNumber;
            limit.value = this.#limit;
            this.expire();
        };
        // Boost uses pointer events, so it can cancel Safari's native hold gesture
        // without interfering with the other speed buttons' native clicks.
        this.#boost.addEventListener('touchstart', event => event.preventDefault(), { passive: false });
        this.#boost.onpointerdown = event => {
            if (event.button !== 0 || !this.#press(event.pointerId)) return;
            event.preventDefault();
            this.#boost.setPointerCapture(event.pointerId);
        };
        this.#boost.onpointerup = this.#boost.onpointercancel = this.#boost.onlostpointercapture = event => {
            if (this.#hold?.source === event.pointerId) this.cancel();
        };
    }

    set enabled(enabled) {
        this.#controls.disabled = !enabled;
        if (!enabled) this.cancel();
    }

    get ratio() {
        return this.#effective / NORMAL;
    }

    keyDown(event) {
        if (this.#controls.disabled) return false;
        const interactive = event.target.closest?.('button, input, select, a, summary');
        const boost = event.code === 'Space' || (event.code === 'Enter' && interactive === this.#boost);
        if (interactive && (!boost || interactive !== this.#boost)) return false;
        if (boost) {
            if (!event.repeat) this.#press(event.code);
        } else if (event.code === 'Minus' || event.code === 'NumpadSubtract') {
            if (!event.repeat) this.#step(-BASE_STEP);
        } else if (event.code === 'Equal' || event.code === 'NumpadAdd') {
            if (!event.repeat) this.#step(BASE_STEP);
        } else {
            return false;
        }
        return true;
    }

    keyUp(event) {
        if (this.#hold?.source !== event.code) return;
        this.cancel();
        event.preventDefault();
    }

    expire() {
        if (this.#hold && this.#limit > 0 && performance.now() - this.#hold.started >= this.#limit) this.cancel();
    }

    cancel() {
        if (!this.#hold) return;
        this.#hold = undefined;
        this.#boost.setAttribute('aria-pressed', false);
        this.#apply();
    }

    #press(source) {
        if (this.#controls.disabled || this.#hold) return false;
        this.#hold = { source, started: performance.now() };
        this.#boost.setAttribute('aria-pressed', true);
        this.#apply();
        return true;
    }

    #step(delta) {
        this.#base = Math.max(MIN_BASE, Math.min(MAX_BASE, this.#base + delta));
        this.#apply();
    }

    #apply() {
        const speed = this.#hold ? Math.max(this.#base, this.#target) : this.#base;
        if (speed === this.#effective) return;
        this.#effective = speed;
        this.#output.value = `${speed}%`;
        this.#changed();
    }
}
