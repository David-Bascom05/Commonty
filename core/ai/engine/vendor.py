#!/usr/bin/env python3
"""The engine's upstream sources, taken again from upstream (docs/internal/dependencies.md).

  vendor.py                write vendor/ again: the commits below, the files below, our patches (patches/)
  vendor.py --check        every file is the one vendor/FILES names, by its hash, and no other is there (no network)
  vendor.py --same         the same, and vendor/ is what upstream and our patches make

--from <folder>, with the last or without: upstream's sources lie there as <folder>/<name> already, and git is not asked.

An update: change `tag` and `commit`, run it, build and test on each system. A file upstream added that a build needs
stops that build by its name: it goes on the list. A patch that no longer applies stops this script.
"""
import argparse
import filecmp
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
UPSTREAM = {
    "llama.cpp": {
        "url": "https://github.com/ggml-org/llama.cpp",
        "tag": "b9999",
        "commit": "47c786924ad1ab7e91da2cdc72fcdb563780c2bd",
        # What Linux, Windows and both Macs compile, and what CMake reads to do it. Not taken: the other processors
        # (loongarch, powerpc, riscv, s390, wasm), the graphics cards, the plugin builds' cpu-feats, mtmd-helper (it opens
        # sound and picture files, with miniaudio and stb), examples, tools, servers, tests.
        # A graphics card through Vulkan, for a build that ships it: ggml/include/ggml-vulkan.h, ggml/src/ggml-vulkan/**
        "files": """
            LICENSE CMakeLists.txt
            cmake/build-info.cmake cmake/common.cmake cmake/license.cmake cmake/llama-config.cmake.in cmake/llama.pc.in
            include/llama.h
            src/CMakeLists.txt src/*.cpp src/*.h src/models/*.cpp src/models/*.h
            tools/mtmd/clip*.cpp tools/mtmd/clip*.h tools/mtmd/mtmd.cpp tools/mtmd/mtmd.h
            tools/mtmd/mtmd-audio.* tools/mtmd/mtmd-image.* tools/mtmd/models/* tools/mtmd/debug/mtmd-debug.h
            ggml/CMakeLists.txt ggml/cmake/common.cmake ggml/cmake/ggml-config.cmake.in
            ggml/include/ggml.h ggml/include/ggml-alloc.h ggml/include/ggml-backend.h ggml/include/ggml-cpp.h
            ggml/include/ggml-cpu.h ggml/include/ggml-opt.h ggml/include/gguf.h
            ggml/src/CMakeLists.txt ggml/src/*.c ggml/src/*.cpp ggml/src/*.h
            ggml/src/ggml-cpu/CMakeLists.txt ggml/src/ggml-cpu/*.c ggml/src/ggml-cpu/*.cpp ggml/src/ggml-cpu/*.h
            ggml/src/ggml-cpu/amx/* ggml/src/ggml-cpu/llamafile/*
            ggml/src/ggml-cpu/arch/arm/* ggml/src/ggml-cpu/arch/x86/*
        """,
        "not": """
            src/llama-quant.h
            ggml/src/ggml-cpu/arch/*/cpu-feats.cpp
        """,
    },
    "whisper.cpp": {
        "url": "https://github.com/ggml-org/whisper.cpp",
        "tag": "v1.9.6",
        "commit": "96ec4d9823e9d0211944172da35f9f29134af990",
        # its ggml is llama.cpp's, the newer of the two; ../native lists its sources, so its own CMake is not taken
        "files": """
            LICENSE include/whisper.h src/whisper.cpp src/whisper-arch.h src/whisper-logging.h src/aneforge/*
        """,
        "not": "",
    },
}


def run(*cmd, **more):
    subprocess.run([str(c) for c in cmd], check=True, **more)


def fetch(name, into):
    """That commit and nothing else. Git names a commit by the hash of all it holds, so what comes is what was named"""
    u = UPSTREAM[name]
    git = ["git", "-C", into, "-c", "core.autocrlf=false"]
    into.mkdir(parents=True)
    run("git", "init", "-q", into)
    run(*git, "fetch", "-q", "--depth", "1", u["url"], u["commit"])
    run(*git, "checkout", "-q", u["commit"])
    return into


def taken(name, source):
    match = lambda words: {f for w in words.split() for f in source.glob(w) if f.is_file()}
    for w in UPSTREAM[name]["files"].split() + UPSTREAM[name]["not"].split():
        if not match(w):
            sys.exit(f"{name}: upstream has no {w}")
    return sorted(match(UPSTREAM[name]["files"]) - match(UPSTREAM[name]["not"]))


def files(root):
    return sorted(p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file() and p != root / "FILES")


def named(root):
    """What vendor/FILES says: where each folder is from, and every file with its SHA-256"""
    out = ["# Written by ../vendor.py; do not edit"]
    out += [f"# {n}: {u['url']} {u['tag']} {u['commit']}, licence MIT ({n}/LICENSE)" for n, u in UPSTREAM.items()]
    out += [f"# changed by {p.relative_to(HERE).as_posix()}" for p in patches()]
    out += [f"{hashlib.sha256((root / f).read_bytes()).hexdigest()}  {f}" for f in files(root)]
    return "\n".join(out) + "\n"


def patches():
    return sorted((HERE / "patches").glob("*.patch"))


def make(root, given):
    """vendor/ from upstream, in `root`"""
    with tempfile.TemporaryDirectory() as tmp:
        for name in UPSTREAM:
            source = Path(given, name) if given else fetch(name, Path(tmp, name))
            for f in taken(name, source):
                to = root / name / f.relative_to(source)
                to.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(f, to)
    for p in patches():
        # <name>-<what it does>.patch
        name = next(n for n in UPSTREAM if p.name.startswith(n + "-"))
        run("patch", "-s", "-p1", "--fuzz=0", "--no-backup-if-mismatch", "-d", root / name, "-i", p)
    (root / "FILES").write_bytes(named(root).encode())


def check(root):
    if (root / "FILES").read_bytes() != named(root).encode():
        said = dict(reversed(l.split("  ", 1)) for l in (root / "FILES").read_text().splitlines() if not l.startswith("#"))
        is_ = dict(reversed(l.split("  ", 1)) for l in named(root).splitlines() if not l.startswith("#"))
        wrong = sorted(f for f in said.keys() | is_.keys() if said.get(f) != is_.get(f)) or ["FILES"]
        sys.exit("not as core/ai/engine/vendor.py made it (change patches/ and run it, never a file by hand): " + ", ".join(wrong[:20]))


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--check", action="store_true")
    a.add_argument("--same", action="store_true")
    a.add_argument("--from", dest="given")
    a = a.parse_args()
    vendor = HERE / "vendor"
    if a.check or a.same:
        check(vendor)
        if not a.same:
            return
    with tempfile.TemporaryDirectory(dir=None if a.same else HERE) as tmp:
        new = Path(tmp, "vendor")
        new.mkdir()
        make(new, a.given)
        if a.same:
            wrong = sorted(f for f in set(files(new)) | set(files(vendor)) | {"FILES"}
                           if not ((new / f).is_file() and (vendor / f).is_file() and filecmp.cmp(new / f, vendor / f, shallow=False)))
            if wrong:
                sys.exit("not what upstream and our patches make: " + ", ".join(wrong[:20]))
            return
        if vendor.exists():
            shutil.rmtree(vendor)
        os.rename(new, vendor)


if __name__ == "__main__":
    main()
