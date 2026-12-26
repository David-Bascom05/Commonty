#!/usr/bin/env python3
# The outside crates of the flake's checks (nixchecks.py), each its own derivation
# (core/rust.nix) that only a lock file changes: main keeps them for every
# run, as a folder Nix takes them from by store path (kept.yml).
#   nix-crates.py key          what it would hold, as the cache's key
#   nix-crates.py make <dir>   built, and written there
# Tests: .github/tests/test_nix_crates.py
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys

import kept
import nixchecks

ROOT = pathlib.Path(__file__).resolve().parent.parent
# what decides which crates there are, and how they are built
READS = ["Cargo.nix", "Cargo.lock", "flake.lock", "core/rust.nix", "core/wasm.nix", ".github/nix-crates.py", ".github/kept.py"]


def checks():
    return [f"checks.x86_64-linux.{n}" for n in sorted(nixchecks.CHECKS)]


def key():
    said = "\n".join([*checks(), *((ROOT / f).read_text() for f in READS)])
    return "nix-crates-" + hashlib.sha256(said.encode()).hexdigest()[:32]


def outside(paths):
    """Of the derivations a check is built from, the crates that are not ours"""
    return sorted(p for p in paths if re.match(
        r"\w{32}-(rust_(?!commonty).*|cargo-vendor-dir|commonty-[a-z]+-worker-outside-0\.1\.0)\.drv$", os.path.basename(p)))


def crates():
    drvs = kept.out_of("nix", "path-info", "--derivation", *(f"{ROOT}#{c}" for c in checks())).split()
    return [f"{p}^*" for p in outside(kept.out_of("nix-store", "--query", "--requisites", *drvs).split())]


def make(to, wanted):
    subprocess.run(["nix", "build", "-L", "--no-link", *wanted], check=True)
    os.makedirs(to)
    pathlib.Path(to, "nix-cache-info").write_text("StoreDir: /nix/store\n")
    got = json.loads(kept.out_of("nix", "path-info", "--json", "--recursive", *wanted))
    # what nixpkgs' cache has, every run takes from there
    for path, info in (got.items() if isinstance(got, dict) else [(i["path"], i) for i in got]):
        if not any(s.startswith(kept.NIXPKGS) for s in info.get("signatures") or []):
            kept.write(to, path, info)


if __name__ == "__main__":
    if sys.argv[1] == "key":
        print(key())
    else:
        make(sys.argv[2], crates())
