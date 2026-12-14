"""GitHub's workflow runs API, for the release gate: every required workflow
passed on whatever commit is asked about, unless /tmp/github-checks says
failure, pending or missing. Each commit asked about goes in /tmp/github-asked."""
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
                "run_number": number, "run_attempt": 1,
                "status": "completed" if done else "in_progress",
                "conclusion": ("failure" if state == "failure" and name == "proofs" else "success") if done else None,
            })
        body = json.dumps({"total_count": len(runs), "workflow_runs": runs}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


HTTPServer(("127.0.0.1", int(os.environ.get("PORT", "8099"))), Runs).serve_forever()
