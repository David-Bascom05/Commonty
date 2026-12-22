#!/usr/bin/env bash
# Deploy the crash reports Worker (docs/design/app.md, Crash reports) at
# fleet.json's crashUrl: its code, its one Durable Object, the admin keys
# that may read reports (fleet.json adminKeys), its own host, and its
# Cloudflare logs off. Nothing of a request but the report is kept; the logs
# stay off so nothing else is either.
#   workers/crash/deploy.sh <account id> <zone id> <token file>
set -euo pipefail
account=$1 zone=$2 token=$3
name=commonty-crash
here=$(cd "$(dirname "$0")" && pwd)
fleet=$here/../../fleet/fleet.json
api=https://api.cloudflare.com/client/v4/accounts/$account/workers
# the token goes to curl on its input, never on a command line
cf() { printf 'header = "Authorization: Bearer %s"\n' "$(tr -d '[:space:]' < "$token")" | curl --silent --show-error --max-time 120 --config - "$@"; }
ok() { python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get("success") else "Cloudflare refused: %s" % d.get("errors"))'; }

host=$(python3 -c 'import json,sys; u=json.load(open(sys.argv[1]))["crashUrl"]; assert u.startswith("https://"); print(u[8:].rstrip("/"))' "$fleet")
# the object's storage is made once, by the first deploy that has it
made=$(cf "$api/scripts/$name/settings" | python3 -c '
import json, sys
d = json.load(sys.stdin)
print("yes" if d.get("success") and any(b["type"] == "durable_object_namespace" for b in d["result"]["bindings"]) else "")')
metadata=$(python3 -c '
import json, sys
keys = json.load(open(sys.argv[1]))["adminKeys"]
m = {
  "main_module": "crash/worker.js",
  "compatibility_date": "2026-12-01",
  "bindings": [
    {"type": "durable_object_namespace", "name": "REPORTS", "class_name": "Reports"},
    {"type": "plain_text", "name": "ADMIN_KEYS", "text": "\n".join(keys)},
  ],
  "observability": {"enabled": False},
  "logpush": False,
}
if not sys.argv[2]:
  m["migrations"] = {"new_tag": "v1", "new_sqlite_classes": ["Reports"]}
print(json.dumps(m))' "$fleet" "$made")
cf --request PUT "$api/scripts/$name" \
  --form "metadata=$metadata;type=application/json" \
  --form "crash/worker.js=@$here/worker.js;filename=crash/worker.js;type=application/javascript+module" \
  --form "unlock/worker.js=@$here/../unlock/worker.js;filename=unlock/worker.js;type=application/javascript+module" | ok
# no workers.dev address: only its own host
cf --request POST "$api/scripts/$name/subdomain" --header 'Content-Type: application/json' --data '{"enabled":false}' | ok
cf --request PUT "$api/domains" --header 'Content-Type: application/json' \
  --data "{\"hostname\":\"$host\",\"service\":\"$name\",\"zone_id\":\"$zone\",\"environment\":\"production\"}" | ok
echo "deployed $name at https://$host"
