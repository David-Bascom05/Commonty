#!/usr/bin/env python3
"""The iPhone app's crates looked at on Linux, before a Mac is asked for: each
of this repository's crates that the app is built on there, by clippy, for an
iPhone and for its simulator. Most faults show here, in minutes.
  python3 .github/iphone-check.py [--target aarch64-apple-ios] [crate]...
Nothing is linked and no C or Swift is looked at, so windows-cc.sh stands in
for the C compiler, and a script of two lines for Apple's `xcrun`.
Tests: .github/tests/test_iphone_check.py"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

import changes
import units

TARGETS = ["aarch64-apple-ios", "aarch64-apple-ios-sim"]
APP = "commonty-app"


def built(target):
    """The repository's crates the app is built from on this system, by cargo"""
    out = subprocess.run(["cargo", "tree", "-q", "--locked", "--target", target, "-e", "normal", "--prefix", "none", "-f", "{p}", "-p", APP],
                         cwd=units.ROOT, check=True, capture_output=True, text=True).stdout
    return sorted({line.split()[0] for line in out.splitlines() if line} & set(changes.DIRS))


def stand_ins(at):
    """A folder with an `xcrun` that answers, and an SDK with nothing in it:
    build scripts ask for both before they compile"""
    sdk, bins = at / "sdk", at / "bin"
    sdk.mkdir(parents=True, exist_ok=True)
    bins.mkdir(exist_ok=True)
    xcrun = bins / "xcrun"
    xcrun.write_text(f'#!/bin/sh\ncase "$*" in *show-sdk-version*) echo 26.0 ;; *) echo "{sdk}" ;; esac\n')
    xcrun.chmod(0o755)
    return sdk, bins


def env_for(targets, at, base):
    sdk, bins = stand_ins(at)
    cc = str(Path(__file__).resolve().with_name("windows-cc.sh"))
    env = dict(base) | {"SDKROOT": str(sdk), "PATH": f"{bins}:{base.get('PATH', '')}"}
    for target in (t.replace("-", "_") for t in targets):
        env |= {f"{tool}_{target}": cc for tool in ("CC", "CXX", "AR")} | {f"RANLIB_{target}": "true"}
    # audiopus_sys builds its C with CMake, unless told that it is there
    env["OPUS_LIB_DIR"] = str(units.ROOT)
    env["CARGO_PROFILE_DEV_DEBUG"] = "0"  # nothing runs: a third of the disk
    return env


def command(targets, names):
    """The app's program and every library under it; a crate's other programs
    are a server's or a computer's. --keep-going: each crate says its own faults"""
    program = ["--bin", APP] if APP in names else []
    return ["cargo", "clippy", "--locked", "--keep-going", *(x for t in targets for x in ("--target", t)),
            *(x for n in names for x in ("-p", n)), "--lib", *program, "--", "-D", "warnings"]


def main(args):
    p = argparse.ArgumentParser()
    p.add_argument("--target", choices=TARGETS, action="append")
    p.add_argument("crates", nargs="*")
    a = p.parse_args(args)
    targets = a.target or TARGETS
    subprocess.run(["rustup", "target", "add", *targets], check=True, stderr=subprocess.DEVNULL)
    at = Path(os.environ.get("CARGO_TARGET_DIR", f"{units.ROOT}/target"), "iphone-check").resolve()
    names = a.crates or sorted({n for t in targets for n in built(t)})
    print(f"{' and '.join(targets)}: {len(names)} crates", flush=True)
    # one after the other: tauri's build script writes app/tauri/gen, and for two
    # targets at once one of them read the other's file half written
    env = env_for(targets, at, os.environ)
    return max([subprocess.run(command([t], names), cwd=units.ROOT, env=env).returncode for t in targets])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
