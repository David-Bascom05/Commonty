#!/usr/bin/env python3
# Whether a tree is proven for one of a workflow's jobs: an earlier run
# passed it (docs/design/ci.md, Merge queue). Prints true or false.
#   proven.py <tree> <job> [workflow]     workflow: app (the default), vm, storage
# A proven-<workflow>-<tree>-<job> artifact counts only from a run of
# <workflow>.yml that succeeded, of this repository's own code, on main or on
# a queue branch the queue itself dispatched, and whose commit is that tree:
# an artifact any other run uploads under the name proves nothing.
import json
import os
import subprocess
import sys

REPO = os.environ.get("GITHUB_REPOSITORY", "David-Bascom05/Commonty")
QUEUE_BOT = "github-actions[bot]"
WORKFLOWS = ("app", "vm", "storage")


def api(path):
    r = subprocess.run(["gh", "api", path], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{path}: {r.stderr.strip()}")
    return json.loads(r.stdout)


def counts(run, tree, wf="app"):
    if os.path.basename(run.get("path", "").split("@")[0]) != f"{wf}.yml" or run.get("conclusion") != "success":
        return False
    if (run.get("repository") or {}).get("id") != (run.get("head_repository") or {}).get("id"):
        return False
    branch, event = run.get("head_branch") or "", run.get("event")
    actor = (run.get("triggering_actor") or {}).get("login")
    if not ((branch == "main" and event in ("push", "workflow_dispatch"))
            or (branch.startswith("queue/") and event == "workflow_dispatch" and actor == QUEUE_BOT)):
        return False
    return api(f"repos/{REPO}/git/commits/{run['head_sha']}")["tree"]["sha"] == tree


def main():
    tree, job = sys.argv[1], sys.argv[2]
    wf = sys.argv[3] if len(sys.argv) > 3 else "app"
    if wf not in WORKFLOWS:
        sys.exit(f"proven.py: no proofs for {wf}")
    try:
        arts = api(f"repos/{REPO}/actions/artifacts?name=proven-{wf}-{tree}-{job}&per_page=100")["artifacts"]
        ok = any(counts(api(f"repos/{REPO}/actions/runs/{a['workflow_run']['id']}"), tree, wf)
                 for a in arts if not a.get("expired"))
    except RuntimeError as e:
        print(f"::warning::proof of {tree} not read, testing it: {e}", file=sys.stderr)
        ok = False
    print("true" if ok else "false")


if __name__ == "__main__":
    main()
