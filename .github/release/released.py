#!/usr/bin/env python3
"""The release the boxes run, as the tests of mixed releases and of going back
take it (flake.nix, `released`): one command moves all of it, after each box
release (docs/internal/releases.md, OS releases).

  released.py          to the release the boxes are offered now (os.json)
  released.py v0.48    to that one

It writes the tag in flake.nix, its commit in flake.lock (with nix), and the
release's own build of the storage programs in tests/storage/released-package.nix.
"""
import concurrent.futures
import json
import pathlib
import re
import subprocess
import sys
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = "https://github.com/David-Bascom05/Commonty/releases/download"
PACKAGE = "tests/storage/released-package.nix"
STORAGE = "rust_commonty-storage-net"


def fetch(url):
    with urllib.request.urlopen(url, timeout=60) as r:
        return r.read().decode()


def known(url, fetch):
    """the fields of a narinfo; none for nixpkgs' own, which no release carries"""
    try:
        text = fetch(url)
    except urllib.error.HTTPError as e:
        if e.code != 404:
            raise
        return {}
    return dict(line.split(": ", 1) for line in text.splitlines() if ": " in line)


def storage(tag, fetch=fetch):
    """(file, sha256) of the storage programs in the release's binary cache: the
    ones its boxes' systems name"""
    release = json.loads(fetch(f"{SOURCE}/{tag}/release.json"))
    todo = {pathlib.PurePath(box["system"]).name for box in release["boxes"].values()}
    seen = set()
    while todo:
        seen |= todo
        with concurrent.futures.ThreadPoolExecutor(16) as pool:
            infos = dict(zip(todo, pool.map(lambda name: known(f"{SOURCE}/{tag}/{name[:32]}.narinfo", fetch), todo)))
        for name, info in infos.items():
            if info and name[33:].startswith(STORAGE):
                kind, sha = info["FileHash"].split(":")
                if kind != "sha256" or not re.fullmatch("[0-9a-f]{64}", sha):
                    raise SystemExit(f"{name}: no sha256 in hex")
                return info["URL"], sha
        todo = {r for info in infos.values() for r in info.get("References", "").split()} - seen
    raise SystemExit(f"{tag} has no {STORAGE}")


def put(text, pattern, value):
    new, n = re.subn(pattern, lambda m: m[1] + value + m[2], text)
    if n != 1:
        raise SystemExit(f"not found once: {pattern}")
    return new


def moved(flake, package, tag, file, sha):
    flake = put(flake, r'(released\.url = "github:David-Bascom05/Commonty/)[^"]*(")', tag)
    package = put(package, r'(name = "commonty-storage-released-)[^"]*(")', tag.removeprefix("v"))
    package = put(package, r'(url = ")[^"]*(")', f"{SOURCE}/{tag}/{file}")
    return flake, put(package, r'(sha256 = ")[^"]*(")', sha)


def main(args):
    tag = args[0] if args else json.loads(fetch(f"{SOURCE}/index/os.json"))["tag"]
    if not re.fullmatch(r"v0\.\d+", tag):
        raise SystemExit(f"no box release: {tag}")
    paths = ROOT / "flake.nix", ROOT / PACKAGE
    for path, text in zip(paths, moved(*(p.read_text() for p in paths), tag, *storage(tag))):
        path.write_text(text)
    subprocess.run(["nix", "flake", "update", "released", "--flake", str(ROOT)], check=True)
    print(f"the release before is {tag} now")


if __name__ == "__main__":
    main(sys.argv[1:])
