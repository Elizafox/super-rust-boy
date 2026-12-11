// SPDX-License-Identifier: Unlicense

// Set the saved theme before the stylesheet loads to avoid flashing the default.
(() => {
    const key = 'super-rust-boy.theme';
    const root = document.documentElement;
    try {
        const saved = localStorage.getItem(key);
        if (saved) root.dataset.theme = saved;
    } catch {
        // If storage is unavailable, the default CSS palette still applies.
    }
    document.addEventListener('DOMContentLoaded', () => {
        const select = document.getElementById('theme');
        const status = document.getElementById('theme-status');
        const fallback = select.value;
        select.value = root.dataset.theme ?? fallback;
        select.value ||= fallback;
        root.dataset.theme = select.value;
        select.addEventListener('change', () => {
            root.dataset.theme = select.value;
            try {
                localStorage.setItem(key, select.value);
                status.hidden = true;
            } catch {
                status.hidden = false;
            }
        });
    }, { once: true });
})();
