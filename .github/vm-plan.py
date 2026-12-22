#!/usr/bin/env python3
# Which VM tests a run of vm.yml runs, and which stand on an earlier pass of
# the very same test (docs/design/ci.md, VM tests: a test already passed).
# A test is its derivation: the same .drv has the same inputs, so a test
# whose drv passed before, in a run whose code we trust, is not run again.
#   vm-plan.py eval '<json list of checks>'   {check: {drv, container}}, a few checks a process
#   vm-plan.py plan <drvs.json> <mode>        mode: proofs (queue, main) | all (nightly, by hand)
#                                             prints {"run": [...], "proven": {check: run url}}
#
# A proof rests on two things alone, neither written by a workflow:
# - GitHub's own data on a run of vm.yml in this repository, on main (a push,
#   the nightly, a dispatch) or on a queue branch the queue dispatched, whose
#   commit has landed (an ancestor of main) or holds main's .github byte for
#   byte; and that run's own matrix job for the test, matched by run id and
#   commit, passed at its latest attempt;
# - the test's drv evaluated here and now at that run's commit, with main's
#   copy of this file, equal to the drv this run wants.
# Nothing a run wrote is believed: no artifact, no check run, nothing a test
# job printed. A container test (tests/lib/box-container.nix) runs outside
# the Nix sandbox, on the runner's kernel and ZFS module, which GitHub's data
# does not tell: it always runs. Any error on the way means the test runs.
import json
import os
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
QUEUE_BOT = "github-actions[bot]"
# the runs looked at for proofs, newest first
RECENT = int(os.environ.get("VM_PLAN_RECENT", "40"))
# checks a nix process evaluates: all of them at once took over 12 GB
CHUNK = int(os.environ.get("VM_PLAN_CHUNK", "6"))
# what decides how a run tests: a change to any of it is a run of its own
TRUSTED = [".github"]


