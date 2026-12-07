#!/usr/bin/env bash
# deploy.sh <build dir> <deployment.json>: uploads the control Worker built by
# `nix build .#control-worker`, keeping its secret (CONTROLLER_SEED), cron and
# custom domains, then waits until the Durable Object itself answers with the
# new upload. A Durable Object already running keeps its old code until it
# restarts; the restart after an upload reaches it some seconds to minutes
# later, so a request sent at once can still meet the old code. The upload is
# made again when the new one has not been seen within two minutes.
# The token is read from ~/.config/commonty-os/cloudflare-workers-token and
# handed to curl in a file only this user reads; it is never printed.
set -euo pipefail
build=$1
deployment=$2
account=${CF_ACCOUNT:-dc8a3af40ebd4827dc8f7f77afe1d23e}
script=commonty-controller
url=${CONTROLLER_URL:-https://controller.commonty.org}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf 'header = "Authorization: Bearer %s"\n' "$(cat ~/.config/commonty-os/cloudflare-workers-token)" >"$work/curl"
chmod 600 "$work/curl"
version="$(sha256sum "$build/index_bg.wasm" "$deployment" | sha256sum | cut -c1-16)-$(date +%s)"
python3 - "$deployment" "$version" >"$work/metadata.json" <<'PY'
import json, sys
dep = json.load(open(sys.argv[1]))
print(json.dumps({
    "main_module": "index.js",
    "compatibility_date": "2026-11-01",
    "bindings": [
        {"type": "durable_object_namespace", "name": "CONTROLLER", "class_name": "Controller"},
        {"type": "plain_text", "name": "DEPLOYMENT", "text": json.dumps(dep, separators=(",", ":"))},
        {"type": "plain_text", "name": "VERSION", "text": sys.argv[2]},
        {"type": "service", "name": "USERS", "service": "commonty-users"},
    ],
    "keep_bindings": ["secret_text"],
}))
PY
upload() {
  curl -sf --config "$work/curl" -X PUT \
    "https://api.cloudflare.com/client/v4/accounts/$account/workers/scripts/$script" \
    -F "metadata=<$work/metadata.json;type=application/json" \
    -F "index.js=@$build/index.js;filename=index.js;type=application/javascript+module" \
    -F "index_bg.wasm=@$build/index_bg.wasm;filename=index_bg.wasm;type=application/wasm" |
    python3 -c 'import json,sys; d=json.load(sys.stdin); sys.exit(0 if d["success"] else 1)'
}
for attempt in 1 2 3; do
  upload
  echo "uploaded $version (attempt $attempt); waiting for the Durable Object"
  for _ in $(seq 1 24); do
    if [ "$(curl -s --max-time 10 "$url/v2/version" || true)" = "$version" ]; then
      echo "live: $version"
      exit 0
    fi
    sleep 5
  done
done
echo "the Durable Object never answered $version" >&2
exit 1
