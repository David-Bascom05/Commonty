#!/usr/bin/env python3
# The flake's checks that are no VM test, each a derivation: one that passed,
# in a run whose changes are on main, is not built again (docs/design/ci.md,
# The flake's checks).
#   nixchecks.py build <record> <list> [part]   builds what the record does not
#                          name, of one part (PARTS) or of all; all green,
#                          writes what it built (os.yml, checks)
#   nixchecks.py record <record>         on main: adds the lists of merged runs (passed.yml)
# A derivation's name is a hash of all it is made from, so a record stays true
# whatever main does next. No record, or a check that does not evaluate: all
# are built.
# Tests: .github/tests/test_nixchecks.py
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
# test_checks_run.py holds the list complete. The last five: the Workers'
# WebAssembly, today's storage and control beside the released ones, and
# buckets against the real AWS, rclone, restic and Nix clients
CHECKS = """
widths-window
merge-queue public-facts fleet-keys storage-alone power-report icon-lines docs-links no-addresses scripts cookies
bar-end
image-builds-say firmware early-boot worker git-site ui-crawl git-ui photos-video app-errors long-lists app-states arm storage-config
mail-config ai-config buckets-config games-guest ci-images cargo-nix shipped-features logo vm-builds monty-ui monty-corner
tree-window docs-window
photos-window photos-everyday-window photos-words-window reading-window translate-window photos-compare-window photos-cover-window photos-room-window collage-window fonts-window fonts photos-dates-window photos-export-window photos-people-window search-window photos-live-window photos-looks-window photos-editor-phone-window tv-window previews-window tips-window editor-window extension-window kit-picker projects ai monty-window monty-w9-ui ci-windows-lean-capability
popups-window
accounts-worker buckets control-worker control-way-back storage-released
""".split()
# built side by side, each part on a machine of its own (os.yml): cold, one
# machine took an hour. Each of these builds our crates with features of its
# own, so they share next to nothing. What is not named is in "rest"
PARTS = {
    "workers": ["accounts-worker", "app-states", "buckets", "cargo-nix", "control-way-back", "control-worker", "projects"],
}
PARTS["rest"] = [n for n in CHECKS if n not in sum(PARTS.values(), [])]
# how many names a record keeps, the newest, and how many runs it is made from
KEEP, RUNS = 4000, 40
# what decides whether a run's list is true: as on main, or the list counts for nothing
DECIDES = [".github/workflows/os.yml", ".github/nixchecks.py", ".github/actions/nix-crates"]
DRV = re.compile(r"/nix/store/[0-9a-z]{32}-[\w.+-]+\.drv", re.ASCII)


def evaluated(checks):
    """name -> its derivation; None when one does not evaluate"""
    ask = "cs: builtins.mapAttrs (n: _: { drv = cs.${n}.drvPath; }) { " + " ".join(f"{n} = 0;" for n in checks) + " }"
    done = subprocess.run(["nix", "eval", "--json", "--no-write-lock-file", f"{ROOT}#checks.x86_64-linux", "--apply", ask],
                          stdout=subprocess.PIPE, text=True)
    return json.loads(done.stdout) if done.returncode == 0 else None


def names(path):
    try:
        return [d for d in pathlib.Path(path).read_text().split() if DRV.fullmatch(d)]
    except (OSError, UnicodeDecodeError):
        return []


def write(path, drvs):
    pathlib.Path(path).parent.mkdir(parents=True, exist_ok=True)
    pathlib.Path(path).write_text("".join(f"{d}\n" for d in drvs))


def left(checks, found, passed):
    """What to build, as Nix takes it"""
    if found is None:
        return [f"{ROOT}#checks.x86_64-linux.{n}" for n in checks]
    return [f"{found[n]['drv']}^*" for n in checks if found[n]["drv"] not in passed]


def build(record, to, part=""):
    checks = PARTS[part] if part else CHECKS
    found = evaluated(checks)
    todo = left(checks, found, set(names(record)))
    print(f"{len(checks) - len(todo)} of {len(checks)} checks passed as they are; to build:", *(todo or ["none"]), sep="\n  ", flush=True)
    ended = subprocess.run(["nix", "build", "-L", "--no-link", "--keep-going", *todo]).returncode if todo else 0
    if ended == 0:
        # what this run built, never what a record told it
        write(to, [d.removesuffix("^*") for d in todo] if found else [])
    return ended


def git(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)


def merged(sha):
    """Whether all a run's commit holds is on main: its commits, its merges as
    git makes them with nothing of their own, and what decides its list"""
    if git("cat-file", "-e", f"{sha}^{{commit}}").returncode:
        git("fetch", "-q", "--no-tags", "--filter=blob:none", "origin", sha)
    ahead = git("rev-list", "--parents", sha, "^HEAD")
    if ahead.returncode:
        return False
    for commit, *parents in map(str.split, ahead.stdout.splitlines()):
        plain = git("merge-tree", "--write-tree", *parents) if len(parents) == 2 else None
        if plain is None or plain.returncode or plain.stdout.strip() != git("rev-parse", f"{commit}^{{tree}}").stdout.strip():
            return False
    return git("diff", "--quiet", sha, "HEAD", "--", *DECIDES).returncode == 0


def counts(run):
    """A green run of os.yml, started by hand or by the queue in this repository: no pull request's, no fork's"""
    return (run["conclusion"] == "success" and run["event"] == "workflow_dispatch" and run["path"] == ".github/workflows/os.yml"
            and run["head_repository"] is not None and run["head_repository"]["id"] == run["repository"]["id"])


def record(to):
    repo, passed = os.environ["GITHUB_REPOSITORY"], names(to)
    # an answer GitHub does not give ends the job: the record stays as it was
    asked = subprocess.run(["gh", "api", f"repos/{repo}/actions/workflows/os.yml/runs?event=workflow_dispatch&status=success&per_page={RUNS}"],
                           check=True, stdout=subprocess.PIPE, text=True)
    for run in reversed(json.loads(asked.stdout)["workflow_runs"]):
        if not counts(run) or not merged(run["head_sha"]):
            continue
        with tempfile.TemporaryDirectory() as d:
            got = subprocess.run(["gh", "run", "download", str(run["id"]), "-R", repo, "-p", "nix-passed*", "-D", d], capture_output=True)
            # one list a part, each in a folder of its artifact's name
            new = [n for f in sorted(pathlib.Path(d).glob("*/passed")) for n in names(f)] if got.returncode == 0 else []
        # no honest list is longer
        new = [n for n in new if n not in passed] if len(new) <= len(CHECKS) else []
        print(f"run {run['id']} of {run['head_sha']}: {len(new)} new", flush=True)
        passed += new
    write(to, passed[-KEEP:])


if __name__ == "__main__":
    sys.exit({"build": build, "record": record}[sys.argv[1]](*sys.argv[2:]))
