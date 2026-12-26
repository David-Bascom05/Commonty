#!/usr/bin/env python3
"""Windows' lint of what this branch changes, on Linux, before a push: the
errors of the job `platforms-lint` (app.yml), such as a test helper "never
used" there because only Unix' tests use it.
  python3 .github/windows-lint.py [crate]...
Without a crate: those with a file changed since origin/main, committed or not.
Nothing is linked and no C is looked at, so windows-cc.sh stands in for the C
compiler and writes empty files. Tests: .github/tests/test_windows_lint.py"""
import os
import subprocess
import sys
from pathlib import Path

import changes
import units

TARGET = "x86_64-pc-windows-msvc"


def crates(files):
    """The crates to lint for these files: the desktop's own, and for one of
    core's that the window is built on, the window, which reads it"""
    window = units.reads(changes.DIRS["commonty-app"], changes.DEPS)
    found = set()
    for f in files:
        if not f.endswith((".rs", "/Cargo.toml")):
            continue
        d = max((d for d in changes.NAMES if f.startswith(d + "/")), key=len, default=None)
        if changes.NAMES.get(d) in changes.DESKTOP:
            found.add(changes.NAMES[d])
        elif d in window:
            found.add("commonty-app")
    return sorted(found)


def changed():
    git = lambda *a: subprocess.run(["git", *a], cwd=units.ROOT, check=True, capture_output=True, text=True).stdout.splitlines()
    return git("diff", "--name-only", git("merge-base", "origin/main", "HEAD")[0]) + git("ls-files", "-o", "--exclude-standard")


def main(names):
    names = names or crates(changed())
    if not names:
        print("no crate of the app changed")
        return 0
    print("Windows' lint:", *names, flush=True)
    subprocess.run(["rustup", "target", "add", TARGET], check=True, stderr=subprocess.DEVNULL)
    cc = str(Path(__file__).with_name("windows-cc.sh"))
    env = os.environ | {f"{tool}_{TARGET.replace('-', '_')}": cc for tool in ("CC", "CXX", "AR")}
    # audiopus_sys builds its C with CMake, unless told that it is there
    env["OPUS_LIB_DIR"] = str(units.ROOT)
    env["CARGO_PROFILE_DEV_DEBUG"] = "0"  # nothing runs: a third of the disk
    return subprocess.run(["cargo", "clippy", "--keep-going", "--all-targets", "--target", TARGET,
                           *(a for n in names for a in ("-p", n)), "--", "-D", "warnings"], cwd=units.ROOT, env=env).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
