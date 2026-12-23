#!/usr/bin/env python3
# Writes core/features/Cargo.toml: a crate that asks, of every outside crate
# the app's builds compile, for all the features any crate of the workspace
# turns on (docs/design/ci.md, One set of features). CI's app jobs select it
# (-p commonty-features) beside what they build, so cargo makes each outside
# crate once, the same way, whichever crates a job or a new app brings, and
# main's cache serves it. Nothing depends on it: no release, box or Worker
# build has it.
#   features.py            write it
#   features.py --check    fail when it is not what the workspace gives
# Tests: .github/tests/test_features.py
import json
import os
import re
import subprocess
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
FILE = "core/features/Cargo.toml"
ME = "commonty-features"
# what app.yml's jobs build for: (cfg of the manifest's section, triples)
PLATFORMS = [
    ('cfg(target_os = "linux")', ["x86_64-unknown-linux-gnu"]),
    ('cfg(target_os = "windows")', ["x86_64-pc-windows-msvc"]),
    ('cfg(target_os = "macos")', ["aarch64-apple-darwin", "x86_64-apple-darwin"]),
    ('cfg(target_os = "android")', ["aarch64-linux-android"]),
]
HEAD = """# Written by .github/features.py; do not edit (docs/design/ci.md, One set of
# features). Run it again when a dependency changes.
[package]
name = "commonty-features"
version = "0.0.0"
edition = "2021"
publish = false
"""


def chosen():
    """The packages app-build.sh names"""
    with open(os.path.join(ROOT, ".github/app-build.sh")) as f:
        script = f.read().replace("\\\n", " ")
    return set(" ".join(re.findall(r"for u in (.*?); do", script) + re.findall(r"p\+=\(-p (commonty[\w-]*)\)", script)).split()) - {ME}


def cargo(*args):
    return subprocess.check_output(["cargo", *args, "--locked"], cwd=ROOT, text=True)


def metadata(triple):
    return json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", triple))


def tree(triple, *which):
    """{(name, version): features} of what the chosen packages build for a
    platform: no dev-dependencies, so nothing only a test asks for"""
    out = {}
    for line in cargo("tree", *which, "--target", triple, "-e", "normal,build", "--prefix", "none", "-f", "{p}|{f}").splitlines():
        if "|" in line:
            package, features = line.split("|", 1)
            name, version = package.split()[:2]
            out.setdefault((name, version.removeprefix("v")), set()).update(f for f in features.removesuffix(" (*)").split(",") if f)
    return out


def sides(meta, wanted):
    """{package id: {"dependencies", "build-dependencies"}} of the wanted
    packages: compiled for the target, or for the machine building"""
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    macro = {i for i, p in packages.items() if any("proc-macro" in t["kind"] for t in p["targets"])}
    stack = [(i, "dependencies") for i in meta["workspace_members"] if packages[i]["name"] in wanted]
    seen = {}
    while stack:
        i, side = stack.pop()
        if side in seen.setdefault(i, set()):
            continue
        seen[i].add(side)
        for dep in nodes[i]["deps"]:
            found = packages[dep["pkg"]]
            if found["name"] == ME or (found["name"], found["version"]) not in wanted[None]:
                continue
            for kind in dep["dep_kinds"]:
                if kind["kind"] != "dev":
                    host = side == "build-dependencies" or kind["kind"] == "build" or dep["pkg"] in macro
                    stack.append((dep["pkg"], "build-dependencies" if host else "dependencies"))
    return seen


def compatible(version):
    """The requirement that keeps to one of the lock's versions and takes its updates"""
    parts = version.split("+")[0].split(".")
    if parts[0] != "0":
        return parts[0]
    return f"0.{parts[1]}" if parts[1] != "0" else ".".join(parts)


def lines(triple):
    """{section: {key: dependency line}} for one platform"""
    meta = metadata(triple)
    members = {p["name"] for p in meta["packages"] if p["id"] in set(meta["workspace_members"])}
    app = sorted(n for n in members - {ME} if n.startswith(("commonty-app", "commonty-passwords")) or n in chosen())
    built = tree(triple, *(a for n in app for a in ("-p", n)))
    everyone = tree(triple, "--workspace", "--exclude", ME)
    packages = {p["id"]: p for p in meta["packages"]}
    out = {"dependencies": {}, "build-dependencies": {}}
    for i, where in sides(meta, {**{n: True for n in app}, None: set(built)}).items():
        p = packages[i]
        if not (p["source"] or "").startswith("registry+"):
            continue
        features = everyone.get((p["name"], p["version"]), set())
        want = compatible(p["version"])
        key = f"{p['name']}-{re.sub(r'[^0-9A-Za-z]', '_', want)}"
        line = (f'{key} = {{ package = "{p["name"]}", version = "{want}", default-features = '
                f'{str("default" in features).lower()}, features = {json.dumps(sorted(features - {"default"}))} }}')
        for side in where:
            out[side][key] = line
    return out


def text(per_platform):
    """The manifest, from {cfg: {section: [lines]}}: what is the same for every
    platform once, the rest by platform"""
    parts = [HEAD]
    sides = ("dependencies", "build-dependencies")
    common = {side: set.intersection(*(set(s[side]) for s in per_platform.values())) for side in sides}
    for side in sides:
        if common[side]:
            parts.append(f"[{side}]\n" + "\n".join(sorted(common[side])) + "\n")
    for cfg, sections in per_platform.items():
        for side, deps in sections.items():
            deps = [d for d in deps if d not in common[side]]
            if deps:
                parts.append(f"[target.'{cfg}'.{side}]\n" + "\n".join(deps) + "\n")
    return "\n".join(parts)


def made():
    per = {}
    for cfg, triples in PLATFORMS:
        sections = {"dependencies": set(), "build-dependencies": set()}
        for triple in triples:
            for side, deps in lines(triple).items():
                sections[side].update(deps.values())
        per[cfg] = {side: sorted(deps) for side, deps in sections.items()}
    return text(per)


def main():
    path = os.path.join(ROOT, FILE)
    check = sys.argv[1:] == ["--check"]
    # writing: the lock gets the crate's own list of dependencies (no version
    # moves, nothing fetched), and what that activates is read again
    for _ in range(3):
        if not check:
            subprocess.check_call(["cargo", "metadata", "--offline", "--format-version", "1"], cwd=ROOT, stdout=subprocess.DEVNULL)
        new = made()
        old = open(path).read() if os.path.isfile(path) else ""
        if new == old:
            return
        if check:
            sys.exit(f"::error file={FILE}::{FILE} is stale: run python3 .github/features.py and commit it (and Cargo.lock)")
        with open(path, "w") as f:
            f.write(new)
        print(f"{FILE} written", file=sys.stderr)
    sys.exit(f"features.py: {FILE} does not settle")


if __name__ == "__main__":
    main()
