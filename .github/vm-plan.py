#!/usr/bin/env python3
# Which VM tests a run of vm.yml runs, and which stand on an earlier pass of
# the very same test (docs/design/ci.md, VM tests: a test already passed).
# A test is its derivation: the same .drv has the same inputs, so a test
# whose evaluated drv passed in a genuine run (main's, or a queue run the
# queue dispatched) is not run again. A container test (tests/lib/
# box-container.nix) runs outside the Nix sandbox, on the runner's kernel
# and ZFS module, so its key holds those too: a new runner image runs it.
#   vm-plan.py eval '<json list of checks>'   {check: {drv, container}}, a few checks a process
#   vm-plan.py key <drv> <true|false>         the proof's name for one test on this runner
#   vm-plan.py plan <drvs.json> <mode>        mode: proofs (queue, main) | all (nightly, by hand)
#                                             prints {"run": [...], "proven": {check: run url}}
# A proof is only a hint until GitHub says so: the artifact must come from
# vm.yml itself, in this repository, on main or on a queue branch the queue
# dispatched, and that run's own job for the test must have passed. A proof
# that cannot be read means the test runs.
import hashlib
import json
import os
import re
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
QUEUE_BOT = "github-actions[bot]"
PREFIX = "proven-vmtest-"
# checks a nix process evaluates: all of them at once took over 12 GB
CHUNK = int(os.environ.get("VM_PLAN_CHUNK", "6"))


def api(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def evaluate(checks, flake=".#checks.x86_64-linux"):
    out = {}
    for i in range(0, len(checks), CHUNK):
        names = " ".join(json.dumps(c) for c in checks[i:i + CHUNK])
        expr = ("cs: builtins.listToAttrs (map (n: { name = n; value = { drv = cs.${n}.drvPath; "
                "container = cs.${n} ? config && cs.${n}.config.containers != { }; }; }) [ " + names + " ])")
        r = subprocess.run(["nix", "eval", "--json", flake, "--apply", expr], capture_output=True, text=True)
        if r.returncode:
            raise SystemExit(f"evaluating {names}: {r.stderr.strip()[-2000:]}")
        out.update(json.loads(r.stdout))
    return out


def facts():
    """what a container test runs on besides its derivation"""
    try:
        with open("/sys/module/zfs/version") as f:
            zfs = f.read().strip()
    except OSError:
        zfs = "none"
    return {"image": f"{os.environ.get('ImageOS', '')} {os.environ.get('ImageVersion', '')}",
            "kernel": os.uname().release, "zfs": zfs}


def key(drv, container, runner=None):
    m = re.match(r"^/nix/store/([0-9a-z]{32})-[^/]+\.drv$", drv)
    if not m:
        raise SystemExit(f"not a derivation: {drv}")
    name = PREFIX + m.group(1)
    if container:
        f = runner if runner is not None else facts()
        name += "-" + hashlib.sha256(json.dumps(f, sort_keys=True).encode()).hexdigest()[:16]
    return name


def genuine(run):
    if os.path.basename((run.get("path") or "").split("@")[0]) != "vm.yml":
        return False
    if (run.get("repository") or {}).get("id") != (run.get("head_repository") or {}).get("id"):
        return False
    branch, event = run.get("head_branch") or "", run.get("event")
    actor = (run.get("triggering_actor") or {}).get("login")
    return ((branch == "main" and event in ("push", "schedule", "workflow_dispatch"))
            or (branch.startswith("queue/") and event == "workflow_dispatch" and actor == QUEUE_BOT))


def proof(name, check, get=api):
    """the url of a genuine run whose job for this test passed with this key, or None"""
    for a in get(f"repos/{REPO}/actions/artifacts?name={name}&per_page=100")["artifacts"]:
        if a.get("expired") or a.get("name") != name:
            continue
        rid = (a.get("workflow_run") or {}).get("id")
        if not rid:
            continue
        run = get(f"repos/{REPO}/actions/runs/{rid}")
        if not genuine(run):
            continue
        jobs = get(f"repos/{REPO}/actions/runs/{rid}/jobs?filter=all&per_page=100")["jobs"]
        if any(j.get("name") == f"vm ({check})" and j.get("conclusion") == "success" for j in jobs):
            return run.get("html_url") or f"https://github.com/{REPO}/actions/runs/{rid}"
    return None


def plan(drvs, mode, get=api, runner=None):
    run, proven = [], {}
    for check in sorted(drvs):
        d = drvs[check]
        url = None
        if mode == "proofs":
            try:
                url = proof(key(d["drv"], d["container"], runner), check, get)
            except (RuntimeError, KeyError, ValueError) as e:
                print(f"::warning::the proof of {check} not read, it runs: {e}", file=sys.stderr)
        if url:
            proven[check] = url
        else:
            run.append(check)
    return {"run": run, "proven": proven}


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "eval":
        print(json.dumps(evaluate(json.loads(args[0]))))
    elif cmd == "key":
        print(key(args[0], args[1] == "true"))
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
