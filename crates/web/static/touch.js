// SPDX-License-Identifier: Unlicense

const coarsePointer = '(pointer: coarse)';

export class TouchControls {
    #pointers = new Map();
    #taps = new Set();
    #held = new Set();

    constructor(panel, setButton) {
        this.pad = panel.querySelector('fieldset');
        this.buttons = new Map(Array.from(this.pad.querySelectorAll('button'), button => [button.dataset.key, button]));
        this.dpad = this.pad.querySelector('.d-pad');
        this.setButton = setButton;
        const media = matchMedia(coarsePointer);

        // iOS can start native text interaction even with user-select off.
        // Cancel it on the playing surface, leaving the summary and page scroll alone.
        this.pad.addEventListener('touchstart', event => {
            if (panel.open && !this.pad.disabled) event.preventDefault();
        }, { passive: false });

        this.pad.addEventListener('pointerdown', event => {
            if (this.pad.disabled || !panel.open || event.button !== 0) return;
            const dpad = this.dpad.contains(event.target);
            const key = event.target.closest('button')?.dataset.key;
            if (!dpad && !key) return;
            event.preventDefault();
            this.pad.setPointerCapture(event.pointerId);
            this.#press(event.pointerId, dpad ? this.#directions(event) : [key], dpad);
        });
        this.pad.addEventListener('pointermove', event => {
            if (this.#pointers.get(event.pointerId)?.dpad) {
                this.#press(event.pointerId, this.#directions(event), true);
            }
        });
        for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
            this.pad.addEventListener(type, event => {
                const pointer = this.#pointers.get(event.pointerId);
                if (!pointer) return;
                this.#pointers.delete(event.pointerId);
                if (type !== 'pointerup') {
                    for (const key of pointer.keys) this.#taps.delete(key);
                }
                this.#sync();
            });
        }
        this.pad.addEventListener('click', event => {
            // Native keyboard and assistive activation is a tap, not a pointer hold.
            const key = event.target.closest('button')?.dataset.key;
            if (event.detail === 0 && key && !this.pad.disabled && panel.open) {
                this.#taps.add(key);
                this.#sync();
            }
        });
        this.pad.addEventListener('contextmenu', event => event.preventDefault());
        panel.addEventListener('toggle', () => {
            if (!panel.open) this.release();
        });
        media.addEventListener('change', () => {
            if (!media.matches) this.release();
        });
    }

    set enabled(enabled) {
        this.pad.disabled = !enabled;
        if (!enabled) this.release();
    }

    #directions(event) {
        const { left, top, width, height } = this.dpad.getBoundingClientRect();
        const x = (event.clientX - left) / width;
        const y = (event.clientY - top) / height;
        if (x < 0 || x >= 1 || y < 0 || y >= 1) return [];
        const keys = [];
        if (x < 1 / 3) keys.push('Left');
        if (x >= 2 / 3) keys.push('Right');
        if (y < 1 / 3) keys.push('Up');
        if (y >= 2 / 3) keys.push('Down');
        return keys;
    }

    #press(id, keys, dpad) {
        const previous = this.#pointers.get(id)?.keys ?? [];
        for (const key of keys) {
            if (!previous.includes(key)) this.#taps.add(key);
        }
        this.#pointers.set(id, { keys, dpad });
        this.#sync();
    }

    #sync() {
        const next = new Set(this.#taps);
        for (const { keys } of this.#pointers.values()) {
            for (const key of keys) next.add(key);
        }
        for (const [key, button] of this.buttons) {
            const pressed = next.has(key);
            if (pressed !== this.#held.has(key)) {
                button.toggleAttribute('data-held', pressed);
                this.setButton(key, pressed);
            }
        }
        this.#held = next;
    }

    afterAdvance() {
        // Even a tap between animation frames must reach emulated joypad polling.
        if (!this.#taps.size) return;
        this.#taps.clear();
        this.#sync();
    }

    release() {
        const ids = [...this.#pointers.keys()];
        this.#pointers.clear();
        this.#taps.clear();
        this.#sync();
        for (const id of ids) {
            if (this.pad.hasPointerCapture(id)) this.pad.releasePointerCapture(id);
        }
    }
}
