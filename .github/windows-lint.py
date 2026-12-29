#!/usr/bin/env python3
"""Windows' lint of what this branch changes, on Linux, before a push: the
errors of the job `platforms-lint` (app.yml), such as a test helper "never
used" there because only Unix' tests use it.
  python3 .github/windows-lint.py [crate]...
Without a crate: those with a file changed since origin/main, committed or not,
one of core's that a desktop's crate is built on too, its library alone: its
programs and tests are Linux'.
Nothing is linked and no C is looked at, so windows-cc.sh stands in for the C
compiler and writes empty files. Tests: .github/tests/test_windows_lint.py"""
import os
import subprocess
import sys
from pathlib import Path

import changes
import units

TARGET = "x86_64-pc-windows-msvc"


def touched(files):
    """The crates these files are of; all, for the Rust they are made with"""
    if changes.needs(files, ["rust-toolchain.toml"]):
        return sorted(changes.DIRS)
    of = (units.unit_of(f, changes.NAMES) for f in files if f.endswith((".rs", "/Cargo.toml")))
    return sorted({changes.NAMES[d] for d in of if d})


def built(roots, target):
    """The workspace's crates that these are built from on this system, by cargo"""
    out = subprocess.run(["cargo", "tree", "-q", "--locked", "--target", target, "-e", "normal,build", "--prefix", "none", "-f", "{p}",
                          *(a for n in roots for a in ("-p", n))], cwd=units.ROOT, check=True, capture_output=True, text=True).stdout
    return {line.split()[0] for line in out.splitlines() if line} & set(changes.DIRS)


def crates(files):
    """The crates to lint for these files: the desktop's own, and those of
    core's that one of them is built on"""
    names = touched(files)
    return sorted(set(names) & (set(changes.DESKTOP) | built(changes.DESKTOP, TARGET))) if names else []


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
    lint = lambda how, some: some and subprocess.run(["cargo", "clippy", "--keep-going", *how, "--target", TARGET, *(a for n in some for a in ("-p", n)),
                                                      "--", "-D", "warnings"], cwd=units.ROOT, env=env).returncode
    own = [n for n in names if n in changes.DESKTOP]
    # both, that all is said at once
    return max([lint(["--all-targets"], own) or 0, lint(["--lib"], [n for n in names if n not in own]) or 0])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
