#!/usr/bin/env python3
# The cargo caches' own steps (action.yml, docs/design/ci.md, Caches from main):
#   cache.py lock
#       what of Cargo.lock and Cargo.toml decides the outside crates' builds,
#       and the cargo that builds them, as the key names it
#   cache.py restore <target> <matched-key or "">
#       says whether it was a hit, warns on a miss, and marks the time, so
#       report can count what was compiled after it. Then every tracked file
#       gets the time its content first came to the cache, or now: what cargo
#       built before that is old, whichever run built it, and however many
#       saved the cache since
#   cache.py report <target>
#       after the build: how many crates cargo compiled since the restore
#   cache.py prune <target>
#       before main saves: what no later run reads left out (incremental
#       state, packaged bundles, the tests' executables: a run tests what
#       changed, and links that again)
#   cache.py tidy
#       main's caches: the newest of each job and system kept, older ones
#       and the caches no workflow writes any more deleted (GH_TOKEN with
#       actions: write; at most LIMIT deletions a run)
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request

FILES = ".commonty-files"
# the Cargo.lock and Cargo.toml our own crates in the target were built by
OWN = ".commonty-own"
LIMIT = 600
RESTORED = ".commonty-restored"
GB = 10**9
# GitHub keeps 10 GB of caches and drops the least recently used beyond
# that. What main saves, as GitHub stores it, by family (the key without the
# toolchain, lock file and commit): the test holds the sum under the limit
# with room to spare, and tidy warns when a cache outgrows its line
# (docs/design/ci.md, Caches from main)
BUDGET = {
    "cargo-Linux-X64-linux-test": 2.4 * GB,
    "cargo-Linux-X64-android": 0.5 * GB,
    "cargo-Windows-X64-platforms": 1.4 * GB,
    "cargo-macOS-ARM64-platforms": 1.6 * GB,
    "cargo-macOS-X64-platforms": 1.4 * GB,
    "v0-rust-storage-feedback": 0.7 * GB,
    "nix-crates": 0.6 * GB,
    "nix-maven": 0.25 * GB,
    "shapes": 0.3 * GB,
}
ROOM = 9.2 * GB
# storage.yml's own cache (Swatinem/rust-cache), kept like the others
STORAGE = "v0-rust-storage-feedback-"
# the program that draws a STEP file (app.yml, linux)
SHAPES = "shapes-"
# kept.yml's, and passed.yml's
NIX = ("nix-crates-", "nix-kept-", "nix-maven-", "nix-passed-")


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def packages():
    """Cargo.lock's packages: the outside ones as they stand, and our own's names"""
    with open("Cargo.lock", encoding="utf-8") as f:
        every = f.read().split("[[package]]")[1:]
    outside = [p for p in every if "\nsource = " in p]
    return outside, {re.search(r'^name = "(.+)"', p, re.M)[1] for p in every if p not in outside}


def lock():
    """A line about our own crates changes no outside one: a merge that adds
    one of ours to another made main build all 900 crates again"""
    with open("Cargo.toml", encoding="utf-8") as f:
        tables = re.split(r"(?m)^(?=\[)", f.read())
    built = [t for t in tables if re.match(r"\[+(profile|patch|replace)\b", t)]
    cargo = subprocess.run(["cargo", "-V"], capture_output=True, text=True, check=True).stdout
    return hashlib.sha256(json.dumps([packages()[0], built, cargo]).encode()).hexdigest()[:16]


def own_afresh(target):
    """Main, over a build by other Cargo files: our own crates go from it, so
    what those built and these do not is not saved for good"""
    path, now = os.path.join(target, OWN), hashlib.sha256()
    for name in ("Cargo.lock", "Cargo.toml"):
        with open(name, "rb") as f:
            now.update(f.read())
    was = ""
    if os.path.isfile(path):
        with open(path) as f:
            was = f.read()
    if was != now.hexdigest():
        ours, gone = packages()[1], 0
        for root, dirs, _ in os.walk(target):
            # cargo's layout: <profile>/build/<crate>/<hash>
            if os.path.basename(root) == "build":
                gone += sum(drop(os.path.join(root, d)) for d in dirs if d in ours)
                dirs.clear()
        print(f"cache: our own crates are built afresh, {gone} files of theirs left out", file=sys.stderr)
    with open(path, "w") as f:
        f.write(now.hexdigest())


def said(matched, primary, prefix):
    """How much of the restored key is this run's own"""
    if not matched:
        return "miss"
    if matched == primary:
        return "hit, this very commit's"
    if prefix and matched.startswith(prefix):
        return "hit, this lock file's"
    return "hit, an older lock file's or toolchain's"


