// SPDX-License-Identifier: Unlicense

// Schedule small stereo buffers against the audio clock. The queue is bounded
// so a slow or backgrounded tab does not play a backlog on return.
export class AudioOutput {
    #context;
    #end = 0;
    #sources = new Set();

    async enable() {
        this.#context ??= new AudioContext();
        await this.#context.resume();
    }

    stop() {
        for (const source of this.#sources) source.stop();
        this.#sources.clear();
        this.#end = 0;
    }

    push(samples, rate, speed) {
        const context = this.#context;
        if (context?.state !== 'running' || samples.length === 0) return;
        const now = context.currentTime;
        if (this.#end > now + 0.1) return;
        // Restart with enough lead to tolerate ordinary display scheduling jitter.
        if (this.#end < now + 0.005) this.#end = now + 0.04;
        const buffer = context.createBuffer(2, samples.length / 2, rate);
        const left = buffer.getChannelData(0);
        const right = buffer.getChannelData(1);
        for (let i = 0; i < left.length; i++) {
            left[i] = samples[2 * i];
            right[i] = samples[2 * i + 1];
        }
        const source = context.createBufferSource();
        source.buffer = buffer;
        source.playbackRate.value = speed;
        source.connect(context.destination);
        source.onended = () => this.#sources.delete(source);
        source.start(this.#end);
        this.#sources.add(source);
        this.#end += buffer.duration / speed;
    }
}
