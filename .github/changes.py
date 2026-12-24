#!/usr/bin/env python3
# Which jobs a change needs, for the workflows' "changes" job: writes
# name=true|false lines to $GITHUB_OUTPUT (or stdout). Everything runs when
# the range is unknown (tags, dispatch, a new or force-pushed branch) and on
# every push to main, whatever the range (docs/design/ci.md, Pull request
# checks of this repository). Tests: .github/tests/test_changes.py
#   changes.py <base-rev|""> <head-rev>
# With CHANGES_TREE=true (the merge queue's runs) the change is what differs
# between the two trees: a queue commit is built on an earlier one, not on main.
# The queue's run is the only run a pull request gets (docs/design/ci.md,
# Merge queue): nothing here assumes a run of the pull request's own.
import os
import re
import subprocess
import sys
import tomllib

import units

ROOT = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()

# what every job reads besides its own files
SHARED = [".github/changes.py", ".github/tests/test_changes.py", ".github/apt-update.sh", ".github/apt-install.sh", ".github/actions/apt",
          ".github/tests/test_apt.py", ".github/units.py", ".github/tests/test_units.py",
          ".github/api.py", ".github/tests/test_api.py", ".github/tests/test_build_scripts.py", ".github/actions/cargo-cache", ".github/tests/test_cache.py",
          ".github/actions/cargo-unify",
          ".github/macos", ".github/tests/test_macos.py", ".github/tests/test_web.py"]
RUST = ["Cargo.toml", "Cargo.lock"]


def load(path):
    with open(os.path.join(ROOT, path, "Cargo.toml"), "rb") as f:
        return tomllib.load(f)


def crates():
    ws = load(".")
    dirs = ws["workspace"]["members"]
    shared = {k: v for k, v in ws["workspace"].get("dependencies", {}).items() if isinstance(v, dict) and "path" in v}
    by_name, deps = {}, {}
    for d in dirs:
        t = load(d)
        name = t["package"]["name"]
        by_name[name] = d
        tables = [t.get(k, {}) for k in ("dependencies", "dev-dependencies", "build-dependencies")]
        for tgt in t.get("target", {}).values():
            tables += [tgt.get(k, {}) for k in ("dependencies", "dev-dependencies", "build-dependencies")]
        out = set()
        for table in tables:
            for key, spec in table.items():
                if not isinstance(spec, dict):
                    continue
                if "path" in spec:
                    out.add(os.path.normpath(os.path.join(d, spec["path"])))
                elif spec.get("workspace") and key in shared:
                    out.add(os.path.normpath(shared[key]["path"]))
        deps[d] = out
    return by_name, deps


def closure(names):
    by_name, deps = crates()
    seen, todo = set(), [by_name[n] for n in names]
    while todo:
        d = todo.pop()
        if d not in seen:
            seen.add(d)
            todo += deps.get(d, ())
    return sorted(seen)


# the crates app.yml builds and tests, and what they read from outside their
# own folders (include_str!, the web pages, the mail Worker the e2e test runs)
APP = closure(["commonty-app-core", "commonty-app-keystore", "commonty-app-authn", "commonty-agent",
               "commonty-app", "commonty", "commonty-git", "commonty-git-testing", "commonty-loopback"])
# the window's crate is built for Android too (app.yml, android), and its
# own folder: the web pages are embedded in it
ANDROID = closure(["commonty-app-keystore", "commonty-app-core", "commonty-app-authn", "commonty-app"])
# the crates storage.yml tests
STORAGE = closure(["commonty-storage-core", "commonty-storage", "commonty-storage-net", "commonty-network", "commonty-transport"])
# the Rust the Lean in proofs/code is extracted from (proofs/code/extract-*.sh)
EXTRACTED = ["core/storage/core", "core/accounts/core", "core/mail/core", "core/control",
             "core/updates/core", "core/ci/core"]

