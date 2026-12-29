#!/usr/bin/env python3
"""Whether this branch is ready to be sent: the faults that turn a group red and
that a computer finds in minutes. Only what the changes since main touch is
looked at; the walk, the VM tests and each crate's own tests stay the author's
and CI's. The scripts' tests, the pages' rules among them, run a second time on
this branch joined with the tip that is to land next.
  python3 .github/ready.py
Red: exits 1 and shows what each red check said. Tests: .github/tests/test_ready.py"""
import importlib.util
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import changes
import units

spec = importlib.util.spec_from_file_location("windows_lint", Path(__file__).with_name("windows-lint.py"))
windows = importlib.util.module_from_spec(spec)
spec.loader.exec_module(windows)

ANDROID = "aarch64-linux-android"
APP = changes.DIRS["commonty-app"]
BROWSERS = ("chromium", "chromium-browser", "google-chrome", "/opt/pw-browsers/chromium")


def android(tmp, files=()):
    """app.yml's own lint for Android, and the crates changed that the app is
    built on there; no C is looked at, as in windows-lint.py"""
    job = Path(units.ROOT, ".github/workflows/app.yml").read_text()
    lint = re.search(r"cargo (clippy [^\n]*--target aarch64-linux-android(?:[^\n]*\\\n)+[^\n]*) -- \$DENY", job)[1]
    env = {f"{tool}_{ANDROID.replace('-', '_')}": str(Path(__file__).with_name("windows-cc.sh")) for tool in ("CC", "CXX", "AR")}
    env |= {"WRY_ANDROID_PACKAGE": "org.commonty.app", "TAURI_ANDROID_PACKAGE_UNESCAPED": "org.commonty.app", "WRY_ANDROID_LIBRARY": "commonty_app",
            "WRY_ANDROID_KOTLIN_FILES_OUT_DIR": f"{tmp}/kotlin", "TAURI_ANDROID_PROJECT_PATH": f"{tmp}/project", "CARGO_PROFILE_DEV_DEBUG": "0",
            "OPUS_LIB_DIR": str(units.ROOT)}
    lint = lint.replace("\\\n", " ").split()
    names = windows.touched(files)
    more = sorted(set(names) & windows.built(["commonty-app"], ANDROID) - set(lint)) if names else []
    return ["cargo", *lint, *(a for n in more for a in ("-p", n)), "--", "-D", "warnings"], env


