#!/usr/bin/env python3
# Which jobs a change needs, for the workflows' "changes" job: writes
# name=true|false lines to $GITHUB_OUTPUT (or stdout). Everything runs when
# the range is unknown (tags, dispatch, a new or force-pushed branch).
#   changes.py <base-rev|""> <head-rev>
import os
import subprocess
import sys
import tomllib

ROOT = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()

# what every job reads besides its own files
SHARED = [".github/changes.py"]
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
               "commonty-app", "commonty", "commonty-git", "commonty-git-testing"])
ANDROID = closure(["commonty-app-keystore", "commonty-app-core", "commonty-app-authn"])
# the Rust the Lean in proofs/code is extracted from (proofs/code/extract-*.sh)
EXTRACTED = ["core/storage/core", "core/accounts/core", "core/mail/core", "core/control",
             "core/updates/core", "core/ci/core"]

JOBS = {
    "app": SHARED + RUST + APP + ["app", "fleet/fleet.json", "workers/mail", ".github/workflows/app.yml"],
    "android": SHARED + RUST + ANDROID + [".github/workflows/app.yml"],
    # what a pull request bundles the Linux app and installs it clean for:
    # the packages' own settings and the clean install's test
    "packaging": SHARED + ["app/tauri/tauri.conf.json", "app/tauri/Cargo.toml", "app/clean-linux-video.sh",
                           ".github/workflows/app.yml"],
    # the Files drive mounted for real on the runner's kernel (app.yml,
    # drive-mount): its layer, the core and storage under it
    "drive": SHARED + RUST + closure(["commonty-drive"]) + ["app/tauri/src/drive", "app/tauri/src/drive.rs",
                                                          "app/tauri/Cargo.toml", ".github/workflows/app.yml"],
    "proofs_current": SHARED + EXTRACTED + ["proofs/code", ".github/workflows/proofs.yml"],
    "proofs_models": SHARED + ["proofs/model", ".github/workflows/proofs.yml"],
    "proofs_code": SHARED + ["proofs/code", "proofs/model", ".github/workflows/proofs.yml"],
    # what evaluating a box reads: every Nix file, the fleet, the os, the
    # lock files and the few files the os modules read while evaluating
    "boxes": SHARED + ["*.nix", "*Cargo.toml", "fleet", "os", "flake.lock", "Cargo.lock",
                       "core/ci/images/pin.json", "core/ci/executor/src/lib.rs", ".github/workflows/os.yml"],
}


def changed(base, head):
    if not base or set(base) == {"0"}:
        return None
    r = subprocess.run(["git", "diff", "--name-only", "--no-renames", f"{base}...{head}"],
                       capture_output=True, text=True, cwd=ROOT)
    if r.returncode != 0:
        print(f"::warning::no diff for {base}...{head}, running everything: {r.stderr.strip()}", file=sys.stderr)
        return None
    return [line for line in r.stdout.splitlines() if line]


def matches(f, p):
    if p.startswith("*"):
        return f.endswith(p[1:])
    return f == p or f.startswith(p.rstrip("/") + "/")


def needs(files, prefixes):
    return any(matches(f, p) for f in files for p in prefixes)


def main():
    base, head = sys.argv[1], sys.argv[2]
    files = changed(base, head)
    lines = []
    for job, prefixes in JOBS.items():
        run = files is None or needs(files, prefixes)
        lines.append(f"{job}={'true' if run else 'false'}")
    print(f"{len(files) if files is not None else 'all'} files changed", file=sys.stderr)
    print("\n".join(lines), file=sys.stderr)
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a") as f:
            f.write("\n".join(lines) + "\n")
    else:
        print("\n".join(lines))


if __name__ == "__main__":
    main()
