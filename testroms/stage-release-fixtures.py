#!/usr/bin/env python3
# SPDX-License-Identifier: Unlicense

"""Stage the pinned stock-ROM-free release fixtures in a fresh checkout."""

import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from urllib.request import urlopen
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
GITHUB = "https://github.com/"
GAMBATTE_PROBES = [
    "speedchange/*.asm",
    "m2int_m2stat/*.asm",
    "m2int_m3stat/*.asm",
    "m2int_m3stat/scx/*.asm",
    "window/m2int_wx00_m3stat_*.asm",
    "m2int_m0stat/*.asm",
    "m2int_m0irq/*.asm",
    "irq_precedence/late_m0irq_retrigger*.asm",
    "m2int_m2irq/m2int_m2irq_late_retrigger_ds*.asm",
    "dma/hdma_start*.asm",
    "dma/gdma_cycles_*.asm",
    "dma/hdma_*speedchange*.asm",
    "oamdma/*speedchange*.asm",
    "oamdma/late_sp*.asm",
    "oamdma/oamdma_src*cgb04c_out*.asm",
    "oamdma/oamdma_late_halt_stat_*.asm",
    "oamdma/oamdmasrc80_halt_*.asm",
    "oamdma/oamdmasrcC000_hdmasrc0000*.asm",
    "oamdma/oamdma_src80_oambusy_dumper_1.asm",
    "oamdma/oamdma_srcC0_oambusy_dumper_1.asm",
    "oamdma/oamdmasrcC000_gdmasrc0000_gdmalen*.asm",
    "oamdma/oamdmasrcC000_gdmasrcC000_gdmalen*.asm",
    "oamdma/oamdmasrc8000_gdmasrcC000_2xgdmalen09_*.asm",
    "oamdma/oamdmasrcC000_gdmasrcC000_2xgdmalen09_*.asm",
    "sound/ch1_duty0_pos6_to_pos7_timing*.asm",
    "ly0/lycint152_*.asm",
    "halt/m1int_ly_*.asm",
    "m1/lycint143_m1irq_late_retrigger_2*.asm",
    "m1/lycint_vblankirq_late_retrigger_2*.asm",
    "m1/m1irq_enable_after_lyc144_2*.asm",
]


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def export_source(name, dest, *, nested=None):
    """Export the gitlink revisions so local edits and build products cannot enter a fixture."""
    relative = Path("testroms/sources") / name
    source = ROOT / relative
    revision = run(
        "git", "-C", ROOT, "rev-parse", f":{relative.as_posix()}",
        capture_output=True, text=True,
    ).stdout.strip()

    def export(repo, commit, output):
        if not (repo / ".git").exists():
            raise FileNotFoundError(
                f"Missing {repo}. Run git submodule update --init --recursive."
            )
        output.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryFile() as archive:
            run("git", "-C", repo, "archive", "--format=tar", commit, stdout=archive)
            archive.seek(0)
            run("tar", "-xf", "-", "-C", output, stdin=archive)

    export(source, revision, dest)
    if nested:
        pin = run(
            "git", "-C", source, "rev-parse", f"{revision}:{nested}",
            capture_output=True, text=True,
        ).stdout.strip()
        export(source / nested, pin, dest / nested)
    return dest


def release_asset(repo, version, dest, sha256):
    url = f"{GITHUB}{repo}/releases/download/{version}/{dest.name}"
    print(f"Downloading {url}", flush=True)
    dest.parent.mkdir(parents=True, exist_ok=True)
    with urlopen(url, timeout=60) as response, dest.open("wb") as output:
        shutil.copyfileobj(response, output)
    actual = hashlib.sha256(dest.read_bytes()).hexdigest()
    if actual != sha256:
        raise ValueError(f"{dest.name}: expected SHA-256 {sha256}, got {actual}")
    return dest


def copy_matches(directory, pattern, dest):
    files = sorted(directory.glob(pattern))
    if not files:
        raise FileNotFoundError(f"No fixtures match {directory / pattern}")
    dest.mkdir(parents=True, exist_ok=True)
    for path in files:
        shutil.copy2(path, dest)


def stage_gambatte(work, dest):
    test = export_source("gambatte", work / "gambatte") / "test"
    hardware = test / "hwtests"
    sources = set()
    for pattern in GAMBATTE_PROBES:
        matches = set(hardware.glob(pattern))
        if not matches:
            raise FileNotFoundError(f"No Gambatte sources match {pattern}")
        sources.update(matches)
    run(
        sys.executable,
        "qdgbas.py",
        *(p.relative_to(test) for p in sorted(sources)),
        cwd=test,
    )
    for path in sorted(hardware.rglob("*.gbc")) + sorted(
        (hardware / "oamdma").glob("*.dump")
    ):
        target = dest / path.relative_to(hardware)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, target)


