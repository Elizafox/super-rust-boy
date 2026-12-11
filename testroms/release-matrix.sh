#!/bin/sh
# SPDX-License-Identifier: Unlicense

set -eu

case "${1:-}" in
    '') suite=headless ;;
    --sdl) suite=SDL3 ;;
    -h|--help)
        echo "Usage: $0 [--sdl]"
        exit 0
        ;;
    *) echo "Usage: $0 [--sdl]" >&2; exit 2 ;;
esac
if [ "$#" -gt 1 ]; then
    echo "Usage: $0 [--sdl]" >&2
    exit 2
fi

CDPATH='' cd -- "$(dirname -- "$0")/.."
if [ ! -d testroms/third-party ]; then
    echo "Stage the release fixtures first (see testroms/README.md)." >&2
    exit 1
fi
if ! command -v magick >/dev/null 2>&1; then
    echo "ImageMagick's magick command is required for the release matrix." >&2
    exit 1
fi
printf 'Stock-ROM-free release matrix (%s)\n' "$suite"
set --
if [ "$suite" = SDL3 ]; then
    set -- --all-features
fi
exec cargo test --locked --offline --workspace --release --no-fail-fast "$@" \
    -- --include-ignored --skip stock_boot::
