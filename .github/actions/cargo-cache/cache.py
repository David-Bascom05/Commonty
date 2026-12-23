#!/usr/bin/env python3
# The cargo caches' own steps (action.yml, docs/design/ci.md, Caches from main):
#   cache.py restore <target> <matched-key or "">
#       every tracked file's time set from the commit the restored cache was
#       built at: unchanged since then, older than its build; changed, now.
#       Nothing restored, or a commit this clone does not know: all now, so
#       our crates rebuild and only the dependencies come from the cache
#   cache.py prune <target>
#       before main saves: what is rebuilt anyway left out (incremental
#       state, executables), and the commit written beside it
#   cache.py tidy
#       main's caches: the newest of each job and system kept, older ones
#       and the caches no workflow writes any more deleted (GH_TOKEN with
#       actions: write; at most LIMIT deletions a run)
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import urllib.request

OLD = 1_000_000_000  # 2001-09-09: older than anything a cache holds
COMMIT = ".commonty-commit"
LIMIT = 600


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def restore(target, matched):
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
    print(f"cache: built at {base}; {len(changed)} files changed since", file=sys.stderr)


def executable(path):
    if os.name == "nt" or path.endswith((".exe", ".pdb")):
        return path.endswith((".exe", ".pdb"))
    try:
        st = os.stat(path)
    except FileNotFoundError:
        return False
    name = os.path.basename(path)
    return stat.S_ISREG(st.st_mode) and st.st_mode & 0o111 and "." not in name


def drop(path):
    """A folder and all in it gone; how many files it held"""
    n = sum(len(files) for _, _, files in os.walk(path))
    shutil.rmtree(path, ignore_errors=True)
    return n


def prune(target):
    gone = 0
    for root, dirs, names in os.walk(target):
        parts = os.path.relpath(root, target).split(os.sep)
        if "incremental" in dirs:
            gone += drop(os.path.join(root, "incremental"))
            dirs.remove("incremental")
        # the packages a bundle made (target/<profile>/bundle): uploaded, and
        # made again in seconds
        if len(parts) == 1 and parts[0] != "." and "bundle" in dirs:
            gone += drop(os.path.join(root, "bundle"))
            dirs.remove("bundle")
        # test and program executables in deps/ and the profile's folder,
        # never build scripts (build/), which cargo would run again
        if "build" in parts or ".fingerprint" in parts:
            continue
        if parts[-1] == "deps" or (len(parts) == 1 and parts[0] != "."):
            for n in names:
                p = os.path.join(root, n)
                if executable(p):
                    os.remove(p)
                    gone += 1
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
    out = []
    for c in caches:
        k = c["key"]
        # a Mac's caches name its image (cargo-macOS26-...) since 2026-12-22;
        # the ones before it (cargo-macOS-...) no workflow writes or reads
        if k.startswith("cargo-macOS-"):
            out.append(c)
        elif k.startswith("cargo-") and newest[family(k)] is not c:
            out.append(c)
        elif k.startswith("v0-rust-") or k.endswith(".narinfo") or ".nar" in k or k.startswith("determinatesystem-"):
            out.append(c)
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
    left = len(doomed) - min(len(doomed), LIMIT)
    print(f"cache: {len(caches)} caches, {min(len(doomed), LIMIT)} deleted, {left} left for the next run", file=sys.stderr)


def main():
    cmd = sys.argv[1]
    if cmd == "restore":
        restore(sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else "")
    elif cmd == "prune":
        prune(sys.argv[2])
    elif cmd == "tidy":
        tidy()
    else:
        sys.exit(f"cache.py: no command {cmd}")


if __name__ == "__main__":
    main()
