"""GitHub's REST API as the release gate asks it: main is protected and
requires the check `required`; any commit asked about is on main, and every
workflow of the release gate's floor (core/cli/src/releases/checks.rs) passed on
its push to main, with its gate job, storage's tests and `required`. /tmp/github-checks
changes that: failure, pending, missing, skipped (storage's `tests` skipped
while its gate passed), branch (the runs were on another
branch), foreign (another repository's runs), off-main, unprotected or
tag-main (a tag named main exists). Each commit whose runs are asked about
goes in /tmp/github-asked."""
import json
import os
import re
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlparse

REPO = "David-Bascom05/Commonty"
# the floor's workflows and the jobs the gate asks of each
WORKFLOWS = {"app": ["app-required"], "os": ["os-required"], "proofs": ["proofs-required"],
             "deps": ["cargo-deny"], "storage": ["storage-required", "tests"]}
MAIN = "f" * 40


def outcome():
    try:
        return open("/tmp/github-checks").read().strip()
    except FileNotFoundError:
        return "success"


def runs(sha, state):
    out = []
    for number, name in enumerate(WORKFLOWS, 1):
        if state == "missing" and name == "storage":
            continue
        done = state != "pending" or name != "os"
        out.append({
            "path": f".github/workflows/{name}.yml", "head_sha": sha, "event": "push",
            "head_branch": "storage-retention" if state == "branch" else "main",
            "head_repository": {"full_name": "someone/Commonty" if state == "foreign" else REPO},
            "id": number, "check_suite_id": number * 10, "run_number": number, "run_attempt": 1,
            "status": "completed" if done else "in_progress",
            "conclusion": ("failure" if state == "failure" and name == "proofs" else "success") if done else None,
        })
    return out


def checks(sha, state):
    return [{"id": r["check_suite_id"] * 100 + i, "name": job, "head_sha": sha, "check_suite": {"id": r["check_suite_id"]},
             "status": r["status"], "conclusion": "skipped" if state == "skipped" and job == "tests" else r["conclusion"]}
            for r in runs(sha, state)
            for i, job in enumerate(["required", *WORKFLOWS[r["path"].split("/")[-1].removesuffix(".yml")]])]


class GitHub(BaseHTTPRequestHandler):
    def do_GET(self):
        url = urlparse(self.path)
        path = url.path.removeprefix(f"/repos/{REPO}")
        state = outcome()
        if path == "/branches/main":
            # protection as any token reads it; GitHub Actions' token cannot
            # read /branches/main/protection (it needs Administration)
            if state == "unprotected":
                protection = {"enabled": False, "required_status_checks": {
                    "enforcement_level": "off", "contexts": [], "checks": []}}
            else:
                protection = {"enabled": True, "required_status_checks": {"enforcement_level": "non_admins",
                    "contexts": ["required"], "checks": [{"context": "required", "app_id": 15368}]}}
            return self.answer({"name": "main", "commit": {"sha": MAIN}, "protected": state != "unprotected",
                                "protection": protection})
        if path == "/branches/main/protection":
            return self.answer({"message": "Resource not accessible by integration"}, 403)
        if path == "/git/matching-refs/tags/main":
            return self.answer([{"ref": "refs/tags/main"}] if state == "tag-main" else [])
        if path.startswith("/compare/"):
            return self.answer({"status": "diverged" if state == "off-main" else "ahead"})
        if path == "/actions/runs":
            sha = parse_qs(url.query).get("head_sha", [""])[0]
            with open("/tmp/github-asked", "a") as asked:
                asked.write(sha + "\n")
            listed = runs(sha, state)
            return self.answer({"total_count": len(listed), "workflow_runs": listed})
        found = re.fullmatch(r"/commits/([0-9a-f]+)/check-runs", path)
        if found:
            # the gates ask for every attempt's (filter=all); there is one here
            listed = checks(found.group(1), state)
            return self.answer({"total_count": len(listed), "check_runs": listed})
        found = re.fullmatch(r"/actions/runs/(\d+)/attempts/(\d+)/jobs", path)
        if found:
            # each run's one attempt: its jobs are its check runs
            run_id, attempt = int(found.group(1)), int(found.group(2))
            if attempt != 1:
                return self.send_error(404)
            listed = [{"id": c["id"], "name": c["name"], "conclusion": c["conclusion"], "status": c["status"],
                       "runner_name": "GitHub Actions 1", "steps": [{"started_at": "2026-12-22T00:00:00Z"}]}
                      for c in checks(MAIN, state) if c["check_suite"]["id"] == run_id * 10]
            return self.answer({"total_count": len(listed), "jobs": listed})
        self.send_error(404)

    def answer(self, value, status=200):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


HTTPServer(("127.0.0.1", int(os.environ.get("PORT", "8099"))), GitHub).serve_forever()
