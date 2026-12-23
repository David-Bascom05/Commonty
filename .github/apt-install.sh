#!/usr/bin/env bash
# apt-install.sh <package>...: apt-update.sh, then the packages, a stalled or
# slow mirror costing seconds and not the job (docs/design/ci.md, apt).
# APT_CACHE: a folder of .deb files an earlier run kept. apt itself takes a
# file in its own folder on its size alone, so one is handed to it only when
# its SHA-256 is the one the signed index says; afterwards the folder holds
# what this run used.
set -euo pipefail
archives=${APT_ARCHIVES:-/var/cache/apt/archives}
limit=${APT_LIMIT:-120}
bash "$(dirname "$0")/apt-update.sh"
# "'url' file size SHA256:hex" for each .deb apt would fetch
wanted=$(sudo apt-get install -y -qq --print-uris -o Acquire::ForceHash=SHA256 "$@" | sed -n "s/^'[^']*' \([^ ]*\.deb\) [0-9]* SHA256:\([0-9a-f]*\)$/\1 \2/p")
total=0 kept=0
if [ -n "${APT_CACHE:-}" ]; then
  while read -r file sum; do
    [ -n "$file" ] || continue
    total=$((total + 1))
    if [ -f "$APT_CACHE/$file" ] && echo "$sum  $APT_CACHE/$file" | sha256sum -c --status; then
      sudo cp "$APT_CACHE/$file" "$archives/$file"
      kept=$((kept + 1))
    fi
  done <<<"$wanted"
  echo "apt: $kept of $total packages from the cache"
fi
# what one attempt fetched, or half fetched, the next does not fetch again
fetch() { sudo timeout "$1" apt-get install -y --download-only "${@:2}"; }
if ! fetch "$limit" "$@"; then
  echo "::warning::apt-get was slow or failed; the next mirror first"
  etc=${APT_ETC:-/etc/apt}
  [ ! -f "$etc/apt-mirrors.txt" ] || sudo sed -i '/azure\./s/priority:[0-9]*/priority:9/' "$etc/apt-mirrors.txt"
  fetch $((limit * 2)) "$@" || fetch $((limit * 5)) "$@"
fi
if [ -n "${APT_CACHE:-}" ]; then
  mkdir -p "$APT_CACHE"
  rm -f "$APT_CACHE"/*.deb
  while read -r file sum; do
    [ -n "$file" ] && [ -f "$archives/$file" ] && cp "$archives/$file" "$APT_CACHE/$file"
  done <<<"$wanted" || true
  du -sh "$APT_CACHE" | sed 's/^/apt: the cache holds /'
fi
sudo apt-get install -y "$@"
