#!/usr/bin/env python3
# Whether a tree is proven for one of a workflow's jobs: an earlier run
# passed it (docs/design/ci.md, Merge queue). Prints true or false.
#   proven.py <tree> <job> [workflow]     workflow: app (the default), vm, storage
# Only GitHub's own record of runs and jobs counts, never anything a run
# wrote: an artifact of any name can be uploaded by any job. All of this:
# - the tree is one main itself had (its first-parent history: a merged
#   branch's own commits are ancestors of main too, and were never main);
# - a run of <workflow>.yml of this repository's own code, succeeded, whose
#   head commit has that tree, and which is the queue's dispatch on a queue
#   branch (the same tree, so the same workflows). Main runs no CI
#   (docs/design/ci.md), so main's own runs prove nothing; vm.yml's, which
#   another change brings under that rule, still count until it does;
# - in that run's latest attempt, the gate job's "proven <job>" step ran.
# Needs origin/main with its history.
import json
import os
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
QUEUE_BOT = "github-actions[bot]"
# the job of each workflow whose "proven <job>" steps say what it passed
GATES = {"app": "app-required", "vm": "vm-required", "storage": "storage-required"}


def run(*args):
    r = subprocess.run(args, capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{' '.join(args[:3])}: {r.stderr.strip()}")
    return r.stdout


def api(path):
    return json.loads(run("gh", "api", path))


def main_history():
    """main's first-parent history: {commit: tree}"""
    return dict(line.split() for line in run("git", "log", "--first-parent", "--format=%H %T", "origin/main").splitlines())


def counts(r, tree, wf, main):
    if (r.get("path") or "").split("@")[0] != f".github/workflows/{wf}.yml" or r.get("conclusion") != "success":
        return False
    if (r.get("repository") or {}).get("id") != (r.get("head_repository") or {}).get("id"):
        return False
    if (r.get("head_commit") or {}).get("tree_id") != tree:
        return False
    branch, event = r.get("head_branch") or "", r.get("event")
    if wf == "vm" and branch == "main" and event in ("push", "workflow_dispatch", "schedule"):
        # a tag can be named main: the commit is what counts
        return r.get("head_sha") in main
    return (branch.startswith("queue/") and event == "workflow_dispatch"
            and (r.get("triggering_actor") or {}).get("login") == QUEUE_BOT)


def marked(r, wf, job):
    jobs = api(f"repos/{REPO}/actions/runs/{r['id']}/attempts/{r['run_attempt']}/jobs?per_page=100")["jobs"]
    return any(j.get("name") == GATES[wf] and j.get("conclusion") == "success" and j.get("run_id") == r["id"]
               and any(s.get("name") == f"proven {job}" and s.get("conclusion") == "success" for s in j.get("steps") or [])
               for j in jobs)


def proven(tree, job, wf="app"):
    main = main_history()
    if tree not in main.values():
        return False
    runs = api(f"repos/{REPO}/actions/workflows/{wf}.yml/runs?status=success&per_page=100")["workflow_runs"]
    return any(counts(r, tree, wf, main) and marked(r, wf, job) for r in runs)


def main():
    tree, job = sys.argv[1], sys.argv[2]
    wf = sys.argv[3] if len(sys.argv) > 3 else "app"
    if wf not in GATES:
        sys.exit(f"proven.py: no proofs for {wf}")
    try:
        ok = proven(tree, job, wf)
    except (RuntimeError, OSError, KeyError, TypeError, ValueError, AttributeError) as e:
        print(f"::warning::proof of {tree} not read, testing it: {e}", file=sys.stderr)
        ok = False
    print("true" if ok else "false")


if __name__ == "__main__":
    main()