JOBS = {
    "app": SHARED + RUST + APP + ["app", "fleet/fleet.json", "workers/mail", ".github/workflows/app.yml",
                                  ".github/proven.py", ".github/test-run.py", ".github/tests/test_test_run.py"],
    "android": SHARED + RUST + ANDROID + ["app", ".github/workflows/app.yml", ".github/proven.py"],
    # what a pull request bundles the Linux app and installs it clean for:
    # the packages' own settings and the clean install's test
    "packaging": SHARED + ["app/tauri/tauri.conf.json", "app/tauri/Cargo.toml", "app/clean-linux-video.sh",
                           ".github/workflows/app.yml"],
    "storage": SHARED + RUST + STORAGE + [".github/storage", ".github/workflows/storage.yml"],
    "proofs_current": SHARED + EXTRACTED + ["proofs/code", ".github/workflows/proofs.yml"],
    "proofs_models": SHARED + ["proofs/model", ".github/workflows/proofs.yml"],
    "proofs_code": SHARED + ["proofs/code", "proofs/model", ".github/workflows/proofs.yml"],
    # what evaluating a box reads: every Nix file, the fleet, the os, the
    # lock files and the few files the os modules read while evaluating
    # Cargo.nix is what crate2nix makes from the manifests and the lock: a
    # dependency added without regenerating it breaks every Nix build; with
    # it, no box binary built with a feature for tests (core/rust.nix).
    # The same job checks the icons (tests/default.nix, logo): the logo, its
    # script and every folder that holds what the script makes
    "cargo_nix": SHARED + ["*Cargo.toml", "Cargo.lock", "Cargo.nix", "flake.lock", "tests/default.nix", "core/rust.nix",
                           ".github/workflows/os.yml", "app/logo", "app/tauri/icons", "app/android/app/src/main/res",
                           "app/web/kit", "os/installer", "workers/site", "workers/status"],
    "boxes": SHARED + ["*.nix", "*Cargo.toml", "fleet", "os", "flake.lock", "Cargo.lock",
                       "core/ci/images/pin.json", "core/ci/executor/src/lib.rs", ".github/full-image.py",
              ".github/workflows/os.yml"],
}

# Notes, never read by the app's builds or tests: no app job for them
DOCS = ["*.md"]
# The VM tests (vm.yml) read the whole flake: every file but the notes and the
# Lean proofs. A change to anything under .github runs every one of them: the
# workflows and scripts decide what runs (.github/vm-plan.py)
VM_UNREAD = DOCS + ["docs", "proofs"]
VM_READ = SHARED + [".github"]
APP_JOBS = ("app", "android", "packaging")

# Windows and the Macs ("platforms") run the app's cargo tests only; the walk
# and everything else of the window is Linux's. So a change that is the same
# bytes and the same behaviour on every system needs Linux alone:
# - the window's pages and the frames around them (one WebView per system,
#   but only Linux drives it), the walk's script
# - the walk's own Rust: it runs on Linux only and builds the same on every
#   desktop, unless a file of it has code for one of them (WALK)
# - data compiled in as it is (fleet.json) and the mail Worker the e2e test
#   runs under node
# - what only Linux or Android builds read (Nix packages, the Gradle project,
#   the clean install's test)
LINUX_ONLY = ["app/web", "app/isolation", "app/site", "app/check-native-ui.sh", "app/clean-linux-video.sh",
              "app/package.nix", "app/git-site.nix", "app/android", "app/android.nix", "app/.gitignore",
              "app/tauri/src/walk_layout.js", "fleet/fleet.json", "workers/mail"]
WALK = re.compile(r"^app/tauri/src/walk(_[a-z0-9_]+)?\.rs$")
# the native shell, the workspace's dependencies and this file's own rules
# always need every system
PLATFORM = SHARED + RUST + ["app/tauri", ".github/workflows/app.yml", ".github/proven.py"]

# code for one desktop system and not the others; Android's and "desktop"
# are the same on Linux, Windows and macOS
DESKTOP_CFG = re.compile(r"""\bcfg!?\s*\([^\n]*?(\bwindows\b|\bunix\b|target_os\s*=\s*"(linux|macos|windows|ios|freebsd)"
                         |\btarget_(family|vendor|env|arch|pointer_width|endian)\b)""", re.VERBOSE)
