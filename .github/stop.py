#!/usr/bin/env python3
"""Cancel this run once a required job of it has failed.

One failed job fails the run, so the others only hold machines. This watches
from a job of its own, so the job that failed ends as failed, not cancelled:
whoever reads the run finds the failure in its jobs. It leaves when
app-required starts, which is after every job it could still stop."""
import json
import os
import sys
import time
import urllib.request

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "release"))
# a job GitHub never gave a machine is no result: the queue's rule (gate.py)
from gate import unstarted  # noqa: E402

GATE = "app-required"
# jobs that fail without failing the run
ASIDE = ("stop", "caches", "caches (linux)", "caches (android)", "refresh-failed")
EVERY = 20


def api(path, method="GET"):
    r = urllib.request.Request(f"https://api.github.com/{path}", method=method, headers={
        "Authorization": f"Bearer {os.environ['GH_TOKEN']}", "Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(r, timeout=60) as answer:
        return json.load(answer)


def look(jobs):
    """The failed job's name; "" once there is nothing left to stop; else None."""
    for j in jobs:
        if (j["name"] not in ASIDE and j["name"] != GATE and j.get("conclusion") in ("failure", "timed_out")
                and not unstarted(j)):
            return j["name"]
    if any(j["name"] == GATE and j["status"] in ("in_progress", "completed") for j in jobs):
        return ""
    return None


def main(call=api, sleep=time.sleep):
    run = f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
    jobs = f"{run}/attempts/{os.environ.get('GITHUB_RUN_ATTEMPT', '1')}/jobs?per_page=100"
    while True:
        found = look(call(jobs)["jobs"])
        if found is None:
            sleep(EVERY)
            continue
        if found:
            print(f"{found} failed: cancelling the run")
            call(f"{run}/cancel", "POST")
        return 0


if __name__ == "__main__":
    sys.exit(main())
