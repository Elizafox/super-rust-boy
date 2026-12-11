// SPDX-License-Identifier: Unlicense

// Match the Game Boy Camera sensor and the WASM frame interface.
const width = 128;
const height = 112;

export class Webcam {
    constructor(controls, button, status) {
        this.controls = controls;
        this.button = button;
        this.status = status;
    }

    update(available, playing) {
        this.controls.hidden = !available;
        this.button.disabled = !playing;
    }

    toggle(player) {
        if (this.capture) this.stop();
        else void this.start(player);
    }

    async start(player) {
        const capture = { player };
        this.capture = capture;
        this.setStatus('Cancel Webcam', 'Waiting for the webcam…');
        try {
            if (!navigator.mediaDevices?.getUserMedia) {
                throw new Error('Webcam access requires HTTPS or localhost and a supported browser.');
            }
            const stream = await navigator.mediaDevices.getUserMedia({
                video: { width: { ideal: 640 }, height: { ideal: 480 }, frameRate: { ideal: 30 } },
                audio: false,
            });
            // Permission can resolve after cancellation or a ROM change. Never
            // attach that stream or call into a player that may have been freed.
            if (this.capture !== capture) {
                for (const track of stream.getTracks()) track.stop();
                return;
            }
            capture.stream = stream;
            const track = stream.getVideoTracks()[0];
            if (!track || track.readyState === 'ended') throw new Error('No live video track.');
            track.addEventListener('ended', () => {
                if (this.capture === capture) this.fail(new Error('The camera disconnected or access ended.'));
            });

            const video = document.createElement('video');
            video.muted = true;
            video.playsInline = true;
            capture.video = video;
            video.srcObject = stream;
            await video.play();
        } catch (cause) {
            if (this.capture === capture) this.fail(cause);
        }
    }

    sample() {
        const capture = this.capture;
        const video = capture?.video;
        if (!video || video.paused || video.readyState < HTMLMediaElement.HAVE_CURRENT_DATA
            || !video.videoWidth || !video.videoHeight || video.currentTime === capture.lastTime) return;
        try {
            if (!this.context) {
                const canvas = document.createElement('canvas');
                canvas.width = width;
                canvas.height = height;
                this.context = canvas.getContext('2d', { willReadFrequently: true });
                if (!this.context) throw new Error('Could not read camera pixels.');
                this.frame = new Uint8Array(width * height);
            }
            const sourceWidth = video.videoWidth;
            const sourceHeight = video.videoHeight;
            const w = Math.min(sourceWidth, sourceHeight * width / height);
            const h = Math.min(sourceHeight, sourceWidth * height / width);
            this.context.drawImage(video, (sourceWidth - w) / 2, (sourceHeight - h) / 2, w, h, 0, 0, width, height);
            const { data } = this.context.getImageData(0, 0, width, height);
            for (let i = 0, p = 0; i < this.frame.length; i++, p += 4) {
                this.frame[i] = Math.floor((299 * data[p] + 587 * data[p + 1] + 114 * data[p + 2] + 500) / 1000);
            }
            capture.player.set_camera_frame(this.frame);
            if (capture.lastTime === undefined) this.setStatus('Stop Webcam', 'Webcam on.');
            capture.lastTime = video.currentTime;
        } catch (cause) {
            this.fail(cause);
        }
    }

    stop(clear = true) {
        const capture = this.capture;
        this.capture = undefined;
        if (capture?.stream) {
            for (const track of capture.stream.getTracks()) track.stop();
        }
        if (capture?.video) capture.video.srcObject = null;
        if (clear && capture?.lastTime !== undefined) capture.player.clear_camera_frame();
        this.setStatus('Start Webcam', 'Webcam off.');
    }

    fail(cause) {
        this.stop();
        this.status.textContent = 'Webcam unavailable. ' + (cause?.message ?? String(cause));
    }

    setStatus(label, status) {
        this.button.textContent = label;
        this.status.textContent = status;
    }
}
