// SPDX-License-Identifier: Unlicense

let database;

function connect() {
    if (!database) {
        database = new Promise((resolve, reject) => {
            const request = indexedDB.open('super-rust-boy', 2);
            request.onupgradeneeded = event => {
                if (event.oldVersion < 1) request.result.createObjectStore('battery');
                request.result.createObjectStore('states');
            };
            request.onerror = () => reject(request.error);
            request.onsuccess = () => {
                const db = request.result;
                db.onversionchange = () => {
                    db.close();
                    database = undefined;
                };
                resolve(db);
            };
        }).catch(error => {
            database = undefined;
            throw error;
        });
    }
    return database;
}

export function sameBytes(a, b) {
    return a === b || Boolean(a && b && a.length === b.length && a.every((byte, i) => byte === b[i]));
}

async function readBytes(store, key) {
    const db = await connect();
    return new Promise((resolve, reject) => {
        const tx = db.transaction(store);
        const request = tx.objectStore(store).get(key);
        tx.oncomplete = () => resolve(request.result);
        tx.onabort = () => reject(tx.error);
    });
}

export function readBattery(key) {
    return readBytes('battery', key);
}

export function readState(rom, model) {
    return readBytes('states', [rom, model]);
}

export async function writeState(rom, model, bytes) {
    const db = await connect();
    return new Promise((resolve, reject) => {
        const tx = db.transaction('states', 'readwrite');
        tx.objectStore('states').put(bytes, [rom, model]);
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error);
    });
}

export async function writeBattery(key, previous, bytes) {
    const db = await connect();
    return new Promise((resolve, reject) => {
        const tx = db.transaction('battery', 'readwrite');
        const store = tx.objectStore('battery');
        const current = store.get(key);
        let conflict = false;
        current.onsuccess = () => {
            // A stale tab must not overwrite progress saved by another tab.
            if (!sameBytes(current.result, previous)) {
                conflict = true;
                tx.abort();
            } else {
                store.put(bytes, key);
            }
        };
        tx.oncomplete = resolve;
        tx.onabort = () => reject(conflict
            ? new Error('Another tab changed this save. Export your progress before reloading.')
            : tx.error);
    });
}
