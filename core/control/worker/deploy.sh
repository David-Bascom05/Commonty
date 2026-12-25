#!/usr/bin/env bash
# The controller Worker's build (core/control/worker.nix, the control-worker
# check's output) uploaded to commonty-controller as it is, keeping every
# binding, secret, Durable Object and route it has, as workers/mail/deploy.sh
# does. With an OIDC key file (PKCS#8 DER, base64), its secret OIDC_KEY is set
# first; with --oidc-domain, oidc.<zone> is attached as a custom domain.
#   core/control/worker/deploy.sh <account id> <token file> <build dir> [oidc key file] [--oidc-domain <zone id>]
# Each upload is named (VERSION) and the script waits until the Durable
# Object itself answers that name at /v2/version: one already running keeps
# the code it started with until it restarts, which can reach it a while
# after the upload (a request sent at once could meet the old code). The
# upload is made again when the new name is not seen within two minutes.
set -euo pipefail
account=$1 token=$2 build=$3
key=${4:-}
zone=
if [ "${5:-}" = --oidc-domain ]; then zone=$6; fi
name=commonty-controller
api=https://api.cloudflare.com/client/v4/accounts/$account/workers/scripts/$name
# the token goes to curl on its input, never on a command line
cf() { printf 'header = "Authorization: Bearer %s"\n' "$(tr -d '[:space:]' < "$token")" | curl --silent --show-error --max-time 300 --config - "$@"; }
ok() { python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get("success") else "Cloudflare refused: %s" % d.get("errors"))'; }

if [ -n "$key" ] && [ "$key" != --oidc-domain ]; then
  cf --request PUT "$api/secrets" --header 'Content-Type: application/json' \
    --data @<(python3 -c 'import json,sys; print(json.dumps({"name": "OIDC_KEY", "text": open(sys.argv[1]).read().strip(), "type": "secret_text"}))' "$key") | ok
fi

# the KV namespace the routes snapshot lives in (fallback.rs): made once
kvapi=https://api.cloudflare.com/client/v4/accounts/$account/storage/kv/namespaces
routes_kv=$(cf "$kvapi?per_page=100" | python3 -c 'import json,sys; print(next((n["id"] for n in json.load(sys.stdin)["result"] if n["title"] == "commonty-controller-routes"), ""))')
if [ -z "$routes_kv" ]; then
  routes_kv=$(cf --request POST "$kvapi" --header 'Content-Type: application/json' --data '{"title":"commonty-controller-routes"}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["id"])')
fi
# what it has now: bindings (secrets kept by name), compatibility date
settings=$(cf "$api/settings")
version="$(cat "$build"/*.wasm | sha256sum | cut -c1-16)-$(date +%s)"
metadata=$(printf '%s' "$settings" | python3 -c '
import json, sys
s = json.load(sys.stdin)["result"]
# the objects asked how their service is (docs/design/uptime.md)
asked = [("SIGN_IN", "Users", "commonty-users"), ("MAIL_QUEUE", "Hold", "commonty-mail-v2"), ("BOX_LIST", "Storage", "commonty-os-storage")]
ours = ("VERSION", "ROUTES") + tuple(name for name, _, _ in asked)
bindings = [b for b in s["bindings"] if b["type"] != "secret_text" and b["name"] not in ours]
bindings += [{"type": "durable_object_namespace", "name": n, "class_name": c, "script_name": w} for n, c, w in asked]
bindings.append({"type": "plain_text", "name": "VERSION", "text": sys.argv[1]})
bindings.append({"type": "kv_namespace", "name": "ROUTES", "namespace_id": sys.argv[2]})
print(json.dumps({
  "main_module": "index.js",
  "compatibility_date": s.get("compatibility_date") or "2026-11-01",
  "bindings": bindings,
  "keep_bindings": ["secret_text"],
  # no request logs kept: Workers Logs and Logpush off
  "observability": {"enabled": False},
  "logpush": False,
}))' "$version" "$routes_kv")
form=(--form "metadata=$metadata;type=application/json")
for f in "$build"/*; do
  base=$(basename "$f")
  case "$base" in
    *.js) form+=(--form "$base=@$f;filename=$base;type=application/javascript+module") ;;
    *.wasm) form+=(--form "$base=@$f;filename=$base;type=application/wasm") ;;
  esac
done
url=${CONTROLLER_URL:-https://controller.commonty.org}
live=
for attempt in 1 2 3; do
  cf --request PUT "$api" "${form[@]}" | ok
  echo "uploaded $name $version (attempt $attempt); waiting for its Durable Object"
  for _ in $(seq 1 24); do
    if [ "$(curl --silent --max-time 10 "$url/v2/version" || true)" = "$version" ]; then
      live=1
      break 2
    fi
    sleep 5
  done
done
[ -n "$live" ] || { echo "the Durable Object never answered $version" >&2; exit 1; }
echo "deployed $name: the Durable Object runs $version"

if [ -n "$zone" ]; then
  cf --request PUT "https://api.cloudflare.com/client/v4/accounts/$account/workers/domains" \
    --header 'Content-Type: application/json' \
    --data "{\"hostname\":\"oidc.commonty.org\",\"service\":\"$name\",\"environment\":\"production\",\"zone_id\":\"$zone\"}" | ok
  echo "oidc.commonty.org attached"
fi
