#!/usr/bin/env python3
# The flake's checks that are no VM test, each a derivation: one that passed,
# in a run whose changes are on main, is not built again (docs/design/ci.md,
# The flake's checks).
#   nixchecks.py build <record> <list>   builds what the record does not name;
#                          all green, writes what it built (os.yml, checks)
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
merge-queue public-facts fleet-keys storage-alone power-report icon-lines docs-links no-addresses scripts cookies
image-builds-say firmware early-boot worker git-site ui-crawl git-ui photos-video app-errors long-lists app-states arm storage-config
mail-config buckets-config games-guest ci-images cargo-nix shipped-features logo vm-builds monty-ui monty-corner
tree-window docs-window
photos-window previews-window tips-window editor-window kit-picker projects ai monty-window monty-w9-ui ci-windows-lean-capability
accounts-worker buckets control-worker control-way-back storage-released
""".split()
# the long evaluations, a process each beside the others' one: Nix uses one
# core. Those that evaluate the same things stay together
APART = ["ci-images"], ["vm-builds", "shipped-features", "storage-config", "mail-config", "buckets-config", "ci-windows-lean-capability"]
# how many names a record keeps, the newest, and how many runs it is made from
KEEP, RUNS = 4000, 40
# what decides whether a run's list is true: as on main, or the list counts for
# nothing. Of this file all but which checks there are: a run says only what it built
DECIDES = [".github/workflows/os.yml", ".github/actions/nix-crates"]
SELF = ".github/nixchecks.py"
DRV = re.compile(r"/nix/store/[0-9a-z]{32}-[\w.+-]+\.drv", re.ASCII)


def evaluated():
    """name -> its derivation; None when one does not evaluate"""
    running = []
    for part in [*APART, [n for n in CHECKS if not any(n in part for part in APART)]]:
        ask = "cs: builtins.mapAttrs (n: _: { drv = cs.${n}.drvPath; }) { " + " ".join(f"{n} = 0;" for n in part) + " }"
        running.append(subprocess.Popen(["nix", "eval", "--json", "--no-write-lock-file", f"{ROOT}#checks.x86_64-linux", "--apply", ask],
                                        stdout=subprocess.PIPE, text=True))
    said = [r.communicate()[0] for r in running]
    return None if any(r.returncode for r in running) else {n: drv for s in said for n, drv in json.loads(s).items()}


def names(path):
    try:
        return [d for d in pathlib.Path(path).read_text().split() if DRV.fullmatch(d)]
    except (OSError, UnicodeDecodeError):
        return []


def write(path, drvs):
    pathlib.Path(path).parent.mkdir(parents=True, exist_ok=True)
    pathlib.Path(path).write_text("".join(f"{d}\n" for d in drvs))


def left(found, passed):
    """What to build, as Nix takes it"""
    if found is None:
        return [f"{ROOT}#checks.x86_64-linux.{n}" for n in CHECKS]
    return [f"{found[n]['drv']}^*" for n in CHECKS if found[n]["drv"] not in passed]


def build(record, to):
    found = evaluated()
    todo = left(found, set(names(record)))
    print(f"{len(CHECKS) - len(todo)} of {len(CHECKS)} checks passed as they are; to build:", *(todo or ["none"]), sep="\n  ", flush=True)
    ended = subprocess.run(["nix", "build", "-L", "--no-link", "--keep-going", *todo]).returncode if todo else 0
    if ended == 0:
        # what this run built, never what a record told it
        write(to, [d.removesuffix("^*") for d in todo] if found else [])
    return ended


def git(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)


def rules(commit):
    """This file at a commit, without its list of checks"""
    return re.sub(r'(?m)^CHECKS = """[\w\s-]*"""', "", git("show", f"{commit}:{SELF}").stdout)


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
    return git("diff", "--quiet", sha, "HEAD", "--", *DECIDES).returncode == 0 and rules(sha) == rules("HEAD") != ""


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
            got = subprocess.run(["gh", "run", "download", str(run["id"]), "-R", repo, "-n", "nix-passed", "-D", d], capture_output=True)
            new = names(f"{d}/passed") if got.returncode == 0 else []
        # no honest list is longer
        new = [n for n in new if n not in passed] if len(new) <= len(CHECKS) else []
        print(f"run {run['id']} of {run['head_sha']}: {len(new)} new", flush=True)
        passed += new
    write(to, passed[-KEEP:])


if __name__ == "__main__":
    sys.exit({"build": build, "record": record}[sys.argv[1]](*sys.argv[2:]))
