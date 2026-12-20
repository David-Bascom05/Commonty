#!/usr/bin/env bash
# The users Worker's build (core/accounts/worker.nix, the accounts-worker
# check's output) uploaded to commonty-users as it is, keeping every binding,
# secret, Durable Object and route it has, as core/control/worker/deploy.sh
# does. It then asks until the Durable Object answers with the new code: a
# shared namespace's gate (`POST /v1/content/gate`) is a route only it has.
#   core/accounts/worker/deploy.sh <account id> <token file> <build dir>
set -euo pipefail
account=$1 token=$2 build=$3
name=commonty-users
api=https://api.cloudflare.com/client/v4/accounts/$account/workers/scripts/$name
# the token goes to curl on its input, never on a command line
cf() { printf 'header = "Authorization: Bearer %s"\n' "$(tr -d '[:space:]' < "$token")" | curl --silent --show-error --max-time 300 --config - "$@"; }
ok() { python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get("success") else "Cloudflare refused: %s" % d.get("errors"))'; }

settings=$(cf "$api/settings")
# the storage Worker's key and where it answers (allowance checks: a box
# shows its boxes-list entry, checked against the current list), from
# fleet.json, whatever the Worker had
fleet=$(dirname "$0")/../../../fleet/fleet.json
storage_key=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["storageWorkerKey"])' "$fleet")
storage_url=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["storageUrl"])' "$fleet")
metadata=$(printf '%s' "$settings" | STORAGE_KEY=$storage_key STORAGE_URL=$storage_url python3 -c '
import json, os, sys
s = json.load(sys.stdin)["result"]
bindings = [b for b in s["bindings"] if b["type"] != "secret_text"]
bindings = [b for b in bindings if b.get("name") not in ("STORAGE_WORKER_KEY", "STORAGE_URL")]
bindings.append({"type": "plain_text", "name": "STORAGE_WORKER_KEY", "text": os.environ["STORAGE_KEY"]})
bindings.append({"type": "plain_text", "name": "STORAGE_URL", "text": os.environ["STORAGE_URL"]})
print(json.dumps({
  "main_module": "index.js",
  "compatibility_date": s.get("compatibility_date") or "2026-11-01",
  "bindings": bindings,
  "keep_bindings": ["secret_text"],
  # no request logs kept: Workers Logs and Logpush off
  "observability": {"enabled": False},
  "logpush": False,
}))')
form=(--form "metadata=$metadata;type=application/json")
for f in "$build"/*; do
  base=$(basename "$f")
  case "$base" in
    *.js) form+=(--form "$base=@$f;filename=$base;type=application/javascript+module") ;;
    *.wasm) form+=(--form "$base=@$f;filename=$base;type=application/wasm") ;;
  esac
done
url=${USERS_URL:-https://users.commonty.org}
# a namespace that is no one's: the new code refuses it (409), the old has no route (404)
probe='{"record":"'$(printf '0%.0s' $(seq 64))'","service":"photos","thing":"'$(printf '0%.0s' $(seq 64))'","challenge":"'$(printf '0%.0s' $(seq 64))'"}'
live=
for attempt in 1 2 3; do
  cf --request PUT "$api" "${form[@]}" | ok
  echo "uploaded $name (attempt $attempt); waiting for its Durable Object"
  for _ in $(seq 1 24); do
    code=$(curl --silent --output /dev/null --write-out '%{http_code}' --max-time 10 -X POST --data "$probe" "$url/v1/content/gate" || true)
    if [ "$code" != 404 ] && [ "$code" != 000 ] && [ "${code:0:1}" != 5 ]; then live=1; break 2; fi
    sleep 5
  done
done
[ -n "$live" ] || { echo "the Durable Object never answered the new routes" >&2; exit 1; }
echo "deployed $name: content routes answer"