def contents():
    """Every tracked file and folder with what tells its content apart: a
    file's git hash, a folder's names (a build script may watch one)"""
    out, names = {}, {}
    for line in git("ls-files", "-s", "-z").stdout.split("\0"):
        if line:
            entry, path = line.split("\t", 1)
            out[path] = entry
            while path:
                up, name = os.path.split(path)
                names.setdefault(up or ".", set()).add(name)
                path = up
    return out | {d: " ".join(sorted(n)) for d, n in names.items()}


def mark(target):
    os.makedirs(target, exist_ok=True)
    with open(os.path.join(target, RESTORED), "w"):
        pass


def restore(target, matched, primary="", prefix=""):
    print(f"cache: {said(matched, primary, prefix)}{': ' + matched if matched else ''}", file=sys.stderr)
    # cargo never deletes what it no longer uses: what main saves on top of
    # another lock file's, toolchain's or profile's build would hold both,
    # and grow at every such change. Main starts those from nothing
    if matched and prefix and not matched.startswith(prefix) and os.environ.get("GITHUB_REF") == "refs/heads/main":
        print("cache: main builds afresh, so the cache it saves holds this build alone", file=sys.stderr)
        shutil.rmtree(target, ignore_errors=True)
        matched = ""
    elif not matched:
        print("::warning title=no cache::nothing restored for this job: everything is compiled "
              "(docs/design/ci.md, Caches from main)", flush=True)
    mark(target)
    if os.environ.get("GITHUB_REF") == "refs/heads/main":
        own_afresh(target)
    now, path, known = time.time_ns(), os.path.join(target, FILES), {}
    if matched and os.path.isfile(path):
        with open(path) as f:
            known = json.load(f)
    kept = {}
    itself = {"follow_symlinks": False} if os.utime in os.supports_follow_symlinks else {}
    for f, content in contents().items():
        was = known.get(f)
        kept[f] = was if was and was[0] == content else [content, now]
        try:
            os.utime(f, ns=(kept[f][1], kept[f][1]), **itself)
        except FileNotFoundError:
            pass
    with open(path, "w") as f:
        json.dump(kept, f)
    print(f"cache: {sum(at == now for _, at in kept.values())} of {len(kept)} files and folders new to it", file=sys.stderr)


def compiled(target):
    """The crates cargo ran the compiler for since the restore marked the
    target: cargo touches a unit's invoked.timestamp each time it builds it"""
    since = os.stat(os.path.join(target, RESTORED)).st_mtime_ns
    units = []
    for root, dirs, names in os.walk(target):
        if "invoked.timestamp" in names and os.stat(os.path.join(root, "invoked.timestamp")).st_mtime_ns > since:
            parent = os.path.dirname(root)
            # cargo's layout: build/<crate>/<hash>/fingerprint; before 1.100,
            # .fingerprint/<crate>-<hash>
            if os.path.basename(root) == "fingerprint":
                units.append(os.path.basename(os.path.dirname(parent)))
            elif os.path.basename(parent) == ".fingerprint":
                units.append(os.path.basename(root).rsplit("-", 1)[0])
    return units


def report(target):
    if not os.path.isfile(os.path.join(target, RESTORED)):
        return
    units = compiled(target)
    print(f"cache: compiled {len(set(units))} crates ({len(units)} builds of them)", file=sys.stderr)


def drop(path):
    """A folder and all in it gone; how many files it held"""
    n = sum(len(files) for _, _, files in os.walk(path))
    shutil.rmtree(path, ignore_errors=True)
    return n


def linked_test(unit):
    """Whether a unit's folder (cargo's build/<crate>/<hash>) holds a test's
    executable; what clippy leaves of a test is a few bytes, and stays"""
    out = os.path.join(unit, "out")
    return os.path.isdir(out) and any(f.startswith("test-") for f in os.listdir(os.path.join(unit, "fingerprint"))) \
        and any(os.path.getsize(os.path.join(out, f)) > 100_000 for f in os.listdir(out))


def prune(target):
    gone = 0
    for root, dirs, _ in os.walk(target):
        if "fingerprint" in dirs and linked_test(root):
            gone += drop(os.path.join(root, "out"))
            dirs.clear()
        # incremental state (CI builds none, a hand's run may), and the
        # packages a bundle made (target/<profile>/bundle): uploaded already
        for unread in ("incremental", "bundle"):
            if unread in dirs and (unread == "incremental" or os.path.dirname(os.path.normpath(root)) == os.path.normpath(target)):
                gone += drop(os.path.join(root, unread))
                dirs.remove(unread)
    print(f"cache: {gone} files left out", file=sys.stderr)