def checks(files, tmp="/tmp"):
    """What these files ask for: (name, command, environment), cargo's apart, as
    they wait for each other"""
    any_of = lambda *ends: any(f.endswith(ends) for f in files)
    python = [sys.executable, "-B"]
    tests = [("the scripts' tests", [*python, "-m", "unittest", "discover", "-s", ".github/tests"], {})]
    tests += [(f"the tests of .github/{d}", [*python, "-m", "unittest", "discover", "-s", f".github/{d}"], {})
              for d in ("release", "runner", "storage") if changes.needs(files, [f".github/{d}"])]
    beside = tests + [("api.txt", [*python, ".github/api.py", "--check"], {})]
    if any_of("Cargo.toml", "Cargo.lock", "Cargo.nix", "flake.lock"):
        beside.append(("Cargo.nix", ["nix", "--extra-experimental-features", "nix-command flakes", "build", "-L", "--no-link",
                                     f".#checks.{platform.machine()}-linux.cargo-nix"], {}))
    if changes.needs(files, ["app/web", "tests/window/widths.mjs"]):
        beside.append(("the pages' tests", ["bash", "-c", "cd app/web && find . -name '*.test.mjs' -print0 | xargs -0 node --test"], {}))
        # a settings page that asks what the check's made-up app does not know
        # turned a group red four times. Without a browser here CI alone says it
        if browser := next((b for b in map(shutil.which, BROWSERS) if b), None):
            beside.append(("every app's settings", ["node", "tests/window/widths.mjs", "app/web", browser, "--quick"], {}))
    cargo = []
    rust = [f for f in files if f.endswith((".rs", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml"))]
    if names := windows.touched(files):
        # as app.yml's job linux and storage.yml ask it
        cargo.append(("Linux' lint", ["cargo", "clippy", "--keep-going", *(a for n in names for a in ("-p", n)), "--all-targets", "--", "-D", "warnings"],
                      {"CARGO_PROFILE_DEV_DEBUG": "0"}))
    if changes.needs(files, ["app/web"]) or changes.needs(rust, changes.JOBS["app"]["android"]):
        cargo.append(("a locked app's calls (doortest.rs)", ["cargo", "test", "-p", "commonty-app", "--lib", "doortest"],
                      {"CARGO_PROFILE_TEST_OPT_LEVEL": "0"}))  # a table is compared, nothing runs long
    if windows.crates(files):
        cargo.append(("Windows' lint", [*python, ".github/windows-lint.py"], {}))
    if changes.needs(rust, changes.JOBS["app"]["android"]):
        cargo.append(("Android's lint", *android(tmp, files)))
    return beside, cargo


def other_rust(root):
    """What is wrong with the Rust here: another version's clippy asks other
    things than GitHub's"""
    named = re.search(r'(?m)^channel = "(.+)"$', Path(root, "rust-toolchain.toml").read_text())[1]
    here = subprocess.run(["rustc", "-V"], cwd=root, check=True, capture_output=True, text=True).stdout.split()[1]
    return None if here == named else f"rustc here is {here}, the repository's is {named} (rust-toolchain.toml): with rustup it comes by itself, else install it"


def own_target(root, asked, worktrees):
    """The folder to build in, and what is wrong with it. Cargo tells two
    worktrees' crates apart by time alone: in a shared folder it takes the
    other's build for this one's, and a red or a green is then of another
    branch. So only this worktree's own counts, whatever is set"""
    root, asked = Path(root).resolve(), Path(asked).resolve()
    if not asked.is_relative_to(root):
        asked = root / "target"
    # what it was built from, as far as cargo wrote it down
    said = " ".join(f.read_text(errors="replace") for f in asked.glob("*/*.d")).replace(f"{root}/", "")
    others = [w for w in worktrees if Path(w).resolve() != root and re.search(rf"(?<!\S){re.escape(w)}/(?!\.git/)", said)]
    return asked, f"{asked} holds a build of {others[0]}: delete it and run this again" if others else None


def tip(git):
    """The branch where what lands next is joined, and its commit: the newest handoff/tip-<n>; none, or one that is in here: None"""
    for line in git("ls-remote", "--sort=-v:refname", "origin", "refs/heads/handoff/tip-*").splitlines()[:1]:
        sha, name = line.split("\t")
        git("fetch", "-q", "--no-tags", "--no-write-fetch-head", "origin", sha)
        return (name.removeprefix("refs/heads/"), sha) if git("rev-list", "--count", f"HEAD..{sha}") != "0" else None


def joined(git, sha, to):
    """This branch and that commit merged, in a folder of its own; or the files they do not merge in.
    What each may do alone can be too much together: a page's rule counts what
    is there, and two changes that each kept to its number went over it (2026-12-29)"""
    said = subprocess.run(["git", "merge-tree", "--write-tree", "--name-only", "--no-messages", "HEAD", sha], cwd=units.ROOT, capture_output=True, text=True)
    if not said.stdout:
        raise SystemExit(f"git merge-tree: {said.stderr.strip()}")
    tree, *files = said.stdout.splitlines()
    if said.returncode:
        return files or ["(git names no file)"]
    commit = git("-c", "user.name=ready.py", "-c", "user.email=ready@localhost", "commit-tree", tree, "-p", "HEAD", "-p", sha, "-m", "Joined to be tried")
    git("worktree", "add", "-q", "--detach", to, commit)
    return []


def scripts(root):
    """Every one of the scripts' tests but this script's own, in two lines side by side, the pages' rules by themselves"""
    found = sorted(p.stem for p in Path(root, ".github/tests").glob("test_*.py"))
    pages = [t for t in found if t == "test_web"]
    return [pages, [t for t in found if t not in (*pages, "test_ready")]]


def run(name, command, env, red, cwd=units.ROOT):
    began = time.monotonic()
    try:
        r = subprocess.run(command, cwd=cwd, env=os.environ | env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        said, ok = r.stdout, r.returncode == 0
    except OSError as e:
        said, ok = f"not checked: {e}", False
    print(f"{'ok ' if ok else 'RED'} {name} ({time.monotonic() - began:.0f} s)", flush=True)
    if not ok:
        red.append((name, said))


def main():
    git = lambda *a: subprocess.run(["git", *a], cwd=units.ROOT, check=True, capture_output=True, text=True).stdout.strip()
    git("fetch", "-q", "--no-tags", "origin", "+refs/heads/main:refs/remotes/origin/main")
    if left := git("status", "--porcelain"):
        print(f"commit first, a head is what is sent:\n{left}")
        return 1
    if behind := int(git("rev-list", "--count", "HEAD..origin/main")):
        print(f"main has {behind} commits this branch does not: merge it first, or they are not tried together")
    os.environ.pop("RUSTUP_TOOLCHAIN", None)  # it would go before rust-toolchain.toml
    if wrong := other_rust(units.ROOT):
        print(wrong)
        return 1
    asked = json.loads(subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=units.ROOT, check=True, capture_output=True, text=True).stdout)["target_directory"]
    worktrees = [line.removeprefix("worktree ") for line in git("worktree", "list", "--porcelain").splitlines() if line.startswith("worktree ")]
    target, wrong = own_target(units.ROOT, asked, worktrees)
    if wrong:
        print(wrong)
        return 1
    if str(target) != asked:
        print(f"building in {target}, not in {asked}, which other worktrees may share (the first time takes long)", flush=True)
    os.environ["CARGO_TARGET_DIR"] = str(target)
    red = []
    with tempfile.TemporaryDirectory() as tmp:
        for d in ("kotlin", "project/app"):
            os.makedirs(f"{tmp}/{d}")
        subprocess.run(["rustup", "target", "add", ANDROID], stderr=subprocess.DEVNULL, check=False)
        beside, cargo = checks(windows.changed(), tmp)
        threads = [threading.Thread(target=run, args=(*c, red)) for c in beside]
        both, name, sha = f"{tmp}/joined", *(tip(git) or (None, None))
        if name and (apart := joined(git, sha, both)):
            print(f"not tried together with {name} ({sha[:9]}): they do not merge, in {', '.join(apart)}", flush=True)
        elif name:
            for what, some in zip(("the pages' rules", "the scripts' other tests"), scripts(both)):
                threads.append(threading.Thread(target=run, args=(f"{what}, joined with {name} ({sha[:9]})", [sys.executable, "-B", "-m", "unittest", *some], {}, red, f"{both}/.github/tests")))
        threads.append(threading.Thread(target=lambda: [run(*c, red) for c in cargo]))
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        if os.path.isdir(both):
            git("worktree", "remove", "--force", both)
    for name, said in red:
        print(f"\n=== {name}\n" + "\n".join(said.splitlines()[-40:]))
    print(f"\n{'not ready' if red else 'ready'}: {git('rev-parse', 'HEAD')}")
    return 1 if red else 0


if __name__ == "__main__":
    sys.exit(main())
