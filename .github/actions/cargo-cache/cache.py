#!/usr/bin/env python3
# The cargo caches' own steps (action.yml, docs/design/ci.md, Caches from main):
#   cache.py restore <target> <matched-key or "">
#       says whether it was a hit and how old, warns on a miss, and marks
#       the time, so report can count what was compiled after it. Then every tracked file's time set from the commit the restored cache was
#       built at: unchanged since then, older than its build; changed, now.
#       Nothing restored, or a commit this clone does not know: all now, so
#       our crates rebuild and only the dependencies come from the cache
#   cache.py report <target>
#       after the build: how many crates cargo compiled since the restore
#   cache.py prune <target>
#       before main saves: what no later run reads left out (incremental
#       state, packaged bundles, the tests' executables: a run tests what
#       changed, and links that again), and the commit written beside it
#   cache.py tidy
#       main's caches: the newest of each job and system kept, older ones
#       and the caches no workflow writes any more deleted (GH_TOKEN with
#       actions: write; at most LIMIT deletions a run)
import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request

OLD = 1_000_000_000  # 2001-09-09: older than anything a cache holds
COMMIT = ".commonty-commit"
LIMIT = 600
RESTORED = ".commonty-restored"
GB = 10**9
# GitHub keeps 10 GB of caches and drops the least recently used beyond
# that. What main saves, as GitHub stores it, by family (the key without the
# toolchain, lock file and commit): the test holds the sum under the limit
# with room to spare, and tidy warns when a cache outgrows its line
# (docs/design/ci.md, Caches from main)
BUDGET = {
    "cargo-Linux-X64-linux-test": 3.6 * GB,
    "cargo-Linux-X64-android": 0.5 * GB,
    "cargo-Windows-X64-platforms": 1.4 * GB,
    "cargo-macOS-ARM64-platforms": 1.4 * GB,
    "cargo-macOS-X64-platforms": 1.4 * GB,
    "v0-rust-storage-feedback": 0.7 * GB,
}
ROOM = 9 * GB
# storage.yml's own cache (Swatinem/rust-cache), kept like the others
STORAGE = "v0-rust-storage-feedback-"


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def said(matched, primary, prefix):
    """How much of the restored key is this run's own"""
    if not matched:
        return "miss"
    if matched == primary:
        return "hit, this very commit's"
    if prefix and matched.startswith(prefix):
        return "hit, this lock file's"
    return "hit, an older lock file's or toolchain's"


def age(base):
    r = git("show", "-s", "--format=%ct", "--end-of-options", base)
    if r.returncode:
        return "of unknown age"
    return f"{max(0, time.time() - int(r.stdout.strip())) / 3600:.1f} hours old"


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
        mark(target)
        return
    if not matched:
        print("::warning title=no cache::nothing restored for this job: everything is compiled "
              "(docs/design/ci.md, Caches from main)", flush=True)
    mark(target)
    files = [f for f in git("ls-files", "-z").stdout.split("\0") if f]
    base = None
    path = os.path.join(target, COMMIT)
    if matched and os.path.isfile(path):
        with open(path) as f:
            base = f.read().strip() or None
    # a commit's full name, nothing else, whatever the cache holds
    if base and not re.fullmatch(r"[0-9a-f]{40}", base):
        print("cache: what is beside the cache is not a commit, our crates rebuild", file=sys.stderr)
        base = None
    if base and git("cat-file", "-e", "--end-of-options", f"{base}^{{commit}}").returncode != 0:
        # a shallow clone: fetch the cache's commit, else rebuild ours
        if git("fetch", "-q", "--no-tags", "--depth=1", "--", "origin", base).returncode != 0:
            print(f"cache: commit {base} not found, our crates rebuild", file=sys.stderr)
            base = None
    if not base:
        print("cache: nothing of ours to reuse (no cache, or no commit beside it)", file=sys.stderr)
        return
    changed = set()
    r = git("diff", "--name-only", "-z", "--no-renames", "--end-of-options", base, "HEAD")
    if r.returncode != 0:
        print(f"cache: no diff from {base}, our crates rebuild", file=sys.stderr)
        return
    changed = {f for f in r.stdout.split("\0") if f}
    for f in files:
        if f in changed:
            continue
        try:
            os.utime(f, (OLD, OLD), follow_symlinks=False)
        except (FileNotFoundError, NotImplementedError):
            pass
    # the folders too: a build script watching one sees no change
    for d in sorted({os.path.dirname(f) for f in files if f not in changed and os.path.dirname(f)}):
        if not any(c == d or c.startswith(d + "/") for c in changed):
            try:
                os.utime(d, (OLD, OLD))
            except FileNotFoundError:
                pass
    print(f"cache: built at {base}, {age(base)}; {len(changed)} files changed since", file=sys.stderr)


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
    with open(os.path.join(target, COMMIT), "w") as f:
        f.write(os.environ.get("GITHUB_SHA", git("rev-parse", "HEAD").stdout.strip()) + "\n")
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
    debs = max((c for c in caches if c["key"].startswith("apt-")), key=lambda c: c["created_at"], default=None)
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
        elif k.startswith(STORAGE):
            if c is not storage:
                out.append(c)
        elif k.startswith(("v0-rust-", "elan-")) or k.endswith(".narinfo") or ".nar" in k or k.startswith("determinatesystem-"):
            out.append(c)
    return out


def line_of(key):
    """The BUDGET line a cache belongs to (a Mac's names its image too)"""
    if key.startswith(STORAGE):
        return STORAGE[:-1]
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
        api("DELETE", f"/actions/caches/{c['id']}")
    gone = {c["id"] for c in doomed}
    for w in over([c for c in caches if c["id"] not in gone]):
        print(f"::warning title=cache budget::{w}", flush=True)
    left = len(doomed) - min(len(doomed), LIMIT)
    print(f"cache: {len(caches)} caches, {min(len(doomed), LIMIT)} deleted, {left} left for the next run", file=sys.stderr)


def main():
    cmd = sys.argv[1]
    if cmd == "restore":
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
