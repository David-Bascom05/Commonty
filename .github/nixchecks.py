#!/usr/bin/env python3
# The flake's checks that are no VM test, each a derivation: one that passed,
# in a green run of this repository, merged or not, is not built again
# (docs/design/ci.md, The flake's checks).
#   nixchecks.py build <record> <list>   builds what the record does not name;
#                          all green, writes what it built (os.yml, checks)
#   nixchecks.py record <record>         adds the lists of the green runs (os.yml, passed.yml)
#   nixchecks.py tested                  whether a green run had main's very files
#   nixchecks.py missing <record>        on main: builds what no run has, and adds it (passed.yml)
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
import threading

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
# how many names a record keeps, the newest, and how many runs it is made from
KEEP, RUNS = 4000, 40
# what os.yml's checks job is made of: as on main, or the run's list counts for
# nothing. Not the scripts' own tests, which that job runs beside the building
DECIDES = [".github/workflows/os.yml", ".github/nixchecks.py", ".github/actions/nix-crates", ".github/no_live.py",
           ".github/changes.py", ".github/units.py", ".github/storage/coverage.py", ".github/release/gate.py"]
DRV = re.compile(r"/nix/store/[0-9a-z]{32}-[\w.+-]+\.drv", re.ASCII)


def evaluated():
    """name -> its derivation; None when one does not evaluate"""
    ask = "cs: builtins.mapAttrs (n: _: { drv = cs.${n}.drvPath; }) { " + " ".join(f"{n} = 0;" for n in CHECKS) + " }"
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


def same_rules(shas):
    """Those of the commits whose files this job is made of are main's"""
    # one commit deep on a runner whose clone is; never in a person's, whose history it would cut
    shallow = ["--depth=1"] if os.environ.get("GITHUB_ACTIONS") and git("rev-parse", "--is-shallow-repository").stdout.strip() == "true" else []

    def fetch(*what):
        return git("fetch", "-q", "--no-tags", "--filter=blob:none", *shallow, "origin", *what)

    def rules(commit):
        # a name of a file and what it holds, those a commit has not left out
        found = git("ls-tree", commit, "--", *DECIDES)
        return found.stdout if found.returncode == 0 else ""

    if fetch("+refs/heads/main:refs/remotes/origin/main").returncode:
        return set()
    main = rules("refs/remotes/origin/main")
    # all at once; where GitHub has one no more, each alone
    if shas and fetch(*shas).returncode:
        for sha in shas:
            fetch(sha)
    return {s for s in shas if main and rules(s) == main}


def counts(run):
    """A green run of os.yml, started by hand or by the queue in this repository: no pull request's, no fork's"""
    return (run["conclusion"] == "success" and run["event"] == "workflow_dispatch" and run["path"] == ".github/workflows/os.yml"
            and run["head_repository"] is not None and run["head_repository"]["id"] == run["repository"]["id"])


def green():
    """The green runs whose lists count, the newest first"""
    asked = subprocess.run(["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/workflows/os.yml/runs?event=workflow_dispatch&status=success&per_page={RUNS}"],
                           check=True, stdout=subprocess.PIPE, text=True)
    runs = [run for run in json.loads(asked.stdout)["workflow_runs"] if counts(run)]
    same = same_rules(list(dict.fromkeys(run["head_sha"] for run in runs)))
    return [run for run in runs if run["head_sha"] in same]


def listed(run):
    """What a run built, as it says; None: no list of its own came"""
    with tempfile.TemporaryDirectory() as d:
        got = subprocess.run(["gh", "run", "download", str(run["id"]), "-R", os.environ["GITHUB_REPOSITORY"], "-n", "nix-passed", "-D", d],
                             capture_output=True)
        said = names(f"{d}/passed") if got.returncode == 0 else None
    # no honest list is longer
    return said if said is not None and len(said) <= len(CHECKS) else None


def record(to):
    # an answer GitHub does not give ends this: the record stays as it was
    passed, runs = names(to), green()
    lists = {}

    # a few at a time (no concurrent.futures: queue.py is ours here)
    def read(mine):
        for run in mine:
            lists[run["id"]] = listed(run)
    readers = [threading.Thread(target=read, args=(runs[n::8],)) for n in range(8)]
    for t in readers:
        t.start()
    for t in readers:
        t.join()
    for run in reversed(runs):
        said = lists.get(run["id"])
        new = [n for n in said or [] if n not in passed]
        print(f"run {run['id']} of {run['head_sha']}: {'no list' if said is None else f'{len(new)} new'}", flush=True)
        passed += new
    write(to, passed[-KEEP:])


def tested():
    """Whether a run that counts was green on the very files main holds"""
    tree = git("rev-parse", "HEAD^{tree}").stdout.strip()
    return any(git("rev-parse", f"{run['head_sha']}^{{tree}}").stdout.strip() == tree != "" for run in green())


def missing(to):
    """On main: builds once what no run has, for every later run to leave out"""
    with tempfile.TemporaryDirectory() as d:
        ended = build(to, f"{d}/built")
        new = names(f"{d}/built") if ended == 0 else []
    write(to, [*names(to), *new][-KEEP:])
    return ended


if __name__ == "__main__":
    if sys.argv[1] == "tested":
        print("tested=" + str(tested()).lower())
        sys.exit()
    sys.exit({"build": build, "record": record, "missing": missing}[sys.argv[1]](*sys.argv[2:]))
