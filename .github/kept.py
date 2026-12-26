#!/usr/bin/env python3
# The few parts of the VM tests' machines (tests/kept.nix) main keeps for
# every run, as a folder Nix takes them from by store path (kept.yml).
#   kept.py key          what it would hold, as the cache's key
#   kept.py make <dir>   built, or taken where they are, and written there
# Tests: .github/tests/test_kept.py
import hashlib
import json
import os
import pathlib
import subprocess
import sys

NIXPKGS = "cache.nixos.org-1:"


def out_of(*args):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, text=True).stdout


def parts():
    root = pathlib.Path(__file__).resolve().parent.parent
    rev = out_of("git", "-C", str(root), "rev-parse", "HEAD").strip()
    ask = f'map (p: {{ drv = p.drvPath; out = p.outPath; }}) (import {root}/tests/kept.nix (builtins.getFlake "git+file://{root}?shallow=1&rev={rev}"))'
    return json.loads(out_of("nix", "eval", "--json", "--impure", "--expr", ask))


def key(some):
    return "nix-kept-" + hashlib.sha256("\n".join(sorted(p["out"] for p in some)).encode()).hexdigest()[:32]


def write(to, path, info):
    nar = f"{to}/{os.path.basename(path)}.nar.zst"
    dump = subprocess.Popen(["nix-store", "--dump", path], stdout=subprocess.PIPE)
    subprocess.run(["zstd", "-q", "-o", nar], stdin=dump.stdout, check=True)
    if dump.wait():
        raise RuntimeError(f"{path} was not read")
    names = " ".join(sorted(os.path.basename(r) for r in info["references"]))
    pathlib.Path(to, f"{os.path.basename(path)[:32]}.narinfo").write_text(
        f"StorePath: {path}\nURL: {os.path.basename(nar)}\nCompression: zstd\nNarHash: {info['narHash']}\nNarSize: {info['narSize']}\nReferences: {names}\n")


def make(to, some):
    subprocess.run(["nix", "build", "-L", "--no-link", *(f"{p['drv']}^out" for p in some)], check=True)
    os.makedirs(to)
    pathlib.Path(to, "nix-cache-info").write_text("StoreDir: /nix/store\n")
    got = json.loads(out_of("nix", "path-info", "--json", "--recursive", *(p["out"] for p in some)))
    # what nixpkgs' cache has, every run takes from there
    for path, info in (got.items() if isinstance(got, dict) else [(i["path"], i) for i in got]):
        if not any(s.startswith(NIXPKGS) for s in info.get("signatures") or []):
            write(to, path, info)
            print("kept:", path)


if __name__ == "__main__":
    if sys.argv[1] == "key":
        print(key(parts()))
    else:
        make(sys.argv[2], parts())
