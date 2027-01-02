#!/usr/bin/env python3
"""The models the preview's Photos looks with, put where the app keeps them,
as the preview itself has no network:  models.py <preview's folder> <convert.py>

models.tsv names each: folder, SHA-256, size and where it comes from. What is
named `convert` is made into the two files of search by core/looks/convert.py
and then deleted. Every file is checked before it has its name.
"""
import hashlib
import os
import subprocess
import sys
import tempfile
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))


def fetched(url, sha, size, to):
    if os.path.exists(to) and os.path.getsize(to) == size:
        return
    os.makedirs(os.path.dirname(to), exist_ok=True)
    print(f"{os.path.basename(url)}, {size // 1_000_000 or 1} MB", flush=True)
    had, got = hashlib.sha256(), 0
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "photo-preview-script/1.0"}), timeout=60) as r, open(to + ".part", "wb") as f:
            while (b := r.read(1 << 20)) and got <= size:
                had.update(b)
                got += len(b)
                f.write(b)
        if got != size or had.hexdigest() != sha:
            raise ValueError(f"{url} is not the file models.tsv names")
        os.replace(to + ".part", to)
    finally:
        if os.path.exists(to + ".part"):
            os.remove(to + ".part")


def main():
    app, convert = os.path.join(sys.argv[1], "data", "org.commonty.app"), sys.argv[2]
    with open(os.path.join(HERE, "models.tsv"), encoding="utf-8") as f:
        rows = [(d, h, int(n), u) for d, h, n, u in (l.rstrip("\n").split("\t") for l in f)]
    for d, h, n, u in rows:
        if d != "convert" and "://" in u:
            fetched(u, h, n, os.path.join(app, d, h))
    made = [(os.path.join(app, d, h), h, u) for d, h, _, u in rows if "://" not in u]
    if all(os.path.exists(to) for to, _, _ in made):
        return
    with tempfile.TemporaryDirectory(dir=app) as tmp:
        for d, h, n, u in rows:
            if d == "convert":
                fetched(u, h, n, os.path.join(tmp, u.rsplit("/", 1)[1]))
        subprocess.run([sys.executable, convert, tmp, tmp], check=True)
        for to, h, name in made:
            with open(os.path.join(tmp, name), "rb") as f:
                if hashlib.file_digest(f, "sha256").hexdigest() != h:
                    raise ValueError(f"{name} was made otherwise than the app expects")
            os.replace(os.path.join(tmp, name), to)


if __name__ == "__main__":
    main()
