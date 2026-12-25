#!/usr/bin/env python3
# No box is given the full Ubuntu image before its test passed on the recipe
# that box would build (docs/design/ci.md, Runner images). A box builds its
# images from core/ci/images/pin.json's revision, so while any
# fleet/boxes/*.json offers `ubuntu-full`, vm.yml must have passed
# `vm (ci-vm-ubuntu-full)` on main at that very revision. Run by os.yml's
# boxes job, so os-required, which the release gate asks for, holds it.
# Tests: .github/tests/test_full_image.py
import glob
import json
import os
import subprocess
import sys

REPO = "David-Bascom05/Commonty"
IMAGE = "ubuntu-full"
JOB = "vm (ci-vm-ubuntu-full)"


def offering(root):
    """The boxes whose facts list the image"""
    out = []
    for path in sorted(glob.glob(os.path.join(root, "fleet/boxes/*.json"))):
        with open(path) as f:
            if IMAGE in (json.load(f).get("ci") or {}).get("images", []):
                out.append(os.path.basename(path)[:-len(".json")])
    return out


def mains(run, rev):
    """vm.yml's run on main of this very commit: never another branch's or a
    fork's, whose workflow files someone could choose, nor one of a test by hand"""
    return (
        run.get("head_sha") == rev
        and run.get("path") == ".github/workflows/vm.yml"
        and run.get("head_branch") == "main"
        and " by hand " not in run.get("display_title", " by hand ")
        and run.get("event") in ("push", "schedule", "workflow_dispatch")
        and (run.get("head_repository") or {}).get("full_name") == REPO
    )


def passed(api, rev):
    """Whether the full image's test succeeded on main at rev"""
    runs = api(f"repos/{REPO}/actions/runs?head_sha={rev}&per_page=100")["workflow_runs"]
    for run in runs:
        if not mains(run, rev):
            continue
        for page in range(1, 4):
            jobs = api(f"repos/{REPO}/actions/runs/{run['id']}/jobs?filter=all&per_page=100&page={page}")["jobs"]
            if any(j.get("name") == JOB and j.get("conclusion") == "success" for j in jobs):
                return True
            if len(jobs) < 100:
                break
    return False


def judge(root, api):
    """None when no box is ahead of the test; else why not"""
    boxes = offering(root)
    if not boxes:
        return None
    with open(os.path.join(root, "core/ci/images/pin.json")) as f:
        rev = json.load(f)["revision"]
    if passed(api, rev):
        return None
    return (f"{', '.join(boxes)} would build {IMAGE} from {rev}, and {JOB} has not passed on main at that "
            "commit. Run vm.yml on main while it is the head, then pin it")


def gh(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True, timeout=60, check=True)
    return json.loads(r.stdout)


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    why = judge(root, gh)
    if why:
        print(f"::error::{why}")
        sys.exit(1)


if __name__ == "__main__":
    main()