def api(method, path):
    req = urllib.request.Request(f"https://api.github.com/repos/{os.environ['GITHUB_REPOSITORY']}{path}", method=method)
    req.add_header("Authorization", f"Bearer {os.environ['GH_TOKEN']}")
    req.add_header("Accept", "application/vnd.github+json")
    with urllib.request.urlopen(req, timeout=60) as r:
        body = r.read()
    return json.loads(body) if body else None


def family(key):
    # cargo-<os>-<arch>-<job>-<rustc>-<lock>-<sha>: all but the last three
    return key.rsplit("-", 3)[0]


def stale(caches):
    """The keys to delete: older caches of a cargo family, and every cache
    no workflow writes any more (rust-cache's, magic-nix-cache's store paths,
    Mac caches from before they named their image)"""
    newest = {}
    for c in caches:
        k = c["key"]
        if k.startswith("cargo-"):
            f = family(k)
            if f not in newest or c["created_at"] > newest[f]["created_at"]:
                newest[f] = c
    storage = max((c for c in caches if c["key"].startswith(STORAGE)), key=lambda c: c["created_at"], default=None)
    nix = {f: max((c for c in caches if c["key"].startswith(f)), key=lambda c: c["created_at"], default=None) for f in NIX}
    debs = max((c for c in caches if c["key"].startswith("apt-")), key=lambda c: c["created_at"], default=None)
    shapes = max((c for c in caches if c["key"].startswith(SHAPES)), key=lambda c: c["created_at"], default=None)
    out = []
    for c in caches:
        k = c["key"]
        # a Mac's caches name its image (cargo-macOS26-...) since 2026-12-22;
        # the ones before it (cargo-macOS-...) no workflow writes or reads
        if k.startswith("cargo-macOS-"):
            out.append(c)
        # the packages' caches: no job restores them
        elif k.startswith("cargo-") and ("-bundle-" in k or newest[family(k)] is not c):
            out.append(c)
        elif k.startswith("apt-"):
            if c is not debs:
                out.append(c)
        elif k.startswith(SHAPES):
            if c is not shapes:
                out.append(c)
        elif k.startswith(STORAGE):
            if c is not storage:
                out.append(c)
        elif k.startswith(NIX):
            if c not in nix.values():
                out.append(c)
        elif k.startswith(("v0-rust-", "elan-")) or k.endswith(".narinfo") or ".nar" in k or k.startswith("determinatesystem-"):
            out.append(c)
    return out


def line_of(key):
    """The BUDGET line a cache belongs to (a Mac's names its image too)"""
    if key.startswith(STORAGE):
        return STORAGE[:-1]
    if key.startswith("nix-crates-"):
        return "nix-crates"
    if key.startswith(SHAPES):
        return "shapes"
    return re.sub(r"^cargo-macOS\d*-", "cargo-macOS-", family(key)) if key.startswith("cargo-") else key


def over(kept):
    """What to warn of, from the caches kept: a line over its budget, or all
    of them together over the room there is"""
    out = []
    for c in kept:
        line, size = line_of(c["key"]), c.get("size_in_bytes", 0)
        if line in BUDGET and size > BUDGET[line]:
            out.append(f"{c['key']} is {size / GB:.2f} GB, over {line}'s {BUDGET[line] / GB:.1f} GB")
    total = sum(c.get("size_in_bytes", 0) for c in kept)
    if total > ROOM:
        out.append(f"the caches kept are {total / GB:.2f} GB, over {ROOM / GB:.0f} GB of GitHub's 10: "
                   "entries will be dropped")
    return out


def tidy():
    caches, page = [], 1
    while True:
        got = api("GET", f"/actions/caches?per_page=100&page={page}")["actions_caches"]
        caches += got
        if len(got) < 100:
            break
        page += 1
    doomed = stale(caches)
    for c in doomed[:LIMIT]:
        try:
            api("DELETE", f"/actions/caches/{c['id']}")
        except urllib.error.HTTPError as e:
            # another run of main's, the Mac's or a merge's, was sooner
            if e.code != 404:
                raise
    gone = {c["id"] for c in doomed}
    for w in over([c for c in caches if c["id"] not in gone]):
        print(f"::warning title=cache budget::{w}", flush=True)
    left = len(doomed) - min(len(doomed), LIMIT)
    print(f"cache: {len(caches)} caches, {min(len(doomed), LIMIT)} deleted, {left} left for the next run", file=sys.stderr)


def main():
    cmd = sys.argv[1]
    if cmd == "lock":
        print(lock())
    elif cmd == "restore":
        restore(sys.argv[2], *sys.argv[3:6])
    elif cmd == "report":
        report(sys.argv[2])
    elif cmd == "prune":
        prune(sys.argv[2])
    elif cmd == "tidy":
        tidy()
    else:
        sys.exit(f"cache.py: no command {cmd}")


if __name__ == "__main__":
    main()
