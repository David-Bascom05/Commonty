#!/usr/bin/env bash
# The users Worker's build (core/accounts/worker.nix, the accounts-worker
# check's output) uploaded to commonty-users as it is, keeping every binding,
# secret, Durable Object and route it has, as core/control/worker/deploy.sh
# does. Each upload is named (VERSION) and the script waits until the
# Durable Object itself answers that name at /v1/version: one already running
# keeps the code it started with until it restarts. The upload is made again
# when the new name is not seen within two minutes.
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
version="$(cat "$build"/*.wasm | sha256sum | cut -c1-16)-$(date +%s)"
metadata=$(printf '%s' "$settings" | STORAGE_KEY=$storage_key STORAGE_URL=$storage_url python3 -c '
import json, os, sys
s = json.load(sys.stdin)["result"]
ours = {"VERSION": sys.argv[1], "STORAGE_WORKER_KEY": os.environ["STORAGE_KEY"], "STORAGE_URL": os.environ["STORAGE_URL"]}
bindings = [b for b in s["bindings"] if b["type"] != "secret_text" and b["name"] not in ours]
bindings += [{"type": "plain_text", "name": k, "text": v} for k, v in ours.items()]
print(json.dumps({
  "main_module": "index.js",
  "compatibility_date": s.get("compatibility_date") or "2026-11-01",
  "bindings": bindings,
  "keep_bindings": ["secret_text"],
  # no request logs kept: Workers Logs and Logpush off
  "observability": {"enabled": False},
  "logpush": False,
}))' "$version")
form=(--form "metadata=$metadata;type=application/json")
for f in "$build"/*; do
  base=$(basename "$f")
  case "$base" in
    *.js) form+=(--form "$base=@$f;filename=$base;type=application/javascript+module") ;;
    *.wasm) form+=(--form "$base=@$f;filename=$base;type=application/wasm") ;;
  esac
done
url=${USERS_URL:-https://users.commonty.org}
live=
for attempt in 1 2 3; do
  cf --request PUT "$api" "${form[@]}" | ok
  echo "uploaded $name $version (attempt $attempt); waiting for its Durable Object"
  for _ in $(seq 1 24); do
    if [ "$(curl --silent --max-time 10 "$url/v1/version" || true)" = "$version" ]; then
      live=1
      break 2
    fi
    sleep 5
  done
done
[ -n "$live" ] || { echo "the Durable Object never answered $version" >&2; exit 1; }
echo "deployed $name: the Durable Object runs $version"