# Rust whose behaviour or build can differ between systems: code for one of
# them, the file system, paths, processes, the environment, sockets, clocks,
# line endings, foreign code. A file that says any of these, before or after
# the change, needs every system
SYSTEM = re.compile(r"""
    \bstd::(fs|path|env|process|os|net)\b | \btokio::(fs|process|net|signal)\b
  | \b(fs|path|env|process)::
  | \b(Path|PathBuf|OsStr|OsString|File|OpenOptions|DirEntry|Command|MAIN_SEPARATOR)\b
  | \b(tempfile|tempdir|TempDir|NamedTempFile|dirs|directories|home_dir)\b
  | \b(TcpStream|TcpListener|UdpSocket|UnixStream|UnixListener|UnixDatagram)\b
  | \b(SystemTime|Instant)\b
  | \b(env|option_env)!\s*\( | CARGO_MANIFEST_DIR
  | \bunsafe\b | \bextern\b | \#\[link | \b(libc|windows_sys|windows|objc2?|core_foundation|security_framework|keyring|nix)::
  | \\r | \\\\
""", re.VERBOSE)
# a changed line that declares what other crates use: one system's code in
# another crate may call it, and only that system's build would see it break
API = re.compile(r"^\s*(pub\b|impl\b|unsafe\s+impl\b|macro_rules!|#\[macro_export|#\[derive)")


# The parts whose own bug fixes the queue tests by the part alone
# (docs/design/ci.md, A change to one part). Whatever else links the part is
# tested by the complete run a release needs (.github/release/gate.py).
#   dirs     its crates; only their .rs files under src/ and tests/ count, not
#            the contract tests: a manifest, a build script, an api.txt or
#            anything else is a change to more than the part
#   units    also tested: the callers whose tests exercise the part
#   covered  tested by the part's own workflow, so not again by app.yml
#   vm       its VM tests and one whole box
#   checks   its flake checks, instead of every crate's (os.yml)
PARTS = {
    "storage": {
        "dirs": ["core/storage/core", "core/storage/store", "core/storage/net"],
        "units": ["commonty-app-device"],
        "covered": ["commonty-storage-core", "commonty-storage", "commonty-storage-net"],
        "vm": ["storage-boxes", "storage-retention", "storage-disks", "storage-protected", "storage-expiry",
               "storage-mixed", "storage-speed-net", "whole"],
        "checks": ["storage-released"],
    },
}


def part_of(files):
    """The part every changed file (notes apart) is the source or a test of,
    else None: in doubt, the change is not one part's"""
    code = [f for f in files or () if not needs([f], DOCS)]
    for name, part in PARTS.items():
        own = re.compile(rf"({'|'.join(part['dirs'])})/(src|tests/(?!contract))[^ ]*\.rs$")
        if code and all(own.match(f) for f in code):
            return name
    return None


def matches(f, p):
    if p.startswith("*"):
        return f.endswith(p[1:])
    return f == p or f.startswith(p.rstrip("/") + "/")


def needs(files, prefixes):
    return any(matches(f, p) for f in files for p in prefixes)


def crate_of(f, dirs):
    best = None
    for d in dirs:
        if matches(f, d) and (best is None or len(d) > len(best)):
            best = d
    return best


def has_system_code(d, read_tree):
    """A crate with code for one desktop system: a change anywhere in it may meet that code"""
    return any(DESKTOP_CFG.search(text) for text in read_tree(d))


