#!/usr/bin/env python3
"""Whether Cloudflare's free daily limits leave room for a release
(docs/internal/releases.md, The release train): a Workers deploy, or a box OS
release whose rollout brings boxes' reports and repairs, waits for a quiet day
when any limit is already past half, or on pace to run out before midnight
UTC. The same limits and query as the alerts Worker's hourly check
(workers/alerts, FREE and usageQuery).

  budget.py check            exit 0 with room; 3 when the day is being burned
                             (said, not failed on); 1 when it cannot tell

The token is CLOUDFLARE_API_TOKEN (Account Analytics: Read, beside Workers
Scripts: Edit), else --token-file; the account is fleet/workers.json's.
"""
import argparse
import datetime
import json
import os
import sys
import urllib.error
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# the Workers Free plan's daily limits, as workers/alerts/worker.js FREE has them
FREE = {
    "workerRequests": 100_000,
    "objectRequests": 100_000,
    "objectDuration": 13_000,
    "rowsRead": 5_000_000,
    "rowsWritten": 100_000,
    "kvReads": 100_000,
    "kvWrites": 1_000,
}
WARN = 0.5
PACE_FROM = 2 / 24
BURNING = 3


def query(account, date):
    return f"""{{ viewer {{ accounts(filter: {{accountTag: "{account}"}}) {{
  w: workersInvocationsAdaptive(limit: 1000, filter: {{date: "{date}"}}) {{ sum {{ requests }} }}
  o: durableObjectsInvocationsAdaptiveGroups(limit: 1000, filter: {{date: "{date}"}}) {{ sum {{ requests }} }}
  p: durableObjectsPeriodicGroups(limit: 1000, filter: {{date: "{date}"}}) {{ sum {{ duration rowsRead rowsWritten inboundWebsocketMsgCount }} }}
  k: kvOperationsAdaptiveGroups(limit: 1000, filter: {{date: "{date}"}}) {{ dimensions {{ actionType }} sum {{ requests }} }}
}} }} }}"""


def totals(data):
    accounts = ((data or {}).get("viewer") or {}).get("accounts") or []
    if not accounts:
        raise ValueError("no usage for that account")
    a = accounts[0]

    def add(rows, f):
        return sum(float(f(r) or 0) for r in rows or [])

    kv = a.get("k") or []
    return {
        "workerRequests": add(a.get("w"), lambda r: r["sum"]["requests"]),
        "objectRequests": add(a.get("o"), lambda r: r["sum"]["requests"])
        + add(a.get("p"), lambda r: r["sum"]["inboundWebsocketMsgCount"]) / 20,
        "objectDuration": add(a.get("p"), lambda r: r["sum"]["duration"]),
        "rowsRead": add(a.get("p"), lambda r: r["sum"]["rowsRead"]),
        "rowsWritten": add(a.get("p"), lambda r: r["sum"]["rowsWritten"]),
        "kvReads": add([r for r in kv if r["dimensions"]["actionType"] == "read"], lambda r: r["sum"]["requests"]),
        "kvWrites": add([r for r in kv if r["dimensions"]["actionType"] != "read"], lambda r: r["sum"]["requests"]),
    }


def burning(t, day):
    """The limits past half, or on pace to run out by midnight UTC (from two
    hours in); `day` is the share of the UTC day gone. Pure, for the tests"""
    out = []
    for k, limit in FREE.items():
        share = t.get(k, 0) / limit
        if share >= WARN:
            out.append(f"{k} {share:.0%} of the day's limit")
        elif day >= PACE_FROM and share / day >= 1:
            out.append(f"{k} {share:.0%}, on pace for {share / day:.0%} by midnight UTC")
    return out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mode", choices=["check"])
    p.add_argument("--token-file")
    p.add_argument("--repo", default=ROOT)
    args = p.parse_args()
    token = os.environ.get("CLOUDFLARE_API_TOKEN", "")
    if not token and args.token_file:
        with open(args.token_file) as f:
            token = f.read()
    token = token.strip()
    if not token:
        print("budget: no Cloudflare token: cannot tell", file=sys.stderr)
        sys.exit(1)
    with open(os.path.join(args.repo, "fleet/workers.json")) as f:
        account = json.load(f)["account"]
    now = datetime.datetime.now(datetime.timezone.utc)
    request = urllib.request.Request(
        "https://api.cloudflare.com/client/v4/graphql",
        data=json.dumps({"query": query(account, now.strftime("%Y-%m-%d"))}).encode(),
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json", "User-Agent": "commonty-release-train"},
    )
    try:
        with urllib.request.urlopen(request, timeout=60) as r:
            body = json.load(r)
    except (urllib.error.URLError, ValueError) as e:
        print(f"budget: usage not read ({e}): cannot tell", file=sys.stderr)
        sys.exit(1)
    if body.get("errors"):
        print(f"budget: usage not read: {str(body['errors'])[:200]}", file=sys.stderr)
        sys.exit(1)
    day = (now - now.replace(hour=0, minute=0, second=0, microsecond=0)).total_seconds() / 86400
    over = burning(totals(body.get("data")), day)
    if over:
        print("Cloudflare's free day is being burned: " + "; ".join(over))
        sys.exit(BURNING)
    print("Cloudflare's free day has room")


if __name__ == "__main__":
    main()
