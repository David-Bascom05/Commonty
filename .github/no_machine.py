#!/usr/bin/env python3
"""What one attempt of a workflow run says, from GitHub's own job data: the
rule the merge queue (.github/queue.py) and the release gates
(.github/release/gate.py, core/cli/src/releases/checks.rs) share.

- clean: no job failed, was cancelled or timed out.
- no machine: the only failures are jobs GitHub never gave a machine (no
  runner name, no step started, cancelled or failed), and the gate job that
  reports them. Not a result: such an attempt may be asked for again, and a
  later green attempt stands.
- failed: anything else. A job that got a machine and failed, was cancelled
  or timed out is a result: never asked for again, and no later attempt
  makes it green.

The cases both sides are tested on: core/cli/src/releases/no_machine_cases.json."""

GREEN = ("success", "skipped", "neutral")


def unstarted(job):
    return (not job.get("runner_name") and not any(s.get("started_at") for s in job.get("steps") or [])
            and job.get("conclusion") in ("cancelled", "failure"))


def classify(jobs, gate):
    """("clean" | "no machine" | "failed", the jobs that had no machine)"""
    bad = [j for j in jobs if j.get("conclusion") not in GREEN]
    if not bad:
        return "clean", []
    lost = [j for j in bad if unstarted(j)]
    rest = [j for j in bad if j not in lost and j.get("name") != gate]
    if lost and not rest:
        return "no machine", [j.get("name") for j in lost]
    return "failed", []
