"""GitHub's compare and workflow runs APIs, for the release gate: any commit
asked about is on main and every required workflow passed on its push to
main, unless /tmp/github-checks says failure, pending, missing, branch (the
runs were on another branch) or off-main. Each commit asked about goes in
/tmp/github-asked."""
import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlparse

WORKFLOWS = ["app", "os", "proofs", "storage"]


def outcome():
    try:
        return open("/tmp/github-checks").read().strip()
    except FileNotFoundError:
        return "success"


class Runs(BaseHTTPRequestHandler):
    def do_GET(self):
        url = urlparse(self.path)
        if "/compare/" in url.path:
            status = "diverged" if outcome() == "off-main" else "ahead"
            return self.answer({"status": status})
        sha = parse_qs(url.query).get("head_sha", [""])[0]
        if not url.path.endswith("/actions/runs") or not sha:
            self.send_error(404)
            return
        with open("/tmp/github-asked", "a") as asked:
            asked.write(sha + "\n")
        state = outcome()
        runs = []
        for number, name in enumerate(WORKFLOWS, 1):
            if state == "missing" and name == "storage":
                continue
            done = state != "pending" or name != "os"
            runs.append({
                "path": f".github/workflows/{name}.yml", "head_sha": sha, "event": "push",
                "head_branch": "storage-retention" if state == "branch" else "main",
                "run_number": number, "run_attempt": 1,
                "status": "completed" if done else "in_progress",
                "conclusion": ("failure" if state == "failure" and name == "proofs" else "success") if done else None,
            })
        self.answer({"total_count": len(runs), "workflow_runs": runs})

    def answer(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


HTTPServer(("127.0.0.1", int(os.environ.get("PORT", "8099"))), Runs).serve_forever()