def platform_reasons(files, read_head, read_base, changed_lines, read_tree, crate_dirs=None):
    """Why a change needs Windows and the Macs: [(file, reason)], empty when Linux is enough.
    read_head/read_base(file) -> text or None; changed_lines(file) -> the added
    and removed lines; read_tree(crate dir) -> the texts of its .rs files"""
    crate_dirs = APP if crate_dirs is None else crate_dirs
    reasons, system_crates = [], {}
    for f in files:
        if not needs([f], JOBS["app"]) or needs([f], DOCS):
            continue
        if WALK.match(f):
            hit = next((m for t in (read_head(f), read_base(f)) if t for m in [DESKTOP_CFG.search(t)] if m), None)
            if hit:
                reasons.append((f, f"the walk's code for one system ({hit.group(0).strip()})"))
            continue
        if needs([f], LINUX_ONLY):
            continue
        if needs([f], PLATFORM):
            reasons.append((f, "the native shell, the dependencies or the CI's own rules"))
            continue
        d = crate_of(f, crate_dirs)
        if d is None:
            reasons.append((f, "not known to be the same on every system"))
            continue
        name = os.path.basename(f)
        if name in ("Cargo.toml", "build.rs"):
            reasons.append((f, "the crate's build"))
            continue
        if not f.endswith(".rs"):
            reasons.append((f, "a file a crate may read, maybe with other line endings"))
            continue
        if d not in system_crates:
            system_crates[d] = has_system_code(d, read_tree)
        if system_crates[d]:
            reasons.append((f, f"{d} has code for one system"))
            continue
        hit = next((m for t in (read_head(f), read_base(f)) if t
                    for m in [DESKTOP_CFG.search(t) or SYSTEM.search(t)] if m), None)
        if hit:
            reasons.append((f, f"system-dependent code ({hit.group(0).strip()})"))
            continue
        api = next((line for line in changed_lines(f) if API.match(line)), None)
        if api is not None:
            reasons.append((f, f"changes what other crates use ({api.strip()[:60]})"))
    return reasons


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, cwd=ROOT)


def show(rev, f):
    r = git("show", f"{rev}:{f}")
    return r.stdout if r.returncode == 0 else None


def sep():
    return ".." if os.environ.get("CHANGES_TREE") == "true" else "..."


def diff_lines(base, head, f):
    r = git("diff", "-U0", "--no-renames", f"{base}{sep()}{head}", "--", f)
    return [line[1:] for line in r.stdout.splitlines()
            if line[:1] in "+-" and not line.startswith(("+++", "---"))]


def tree_texts(d):
    for root, dirs, names in os.walk(os.path.join(ROOT, d)):
        dirs[:] = [x for x in dirs if x != "target"]
        for n in names:
            if n.endswith(".rs"):
                with open(os.path.join(root, n), errors="replace") as fh:
                    yield fh.read()


def changed(base, head):
    if not base or set(base) == {"0"}:
        return None
    r = git("diff", "--name-only", "--no-renames", f"{base}{sep()}{head}")
    if r.returncode != 0:
        print(f"::warning::no diff for {base}{sep()}{head}, running everything: {r.stderr.strip()}", file=sys.stderr)
        return None
    return [line for line in r.stdout.splitlines() if line]


def main_push(env):
    """A run for main itself: a push, the daily run, or a dispatch on main (the merge
    queue's after it merged gives a base, and main still runs everything).
    Never a queue branch's run"""
    return env.get("GITHUB_EVENT_NAME") in ("push", "workflow_dispatch", "schedule") and env.get("GITHUB_REF") == "refs/heads/main"


def plan(files, reasons_of):
    """name -> bool for every output; files None runs everything"""
    out = {}
    for job, prefixes in JOBS.items():
        if files is None:
            out[job] = True
        else:
            read = [f for f in files if job not in APP_JOBS or not needs([f], DOCS)]
            out[job] = needs(read, prefixes)
    out["platforms"] = files is None or (out["app"] and bool(reasons_of(files)))
    # the flake's checks that no other workflow runs (os.yml, rust-checks)
    # build every crate and more: any file but notes and proofs
    out["rust_checks"] = files is None or any(
        needs([f], SHARED + [".github/workflows/os.yml"]) or not needs([f], VM_UNREAD + [".github"]) for f in files)
    out["vm"] = files is None or any(needs([f], VM_READ) or not needs([f], VM_UNREAD) for f in files)
    return out


