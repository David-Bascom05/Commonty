#!/usr/bin/env bash
# No Worker keeps a box's address (docs/design/addresses.md): the lines that
# read the caller's address are only the ones listed here, each saying what
# it does with it, and every Worker deploys with Workers Logs and Logpush off.
#   no-addresses.sh <checkout>
set -euo pipefail
cd "$1"

# file, and how many code lines there read Cloudflare's CF-Connecting-IP
allowed='
workers/unlock/worker.js 1 tags under the box'"'"'s place, never kept
workers/storage/worker.js 2 the slot ration in memory, the relay voucher (none kept)
core/accounts/worker/src/glue.rs 1 password logins counted per source, in memory
core/control/worker/src/glue.rs 1 join-code and challenge sources, counted in memory only
core/git/box/src/http.rs 1 a box behind its tunnel, rate limits in memory; not a Worker
core/buckets/files/src/boxserve.rs 1 a box behind its tunnel, abuse limits in memory; not a Worker
'
failed=0
readers=0
found=$(grep -rIil 'cf-connecting-ip' --include='*.js' --include='*.mjs' --include='*.rs' --include='*.ts' \
  workers core app 2>/dev/null | grep -v -E '(\.test\.mjs|/serve\.mjs|/tests/|_test\.rs)$|/tests/' | sort || true)
for file in $found; do
  # code lines only: comments name the header too
  n=$(grep -i 'cf-connecting-ip' "$file" | grep -c -v -E '^\s*(//|#|\*)' || true)
  [ "$n" -gt 0 ] || continue
  readers=$((readers + 1))
  want=$(printf '%s\n' "$allowed" | awk -v f="$file" '$1 == f {print $2}')
  if [ -z "$want" ]; then
    echo "$file reads the caller's address $n times and is not on the list (tests/no-addresses.sh)"
    failed=1
  elif [ "$n" != "$want" ]; then
    echo "$file reads the caller's address $n times; the list says $want (tests/no-addresses.sh)"
    failed=1
  fi
done

# every way a Worker is deployed turns Workers Logs and Logpush off
deploys=$(
  {
    find workers core -name wrangler.toml -not -path '*/node_modules/*'
    # a deploy.sh that hands the upload to upload.mjs beside it is judged there
    find workers core -name deploy.sh -not -path '*/node_modules/*' | while read -r f; do
      if [ -f "${f%deploy.sh}upload.mjs" ]; then echo "${f%deploy.sh}upload.mjs"; else echo "$f"; fi
    done
    grep -rl 'api.cloudflare.com/client/v4/accounts/{}/workers/scripts' core/cli/src || true
    # the release train's deploys (fleet/workers.json)
    echo .github/release/workers.py
  } | sort -u
)
for file in $deploys; do
  # a script that uploads through upload.mjs beside it: the settings are there
  # shellcheck disable=SC2016 # the script's own words, not expanded here
  if [ "${file##*/}" = deploy.sh ] && grep -qF 'node "$here/upload.mjs"' "$file"; then
    file=${file%/*}/upload.mjs
  fi
  if ! tr -d ' \n' <"$file" | grep -qiE '(\[observability\]enabled=false|"?observability"?:\{"?enabled"?:(false|False)\})'; then
    echo "$file deploys a Worker without turning Workers Logs off"
    failed=1
  fi
  if ! tr -d ' \n' <"$file" | grep -qiE '(logpush=false|"?logpush"?:(false|False))'; then
    echo "$file deploys a Worker without turning Logpush off"
    failed=1
  fi
done
[ "$failed" = 0 ] && echo "no-addresses: $readers files read addresses as listed; $(echo "$deploys" | wc -w) deploys keep no logs"
exit "$failed"
