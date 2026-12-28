#!/usr/bin/env python3
"""Whether this branch is ready to be sent: the faults that turn a group red and
that a computer finds in minutes. Only what the changes since main touch is
looked at; the walk, the VM tests and each crate's own tests stay the author's
and CI's.
  python3 .github/ready.py
Red: exits 1 and shows what each red check said. Tests: .github/tests/test_ready.py"""
import importlib.util
import os
import platform
import re
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import changes
import units

spec = importlib.util.spec_from_file_location("windows_lint", Path(__file__).with_name("windows-lint.py"))
windows = importlib.util.module_from_spec(spec)
spec.loader.exec_module(windows)

ANDROID = "aarch64-linux-android"
APP = changes.DIRS["commonty-app"]


def android(tmp):
    """app.yml's own lint for Android; no C is looked at, as in windows-lint.py"""
    job = Path(units.ROOT, ".github/workflows/app.yml").read_text()
    lint = re.search(r"cargo (clippy [^\n]*--target aarch64-linux-android(?:[^\n]*\\\n)+[^\n]*) -- \$DENY", job)[1]
    env = {f"{tool}_{ANDROID.replace('-', '_')}": str(Path(__file__).with_name("windows-cc.sh")) for tool in ("CC", "CXX", "AR")}
    env |= {"WRY_ANDROID_PACKAGE": "org.commonty.app", "TAURI_ANDROID_PACKAGE_UNESCAPED": "org.commonty.app", "WRY_ANDROID_LIBRARY": "commonty_app",
            "WRY_ANDROID_KOTLIN_FILES_OUT_DIR": f"{tmp}/kotlin", "TAURI_ANDROID_PROJECT_PATH": f"{tmp}/project", "CARGO_PROFILE_DEV_DEBUG": "0",
            "OPUS_LIB_DIR": str(units.ROOT)}
    return ["cargo", *lint.replace("\\\n", " ").split(), "--", "-D", "warnings"], env


def checks(files, tmp="/tmp"):
    """What these files ask for: (name, command, environment), cargo's apart, as
    they wait for each other"""
    any_of = lambda *ends: any(f.endswith(ends) for f in files)
    python = [sys.executable, "-B"]
    tests = [("the scripts' tests", [*python, "-m", "unittest", "discover", "-s", ".github/tests"], {})]
    tests += [(f"the tests of .github/{d}", [*python, "-m", "unittest", "discover", "-s", f".github/{d}"], {})
              for d in ("release", "runner", "storage") if changes.needs(files, [f".github/{d}"])]
    beside = tests + [("api.txt", [*python, ".github/api.py", "--check"], {})]
    if any_of("Cargo.toml", "Cargo.lock", "Cargo.nix", "flake.lock"):
        beside.append(("Cargo.nix", ["nix", "--extra-experimental-features", "nix-command flakes", "build", "-L", "--no-link",
                                     f".#checks.{platform.machine()}-linux.cargo-nix"], {}))
    if changes.needs(files, ["app/web"]):
        beside.append(("the pages' tests", ["bash", "-c", "cd app/web && find . -name '*.test.mjs' -print0 | xargs -0 node --test"], {}))
    cargo = []
    rust = [f for f in files if f.endswith((".rs", "Cargo.toml", "Cargo.lock"))]
    if changes.needs(files, ["app/web"]) or changes.needs(rust, changes.JOBS["app"]["android"]):
        cargo.append(("a locked app's calls (doortest.rs)", ["cargo", "test", "-p", "commonty-app", "--lib", "doortest"],
                      {"CARGO_PROFILE_TEST_OPT_LEVEL": "0"}))  # a table is compared, nothing runs long
    if windows.crates(files):
        cargo.append(("Windows' lint", [*python, ".github/windows-lint.py"], {}))
    if changes.needs(rust, changes.JOBS["app"]["android"]):
        cargo.append(("Android's lint", *android(tmp)))
    return beside, cargo


def run(name, command, env, red):
    began = time.monotonic()
    try:
        r = subprocess.run(command, cwd=units.ROOT, env=os.environ | env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        said, ok = r.stdout, r.returncode == 0
    except OSError as e:
        said, ok = f"not checked: {e}", False
    print(f"{'ok ' if ok else 'RED'} {name} ({time.monotonic() - began:.0f} s)", flush=True)
    if not ok:
        red.append((name, said))


def main():
    git = lambda *a: subprocess.run(["git", *a], cwd=units.ROOT, check=True, capture_output=True, text=True).stdout.strip()
    git("fetch", "-q", "--no-tags", "origin", "+refs/heads/main:refs/remotes/origin/main")
    if left := git("status", "--porcelain"):
        print(f"commit first, a head is what is sent:\n{left}")
        return 1
    if behind := int(git("rev-list", "--count", "HEAD..origin/main")):
        print(f"main has {behind} commits this branch does not: merge it first, or they are not tried together")
    red = []
    with tempfile.TemporaryDirectory() as tmp:
        for d in ("kotlin", "project/app"):
            os.makedirs(f"{tmp}/{d}")
        subprocess.run(["rustup", "target", "add", ANDROID], stderr=subprocess.DEVNULL, check=False)
        beside, cargo = checks(windows.changed(), tmp)
        threads = [threading.Thread(target=run, args=(*c, red)) for c in beside]
        threads.append(threading.Thread(target=lambda: [run(*c, red) for c in cargo]))
        for t in threads:
            t.start()
        for t in threads:
            t.join()
    for name, said in red:
        print(f"\n=== {name}\n" + "\n".join(said.splitlines()[-40:]))
    print(f"\n{'not ready' if red else 'ready'}: {git('rev-parse', 'HEAD')}")
    return 1 if red else 0


if __name__ == "__main__":
    sys.exit(main())