# core/ci's crates that are also built for Windows (the Windows guest,
# core/ci/windows): os.yml checks them for x86_64-pc-windows-gnu
CI_WINDOWS = ["core/ci/executor", "core/ci/client", "core/ci/core", "core/ci/workflow"]


def ci_windows(files, deps):
    """Whether a change reaches those crates: one of them or what they depend
    on, the lock, the workspace's manifest, the toolchain or os.yml"""
    if files is None:
        return True
    seen, todo = set(), list(CI_WINDOWS)
    while todo:
        d = todo.pop()
        if d not in seen:
            seen.add(d)
            todo += deps.get(d, ())
    roots = ["Cargo.lock", "Cargo.toml", "rust-toolchain.toml", ".github/workflows/os.yml", ".github/changes.py"]
    return any(f in roots or any(f.startswith(d + "/") for d in seen) for f in files)


def main():
    base, head = sys.argv[1], sys.argv[2]
    files = None if main_push(os.environ) else changed(base, head)
    if main_push(os.environ):
        print("a run for main: everything runs", file=sys.stderr)
    reasons = []

    def reasons_of(fs):
        # the file before the change: at the merge base, or at the base itself
        # when the change is between two trees (the queue's)
        mb = base if sep() == ".." else (git("merge-base", base, head).stdout.strip() or base)
        reasons.extend(platform_reasons(
            fs, lambda f: show(head, f), lambda f: show(mb, f),
            lambda f: diff_lines(base, head, f), tree_texts))
        return reasons

    out = plan(files, reasons_of)
    # the units the change touches, and their dependents where it changed
    # their promises (units.py); a crate's own change now runs app.yml for
    # that crate's tests alone
    names, deps = units.graph()
    u = units.plan(files, names, deps)
    out["app"] = out["app"] or bool(u["units"]) or u["walk"]
    out["ci_windows"] = ci_windows(files, deps)
    part = part_of(files)
    p = PARTS.get(part, {})
    tested = sorted(set(u["units"]) | set(p.get("units", ())))
    if part:
        out["rust_checks"] = False
        # Android only for code that is Android's
        out["android"] = any("android" in t for f in files for t in (show(head, f), show(base, f)) if t)
    lines = [f"{k}={'true' if v else 'false'}" for k, v in out.items()]
    # what Windows and the Macs test: the app's crates and the loopback servers
    app_crates = sorted(names[d] for d in deps if d.startswith("app/") or d == "core/loopback")
    lines += [
        "units=" + " ".join(tested),
        # of one part's change: the app's crates it touches, not their callers;
        # empty: Windows and the Mac only build
        "app_units=" + " ".join(n for n in (u["touched"] if part else u["units"]) if n in app_crates),
        "part=" + (part or ""),
        "covered=" + " ".join(p.get("covered", ())),
        "vm_only=" + " ".join(p.get("vm", ())),
        "part_checks=" + " ".join(f".#checks.x86_64-linux.{c}" for c in p.get("checks", ())),
        # empty when the whole walk runs
        "sections=" + ("" if u["all"] or u.get("every_section") else ",".join(u["sections"])),
        f"walk={'true' if u['walk'] else 'false'}",
        # a run that tested less than everything proves nothing for the merge
        f"full={'true' if u['all'] or set(u['units']) == set(names.values()) else 'false'}",
        f"full_walk={'true' if u['all'] or u.get('every_section') else 'false'}",
    ]
    for k in ("touched", "promised"):
        print(f"{k}: {' '.join(u[k]) or '-'}", file=sys.stderr)
    print(f"{len(files) if files is not None else 'all'} files changed", file=sys.stderr)
    for f, why in reasons[:20]:
        print(f"platforms: {f}: {why}", file=sys.stderr)
    print("\n".join(lines), file=sys.stderr)
    path = os.environ.get("GITHUB_OUTPUT")
    if path:
        with open(path, "a") as fh:
            fh.write("\n".join(lines) + "\n")
    else:
        print("\n".join(lines))


if __name__ == "__main__":
    main()
