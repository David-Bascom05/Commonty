#!/usr/bin/env bash
# Deploy the asset links Worker and its one route, commonty.org's
# /.well-known/assetlinks.json; nothing else of commonty.org goes to it.
#   workers/assetlinks/deploy.sh <account id> <zone id> <token file>
set -euo pipefail
account=$1 zone=$2 token=$3
name=commonty-assetlinks
here=$(dirname "$0")
api=https://api.cloudflare.com/client/v4
# the token goes to curl on its input, never on a command line
cf() { printf 'header = "Authorization: Bearer %s"\n' "$(tr -d '[:space:]' < "$token")" | curl --silent --show-error --max-time 60 --config - "$@"; }
ok() { python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get("success") else "Cloudflare refused: %s" % d.get("errors"))'; }

cf --request PUT "$api/accounts/$account/workers/scripts/$name" \
  --form 'metadata={"main_module":"worker.js","compatibility_date":"2026-11-01"};type=application/json' \
  --form "worker.js=@$here/worker.js;filename=worker.js;type=application/javascript+module" | ok
pattern=commonty.org/.well-known/assetlinks.json
route="{\"pattern\":\"$pattern\",\"script\":\"$name\"}"
# the route's id, and the script it goes to now
read -r id script < <(cf "$api/zones/$zone/workers/routes" | python3 -c 'import json,sys; print(next((r["id"] + " " + str(r.get("script")) for r in json.load(sys.stdin)["result"] if r["pattern"] == sys.argv[1]), ""))' "$pattern") || true
if [ -z "${id:-}" ]; then
  cf --request POST "$api/zones/$zone/workers/routes" --header 'Content-Type: application/json' --data "$route" | ok
elif [ "$script" != "$name" ]; then
  cf --request PUT "$api/zones/$zone/workers/routes/$id" --header 'Content-Type: application/json' --data "$route" | ok
fi
echo "deployed $name on $pattern"
