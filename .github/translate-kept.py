#!/usr/bin/env python3
# ONNX Runtime as the live translator's library for phones links it
# (core/translate/native/onnxruntime): twenty minutes of os.yml's job
# `translate`, made of pinned sources alone. Main keeps it for every run, as a
# folder Nix takes it from by store path (kept.yml).
#   translate-kept.py key          what it would hold, as the cache's key
#   translate-kept.py make <dir>   built, and written there
# Tests: .github/tests/test_translate_kept.py
import hashlib
import json
import pathlib
import sys

import kept

ROOT = pathlib.Path(__file__).resolve().parent.parent
PART = f"{ROOT}#checks.x86_64-linux.translate-listen.onnxruntime"


def part():
    return json.loads(kept.out_of("nix", "eval", "--json", PART, "--apply", "p: { drv = p.drvPath; out = p.outPath; }"))


def key(p):
    return "nix-translate-" + hashlib.sha256(p["out"].encode()).hexdigest()[:32]


if __name__ == "__main__":
    if sys.argv[1] == "key":
        print(key(part()))
    else:
        kept.make(sys.argv[2], [part()])
