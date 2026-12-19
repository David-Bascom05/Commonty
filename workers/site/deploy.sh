#!/usr/bin/env bash
# Deploy commonty.org: build the site with the newest app release from
# GitHub, upload it as the Worker's static assets, point the apex's DNS at
# Workers (proxied AAAA 100::, replacing the retired front door's tunnel
# CNAME) and route commonty.org/* to it. The asset links Worker's own, more
# specific route keeps its path.
#   workers/site/deploy.sh <account id> <zone id> <token file>
set -euo pipefail
account=$1 zone=$2 token=$3
name=commonty-site
host=commonty.org
here=$(cd "$(dirname "$0")" && pwd)
api=https://api.cloudflare.com/client/v4
# the token goes to curl on its input, never on a command line
cf() { printf 'header = "Authorization: Bearer %s"\n' "$(tr -d '[:space:]' < "$token")" | curl --silent --show-error --max-time 60 --config - "$@"; }
ok() { python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get("success") else "Cloudflare refused: %s" % d.get("errors"))'; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# the release the live site shows: nothing older is deployed over it. Only
# the very first deploy, with no site to ask, says SITE_FIRST_DEPLOY=1
if live=$(curl --silent --fail --max-time 30 "https://$host/version.json"); then
  minimum=$(printf '%s' "$live" | python3 -c 'import json,sys; print(json.load(sys.stdin)["version"])')
elif [ "${SITE_FIRST_DEPLOY:-}" = 1 ]; then
  minimum=0.0
else
  echo "https://$host/version.json did not answer: the live site's release is the floor (SITE_FIRST_DEPLOY=1 for the first deploy only)" >&2
  exit 1
fi
# the newest app release, checked against the app's update key; the files'
# fingerprints are read from what that key signed (release.mjs)
MINIMUM=$minimum node --input-type=module -e "
import { latest } from '$here/release.mjs';
import { readFileSync } from 'node:fs';
const key = JSON.parse(readFileSync('$here/../../app/tauri/tauri.conf.json', 'utf8')).plugins.updater.pubkey;
console.log(JSON.stringify(await latest({ key, minimum: process.env.MINIMUM, log: (m) => console.error(m) })));" > "$work/release.json"
node "$here/build.mjs" "$work/out" "$work/release.json"
node "$here/upload.mjs" "$work/out" "$account" "$name" "$token"

# the apex: a proxied record for the route to answer on
read -r id type content < <(cf "$api/zones/$zone/dns_records?name=$host" | python3 -c '
import json, sys
rs = [r for r in json.load(sys.stdin)["result"] if r["type"] in ("A", "AAAA", "CNAME")]
print(" ".join([rs[0]["id"], rs[0]["type"], rs[0]["content"]]) if rs else "- - -")')
record="{\"type\":\"AAAA\",\"name\":\"$host\",\"content\":\"100::\",\"proxied\":true,\"comment\":\"commonty.org, served by the $name Worker\"}"
if [ "$id" = "-" ]; then
  cf --request POST "$api/zones/$zone/dns_records" --header 'Content-Type: application/json' --data "$record" | ok
elif [ "$type" = CNAME ] && [[ "$content" == *.cfargotunnel.com ]]; then
  # the old front door's tunnel, retired: its address answers 530
  cf --request PUT "$api/zones/$zone/dns_records/$id" --header 'Content-Type: application/json' --data "$record" | ok
  echo "replaced $host's tunnel CNAME ($content) with AAAA 100::"
elif [ "$type" != AAAA ] || [ "$content" != 100:: ]; then
  echo "$host has a $type record to $content: not replaced, the route needs a proxied record" >&2
  exit 1
fi

pattern="$host/*"
route="{\"pattern\":\"$pattern\",\"script\":\"$name\"}"
rid="" script=""
read -r rid script < <(cf "$api/zones/$zone/workers/routes" | python3 -c 'import json,sys; print(next((r["id"] + " " + str(r.get("script")) for r in json.load(sys.stdin)["result"] if r["pattern"] == sys.argv[1]), ""))' "$pattern") || true
if [ -z "${rid:-}" ]; then
  cf --request POST "$api/zones/$zone/workers/routes" --header 'Content-Type: application/json' --data "$route" | ok
elif [ "$script" != "$name" ]; then
  cf --request PUT "$api/zones/$zone/workers/routes/$rid" --header 'Content-Type: application/json' --data "$route" | ok
fi
echo "deployed $name on $pattern"