def api(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


def evaluate(checks, flake=".#checks.x86_64-linux"):
    out = {}
    for i in range(0, len(checks), CHUNK):
        names = " ".join(json.dumps(c) for c in checks[i:i + CHUNK])
        expr = ("cs: builtins.listToAttrs (map (n: { name = n; value = { drv = cs.${n}.drvPath; "
                "container = cs.${n} ? config && cs.${n}.config.containers != { }; }; }) [ " + names + " ])")
        # the evaluated code is a change's own: no token in its environment
        env = {k: v for k, v in os.environ.items() if k not in ("GH_TOKEN", "GITHUB_TOKEN")}
        r = subprocess.run(["nix", "eval", "--json", flake, "--apply", expr], capture_output=True, text=True, env=env)
        if r.returncode:
            raise SystemExit(f"evaluating {names}: {r.stderr.strip()[-2000:]}")
        out.update(json.loads(r.stdout))
    return out


def genuine(run):
    if os.path.basename((run.get("path") or "").split("@")[0]) != "vm.yml":
        return False
    if (run.get("repository") or {}).get("id") != (run.get("head_repository") or {}).get("id"):
        return False
    branch, event = run.get("head_branch") or "", run.get("event")
    actor = (run.get("triggering_actor") or {}).get("login")
    return ((branch == "main" and event in ("push", "schedule", "workflow_dispatch"))
            or (branch.startswith("queue/") and event == "workflow_dispatch" and actor == QUEUE_BOT))


class Git:
    """main as this run sees it, and what a proof run's commit holds"""

    def __init__(self, main="origin/main"):
        self.main = main

    def have(self, sha):
        if git("cat-file", "-e", f"{sha}^{{commit}}").returncode == 0:
            return True
        return git("fetch", "-q", "origin", sha).returncode == 0

    def landed(self, sha):
        return self.have(sha) and git("merge-base", "--is-ancestor", sha, self.main).returncode == 0

    def same_code(self, sha):
        return self.have(sha) and git("diff", "--quiet", sha, self.main, "--", *TRUSTED).returncode == 0


def trusted(run, g):
    """main's code made it: decided on its commit, never on a branch's name"""
    sha = run.get("head_sha") or ""
    return bool(sha) and (g.landed(sha) or g.same_code(sha))


def passed(run, get):
    """the tests whose job in this very run passed, by each job's latest attempt"""
    jobs = get(f"repos/{REPO}/actions/runs/{run['id']}/jobs?filter=all&per_page=100")["jobs"]
    latest = {}
    for j in jobs:
        name = j.get("name") or ""
        if not (name.startswith("vm (") and name.endswith(")")):
            continue
        if j.get("run_id") != run["id"] or j.get("head_sha") != run.get("head_sha"):
            continue
        if name not in latest or (j.get("run_attempt") or 0) > (latest[name].get("run_attempt") or 0):
            latest[name] = j
    return {n[4:-1] for n, j in latest.items() if j.get("conclusion") == "success"}


def at(sha, checks, evaluate_=None):
    """the checks' drvs at a commit, evaluated here from that commit's flake"""
    if evaluate_:
        return evaluate_(sha, checks)
    root = git("rev-parse", "--show-toplevel").stdout.strip()
    return evaluate(checks, f"git+file://{root}?rev={sha}#checks.x86_64-linux")


def proofs(drvs, get=api, g=None, evaluate_=None):
    """check -> url of a run of main's code whose own job passed that very drv.
    Candidates are few: for each test the newest run on main that ran and
    passed it, then the newest landed or main's-code queue run; each commit
    is evaluated once, for all the tests it may prove"""
    g = g or Git()
    wanted = {c for c, d in drvs.items() if not d["container"]}
    runs = get(f"repos/{REPO}/actions/workflows/vm.yml/runs?status=completed&per_page={RECENT}")["workflow_runs"]
    picks = {}  # check -> [main run, queue run], newest first
    for run in runs:
        try:
            if not genuine(run) or not trusted(run, g):
                continue
            ok = passed(run, get) & wanted
        except (RuntimeError, KeyError, ValueError, TypeError) as e:
            print(f"::warning::run {run.get('id')} not read: {e}", file=sys.stderr)
            continue
        # a landed commit first (main's own runs), then one with main's code
        slot = 0 if g.landed(run["head_sha"]) else 1
        for check in ok:
            picks.setdefault(check, [None, None])
            if picks[check][slot] is None:
                picks[check][slot] = run
    found = {}
    for slot in (0, 1):
        need = {}
        for check, two in picks.items():
            if check not in found and two[slot] is not None:
                need.setdefault(two[slot]["id"], (two[slot], set()))[1].add(check)
        for run, checks in need.values():
            try:
                there = at(run["head_sha"], sorted(checks), evaluate_)
            except (SystemExit, RuntimeError, ValueError, KeyError) as e:
                print(f"::warning::{run['head_sha'][:12]} not evaluated, its tests run: {e}", file=sys.stderr)
                continue
            for check in checks:
                d = there.get(check) or {}
                if d.get("drv") == drvs[check]["drv"] and not d.get("container"):
                    found[check] = run.get("html_url") or f"https://github.com/{REPO}/actions/runs/{run['id']}"
    return found


def plan(drvs, mode, get=api, g=None, evaluate_=None):
    proven = {}
    if mode == "proofs":
        try:
            proven = proofs(drvs, get, g, evaluate_)
        except (RuntimeError, KeyError, ValueError) as e:
            print(f"::warning::earlier passes not read, every test runs: {e}", file=sys.stderr)
    return {"run": [c for c in sorted(drvs) if c not in proven], "proven": proven}


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "eval":
        print(json.dumps(evaluate(json.loads(args[0]))))
    elif cmd == "plan":
        with open(args[0]) as f:
            drvs = json.load(f)
        if args[1] not in ("proofs", "all"):
            raise SystemExit(f"no mode {args[1]}")
        out = plan(drvs, args[1])
        for c in out["run"]:
            print(f"{c}: runs", file=sys.stderr)
        for c, u in out["proven"].items():
            print(f"{c}: passed as this very derivation in {u}", file=sys.stderr)
        print(json.dumps(out, separators=(",", ":")))
    else:
        raise SystemExit(f"vm-plan.py: no command {cmd}")


if __name__ == "__main__":
    main()
