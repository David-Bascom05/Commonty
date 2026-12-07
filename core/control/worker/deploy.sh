#!/usr/bin/env bash
# The controller Worker's build (core/control/worker.nix, the control-worker
# check's output) uploaded to commonty-controller as it is, keeping every
# binding, secret, Durable Object and route it has, as workers/mail/deploy.sh
# does. With an OIDC key file (PKCS#8 DER, base64), its secret OIDC_KEY is set
# first; with --oidc-domain, oidc.<zone> is attached as a custom domain.
#   core/control/worker/deploy.sh <account id> <token file> <build dir> [oidc key file] [--oidc-domain <zone id>]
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

# what it has now: bindings (secrets kept by name), compatibility date
settings=$(cf "$api/settings")
metadata=$(printf '%s' "$settings" | python3 -c '
import json, sys
s = json.load(sys.stdin)["result"]
bindings = [b for b in s["bindings"] if b["type"] != "secret_text"]
print(json.dumps({
  "main_module": "index.js",
  "compatibility_date": s.get("compatibility_date") or "2026-11-01",
  "bindings": bindings,
  "keep_bindings": ["secret_text"],
}))')
form=(--form "metadata=$metadata;type=application/json")
for f in "$build"/*; do
  base=$(basename "$f")
  case "$base" in
    *.js) form+=(--form "$base=@$f;filename=$base;type=application/javascript+module") ;;
    *.wasm) form+=(--form "$base=@$f;filename=$base;type=application/wasm") ;;
  esac
done
cf --request PUT "$api" "${form[@]}" | ok
echo "deployed $name"

if [ -n "$zone" ]; then
  cf --request PUT "https://api.cloudflare.com/client/v4/accounts/$account/workers/domains" \
    --header 'Content-Type: application/json' \
    --data "{\"hostname\":\"oidc.commonty.org\",\"service\":\"$name\",\"environment\":\"production\",\"zone_id\":\"$zone\"}" | ok
  echo "oidc.commonty.org attached"
fi
