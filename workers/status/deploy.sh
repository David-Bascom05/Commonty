#!/usr/bin/env bash
# Deploy the status page: build its static files, upload them with the Worker,
# its object and its bindings, run it every five minutes, and answer on
# status.commonty.org
#   workers/status/deploy.sh <account id> <zone id> <token file>
# PROBES_FILE: a JSON file, place to the public key its outside check signs with
# (workers/status/probe.mjs --new-key). STATUS_MAIL_TO: where an error with no
# kind is mailed (none: no mail)
set -euo pipefail
account=$1 zone=$2 token=$3
name=commonty-status
host=status.commonty.org
here=$(cd "$(dirname "$0")" && pwd)
api=https://api.cloudflare.com/client/v4
# the token goes to curl on its input, never on a command line
cf() { printf 'header = "Authorization: Bearer %s"\n' "$(tr -d '[:space:]' < "$token")" | curl --silent --show-error --max-time 60 --config - "$@"; }
ok() { python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get("success") else "Cloudflare refused: %s" % d.get("errors"))'; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
node "$here/build.mjs" "$work/out"
# a new object's class is named once
if cf "$api/accounts/$account/workers/scripts/$name/settings" | python3 -c 'import json,sys; sys.exit(0 if json.load(sys.stdin).get("success") else 1)'; then
  first=
else
  first=1
fi
FIRST=$first node "$here/settings.mjs" > "$work/settings.json"
node "$here/../site/upload.mjs" "$work/out" "$account" "$name" "$token" "$work/settings.json"

cf --request PUT "$api/accounts/$account/workers/scripts/$name/schedules" --header 'Content-Type: application/json' --data '[{"cron":"*/5 * * * *"}]' | ok
# the host, as the Worker's own domain: Cloudflare makes its record
cf --request PUT "$api/accounts/$account/workers/domains" --header 'Content-Type: application/json' \
  --data "{\"environment\":\"production\",\"hostname\":\"$host\",\"service\":\"$name\",\"zone_id\":\"$zone\"}" | ok
echo "deployed $name on $host"
