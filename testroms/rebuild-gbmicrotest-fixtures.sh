#!/bin/sh
# SPDX-License-Identifier: Unlicense

set -eu

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    echo "Usage: $0 PATH_TO_GBMICROTEST_CHECKOUT [OUTPUT_DIRECTORY]" >&2
    exit 2
fi

testroms=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
fixtures=${2:-"$testroms/third-party/gbmicrotest"}
case "$fixtures" in
    /*) ;;
    *) fixtures="$PWD/$fixtures" ;;
esac
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

pin=$(git -C "$testroms/.." rev-parse :testroms/sources/gbmicrotest)
git -C "$1" archive -o "$work/tests.tar" "$pin" \
    tests/header.inc tests/macros.inc \
    tests/line_153_lyc_a.s tests/line_153_lyc_b.s tests/line_153_lyc_c.s \
    tests/halt_op_dupe_delay.s tests/stat_write_glitch_l154_d.s
cd "$work"
tar -xf tests.tar

rebuild() {
    name="$1"
    sed "$2" "tests/$name.s" > "$name.s"
    if cmp -s "tests/$name.s" "$name.s"; then
        echo "Could not apply the fixture correction to tests/$name.s" >&2
        exit 1
    fi
    # An absolute path makes WLA-DX use the corrected source rather than
    # finding the original with the same name in the include directory.
    wla-gb -Itests -DDMG -o "$name.o" "$work/$name.s"
    printf '[objects]\n%s.o\n' "$name" > "$name.link"
    wlalink "$name.link" "$name.gb"
}

# The spaced "+ offset" was dropped from the shipped delays.
rebuild line_153_lyc_a 's/^  long_delay (152 \* 114) + 105[[:space:]]*$/  long_delay 17433/'
rebuild line_153_lyc_b 's/^  long_delay (152 \* 114) + 106[[:space:]]*$/  long_delay 17434/'
rebuild line_153_lyc_c 's/^  long_delay (152 \* 114) + 107[[:space:]]*$/  long_delay 17435/'
# The duplicated NOP puts the DIV read on tick 256 after the reset.
rebuild halt_op_dupe_delay 's/^  test_finish_div \$55[[:space:]]*$/  test_finish_div $01/'
# Unlike its controls, this test never clears the preceding VBlank IF.
rebuild stat_write_glitch_l154_d 's/^  test_finish_if \$E0[[:space:]]*$/  test_finish_if $E1/'
mkdir -p "$fixtures"
cp ./*.gb "$fixtures/"
