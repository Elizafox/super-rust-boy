#!/bin/sh
# SPDX-License-Identifier: Unlicense

set -eu
cd "$(dirname "$0")/../.."

version=0.2.130
if ! command -v wasm-bindgen >/dev/null 2>&1 || [ "$(wasm-bindgen --version)" != "wasm-bindgen $version" ]; then
    printf 'Install wasm-bindgen-cli %s to match the Rust crate.\n' "$version" >&2
    exit 1
fi

# Use the same target directory for cargo and bindgen, including in CI.
build_dir=${CARGO_TARGET_DIR:-target}
site_dir=$build_dir/web
cargo build --locked --release --package super-rust-boy-web --target wasm32-unknown-unknown --target-dir "$build_dir"
mkdir -p "$site_dir"
wasm-bindgen --target web --out-dir "$site_dir" --out-name emulator --no-typescript \
    "$build_dir/wasm32-unknown-unknown/release/super_rust_boy_web.wasm"
cp -R crates/web/static/. "$site_dir/"
printf 'Web frontend built in %s\n' "$site_dir"
