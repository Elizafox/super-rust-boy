// SPDX-License-Identifier: Unlicense

import { grid_ink } from './emulator.js';

export class Display {
    #canvas;
    #context;
    #screen = document.getElementById('screen');
    #grid = document.getElementById('lcd-grid');

    constructor(canvas) {
        this.#canvas = canvas;
        this.#context = canvas.getContext('2d');
    }

    reset(player, filter) {
        const canvas = this.#canvas;
        canvas.width = player.frame_width();
        canvas.height = player.frame_height();
        this.#grid.style.setProperty('--lcd-columns', canvas.width);
        this.#grid.style.setProperty('--lcd-rows', canvas.height);
        this.#screen.classList.toggle('tv', player.tv());
        this.setFilter(player, filter);
    }

    setFilter(player, filter) {
        player?.set_filter(filter);
        const ink = grid_ink(filter, !player?.tv());
        this.#grid.hidden = !ink;
        if (ink) this.#grid.style.setProperty('--grid-ink', `rgba(${ink[0]}, ${ink[1]}, ${ink[2]}, ${ink[3] / 255})`);
        this.#canvas.classList.toggle('smooth', filter === 'smooth');
        if (player) this.draw(player);
    }

    draw(player) {
        const frame = player.frame();
        if (frame) {
            const rgba = new Uint8ClampedArray(frame.buffer, frame.byteOffset, frame.length);
            this.#context.putImageData(new ImageData(rgba, this.#canvas.width, this.#canvas.height), 0, 0);
        }
    }
}