def stage(work, dest, legacy_rgbds):
    for name in ("blargg", "compiled", "gbc-hw-tests"):
        export_source(name, dest / name)

    for name, version, rom, checksum in [
        (
            "dmg-acid2",
            "v1.0",
            "dmg-acid2.gb",
            "464e14b7d42e7feea0b7ede42be7071dc88913f75b9ffa444299424b63d1dff1",
        ),
        (
            "cgb-acid2",
            "v1.1",
            "cgb-acid2.gbc",
            "197fb0bcec544f0400527fc707e0a94f55435974986e6986b424ace5de81720e",
        ),
    ]:
        repo = f"mattcurrie/{name}"
        source = export_source(name, work / name)
        release_asset(repo, version, dest / name / rom, checksum)
        shutil.copytree(source / "img", dest / name / "img")

    archive = release_asset(
        "c-sp/game-boy-test-roms",
        "v7.0",
        work / "game-boy-test-roms-v7.0.zip",
        "b9a9d7a1075aa35a3d07c07c34974048672d8520dca9e07a50178f5860c3832c",
    )
    with ZipFile(archive) as bundle:
        folders = {"age-test-roms", "cgb-acid-hell", "rtc3test", "strikethrough"}
        bundle.extractall(
            dest, [n for n in bundle.namelist() if n.split("/")[0] in folders]
        )
    release_asset(
        "ZoomTen/mbc30test",
        "v1.1",
        dest / "mbc30test/MBC3_Test.gbc",
        "e93656e7836cf72d43bc34ead33d99bc1fdfe41b57f8f066d9f94a684f83b326",
    )

    mealybug = export_source("mealybug", work / "mealybug")
    with ZipFile(mealybug / "mealybug-tearoom-tests.zip") as bundle:
        bundle.extractall(dest / "mealybug")
    shutil.copytree(mealybug / "expected", dest / "mealybug/expected")

    gbmicrotest = export_source("gbmicrotest", work / "gbmicrotest")
    copy_matches(gbmicrotest / "bin", "*.gb", dest / "gbmicrotest")
    run(
        ROOT / "testroms/rebuild-gbmicrotest-fixtures.sh",
        ROOT / "testroms/sources/gbmicrotest",
        dest / "gbmicrotest",
    )
    stage_gambatte(work, dest / "gambatte")

    magentests = export_source("magentests", work / "magentests", nested="hardware.inc")
    run("make", "-C", magentests, "ASMFLAGS=", "COLORONLY=-C", "COLORCOMP=-c")
    copy_matches(magentests / "build", "*.gbc", dest / "magentests")

    docboy = export_source("docboy", work / "docboy")
    targets = run(
        "cargo",
        "run",
        "--locked",
        "--offline",
        "-q",
        "-p",
        "super-rust-boy-core",
        "--release",
        "--example",
        "docboy_sweep",
        "--",
        "--list-roms",
        cwd=ROOT,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout.splitlines()
    run("make", "-C", docboy, *targets)
    staged_docboy = dest / "docboy-test-suite"
    for target in targets:
        path = staged_docboy / target
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(docboy / target, path)
    shutil.copytree(docboy / "results", staged_docboy / "results")

    which_gb = export_source("which-gb", work / "which-gb", nested="mgblib")
    run("make", "-C", which_gb, env=legacy_rgbds)
    copy_matches(which_gb / "build", "which.gb", dest / "which-gb")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--legacy-rgbds",
        required=True,
        type=Path,
        help="directory containing the RGBDS v0.5.2 executables for which.gb",
    )
    args = parser.parse_args()
    dest = ROOT / "testroms/third-party"
    if os.path.lexists(dest):
        parser.error(
            f"{dest} already exists. Use the staged fixtures or move it aside before staging."
        )

    legacy_bin = args.legacy_rgbds.resolve()
    legacy_rgbds = {
        **os.environ,
        "PATH": f"{legacy_bin}{os.pathsep}{os.environ['PATH']}",
    }
    for env, version in [(os.environ, "v1.0.4"), (legacy_rgbds, "v0.5.2")]:
        for tool in ("rgbasm", "rgblink", "rgbfix"):
            found = run(
                tool, "--version", env=env, capture_output=True, text=True
            ).stdout.split()
            if found != [tool, version]:
                parser.error(f"Expected {tool} {version}, got {' '.join(found)}")
    for tool in ("git", "tar", "make", "cargo", "wla-gb", "wlalink"):
        if not shutil.which(tool):
            parser.error(f"{tool} is required to stage the fixtures")

    # Publish only after every fetch, checksum and build succeeds.
    with tempfile.TemporaryDirectory(prefix=".stage-release-", dir=dest.parent) as tmp:
        work = Path(tmp)
        staged = work / "fixtures"
        staged.mkdir()
        stage(work, staged, legacy_rgbds)
        staged.rename(dest)
    print(f"Staged pinned release fixtures in {dest}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        sys.exit(f"Could not stage release fixtures: {error}")
