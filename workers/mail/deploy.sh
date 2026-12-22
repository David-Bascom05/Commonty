#!/usr/bin/env bash
# The mail Worker's code uploaded to commonty-mail-v2 as it is here, keeping
# every binding and secret it has (docs/internal/mail.md); with a VAPID key
# file, its secret PUSH_VAPID set first.
#   workers/mail/deploy.sh <account id> <token file> [vapid jwk file]
set -euo pipefail
account=$1 token=$2 vapid=${3:-}
name=commonty-mail-v2
here=$(dirname "$0")
api=https://api.cloudflare.com/client/v4/accounts/$account/workers/scripts/$name
# the token goes to curl on its input, never on a command line
cf() { printf 'header = "Authorization: Bearer %s"\n' "$(tr -d '[:space:]' < "$token")" | curl --silent --show-error --max-time 120 --config - "$@"; }
ok() { python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d.get("success") else "Cloudflare refused: %s" % d.get("errors"))'; }

if [ -n "$vapid" ]; then
  # the secret on curl's input too
  # curl's input carries the token: the secret goes through a pipe of its own
  cf --request PUT "$api/secrets" --header 'Content-Type: application/json' \
    --data @<(python3 -c 'import json,sys; print(json.dumps({"name": "PUSH_VAPID", "text": open(sys.argv[1]).read().strip(), "type": "secret_text"}))' "$vapid") | ok
fi

# what it has now, secrets kept by name
settings=$(cf "$api/settings")
metadata=$(printf '%s' "$settings" | python3 -c '
import json, sys
s = json.load(sys.stdin)["result"]
bindings = [b for b in s["bindings"] if b["type"] != "secret_text"]
print(json.dumps({
  "main_module": "mail/worker.js",
  "compatibility_date": s.get("compatibility_date") or "2026-12-01",
  "bindings": bindings,
  "keep_bindings": ["secret_text"],
  # no request logs kept: Workers Logs and Logpush off
  "observability": {"enabled": False},
  "logpush": False,
}))')
cf --request PUT "$api" --form "metadata=$metadata;type=application/json" \
  --form "mail/worker.js=@$here/worker.js;filename=mail/worker.js;type=application/javascript+module" \
  --form "mail/arc.js=@$here/arc.js;filename=mail/arc.js;type=application/javascript+module" \
  --form "mail/push.js=@$here/push.js;filename=mail/push.js;type=application/javascript+module" \
  --form "status/beat.js=@$here/../status/beat.js;filename=status/beat.js;type=application/javascript+module" \
  --form "status/types.js=@$here/../status/types.js;filename=status/types.js;type=application/javascript+module" | ok
echo "deployed $name"
