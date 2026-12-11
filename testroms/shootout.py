# SPDX-License-Identifier: Unlicense

"""Run GBEmulatorShootout's ROM inventory and screenshot scorer headlessly."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
from types import ModuleType

from PIL import Image

SIZE = (160, 144)
FRAME_BYTES = math.prod(SIZE) * 3


def run_case(case, binary, skip_boot):
    # The upstream test model is broadly CGB, but some references name a revision.
    revision = re.search(r"\(CGB Rev([CD])\)$", case.name)
    model = f"CGB-{revision[1]}" if revision else case.model
    # The upstream window runner samples every 100 ms and allows 5 s plus
    # emulator startup time. Use a 1 s startup allowance in emulated time.
    command = [binary, model, case.rom, str(math.ceil((case.runtime + 6) * 10))]
    if skip_boot:
        command.append("--skip-boot")
    try:
        proc = subprocess.run(command, check=True, capture_output=True, timeout=120)
    except subprocess.CalledProcessError as error:
        return model, "ERROR", None, error.stderr.decode(errors="replace").strip()
    except subprocess.TimeoutExpired:
        return model, "ERROR", None, "frame runner timed out"
    if not proc.stdout or len(proc.stdout) % FRAME_BYTES:
        return model, "ERROR", None, "missing or incomplete RGB frame"
    for offset in range(0, len(proc.stdout), FRAME_BYTES):
        frame = Image.frombytes("RGB", SIZE, proc.stdout[offset:offset + FRAME_BYTES])
        verdict = case.checkResult(frame)
        if verdict is not None:
            return model, verdict, frame, None
    return model, case.getDefaultResult(), frame, None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path, help="local GBEmulatorShootout checkout")
    parser.add_argument("binary", type=Path, help="built shootout_frames example")
    parser.add_argument("output", type=Path, help="write JSON results with PNG screenshots")
    parser.add_argument("--test", action="append", help="upstream test name filter, repeatable")
    parser.add_argument("--skip-boot", action="store_true", help="diagnostic, not the default score")
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 8))
    args = parser.parse_args()
    checkout, binary, output = (path.resolve() for path in (args.checkout, args.binary, args.output))
    if args.jobs < 1 or not binary.is_file() or not (checkout / "test.py").is_file():
        parser.error("expected a Shootout checkout, a built example, and a positive job count")
    revision = subprocess.check_output(
        ["git", "-C", checkout, "rev-parse", "HEAD"], text=True
    ).strip()

    # Upstream imports PyAutoGUI at module load even when only using its
    # screenshot comparator. No window or desktop operation is used here.
    sys.modules["pyautogui"] = ModuleType("pyautogui")
    sys.path.insert(0, str(checkout))
    os.chdir(checkout)
    from main import checkFilter, tests
    from util import imageToBase64

    selected = [case for case in tests if checkFilter(case, args.test)]
    if not selected or len({case.name for case in selected}) != len(selected):
        parser.error("selected inventory must be nonempty with unique case names")
    results = {}
    counts = Counter()
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        futures = [pool.submit(run_case, case, binary, args.skip_boot) for case in selected]
        for case, future in zip(selected, futures):
            model, verdict, frame, error = future.result()
            counts[verdict] += 1
            print(f"{verdict:5} {model:5} {case.name}" + (f" — {error}" if error else ""), flush=True)
            results[case.name] = {
                "model": model,
                "result": verdict,
                "scored": bool(case.pass_result),
                "screenshot": imageToBase64(frame) if frame is not None else None,
                "error": error,
            }
    output.write_text(json.dumps({
        "shootout_revision": revision,
        "boot": "skip" if args.skip_boot else "builtin",
        "tests": results,
    }, indent=2) + "\n", encoding="utf-8")
    print(", ".join(f"{counts[kind]} {kind}" for kind in ("PASS", "FAIL", "ERROR", "INFO")))
    return int(bool(counts["FAIL"] or counts["ERROR"]))


if __name__ == "__main__":
    sys.exit(main())
