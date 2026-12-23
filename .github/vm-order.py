#!/usr/bin/env python3
# The VM tests in the order vm.yml starts them: the longest first, by how
# long each took the last time its own job passed, in whatever run (most
# vm.yml runs are replaced or fail somewhere: a passed job counts all the
# same), so the slowest is never the last to start (docs/design/ci.md, VM tests). A test with no time yet
# (new, or never passed) goes first. Only the order changes: every test
# given is printed, once. Reading the times can fail; then the order is as
# given.
#   vm-order.py times                                   prints {check: seconds}
#   vm-order.py '<json list of checks>' ['<times>']     prints the list, ordered
# `times` needs a token and the ordering none, so the job that evaluates the
# change's flake holds none for it.
import json
import os
import subprocess
import sys
from datetime import datetime

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")


def api(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True, timeout=60)
    if r.returncode:
        raise RuntimeError(f"{path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def seconds(job):
    p = lambda s: datetime.fromisoformat(s.replace("Z", "+00:00"))  # noqa: E731
    return (p(job["completed_at"]) - p(job["started_at"])).total_seconds()


def durations(runs_wanted=40):
    """check -> seconds, from the newest vm.yml runs in which its job passed"""
    out = {}
    runs = api(f"repos/{REPO}/actions/workflows/vm.yml/runs?per_page={runs_wanted}")["workflow_runs"]
    for run in runs:
        for job in api(f"repos/{REPO}/actions/runs/{run['id']}/jobs?per_page=100")["jobs"]:
            name = job.get("name", "")
            if (name.startswith("vm (") and job.get("conclusion") == "success"
                    and job.get("started_at") and job.get("completed_at")):
                out.setdefault(name[4:-1], seconds(job))
    return out


def order(checks, times):
    # unknown first, then the longest; ties keep the given order
    return sorted(checks, key=lambda c: (c in times, -times.get(c, 0)))


def read_times():
    try:
        return durations()
    except (RuntimeError, OSError, KeyError, ValueError, subprocess.TimeoutExpired) as e:
        print(f"::warning::VM test times not read, the order is as listed: {e}", file=sys.stderr)
        return {}


def main():
    if sys.argv[1] == "times":
        print(json.dumps(read_times(), separators=(",", ":")))
        return
    checks = json.loads(sys.argv[1])
    times = json.loads(sys.argv[2]) if len(sys.argv) > 2 else read_times()
    out = order(checks, times)
    assert sorted(out) == sorted(checks)
    for c in out:
        print(f"{c}: {times[c] / 60:.1f} min last time" if c in times else f"{c}: no time yet", file=sys.stderr)
    print(json.dumps(out, separators=(",", ":")))


if __name__ == "__main__":
    main()
