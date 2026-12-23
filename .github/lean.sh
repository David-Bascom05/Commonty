#!/usr/bin/env bash
# elan and the Lean toolchain of the project in the current folder, each from
# its own release, checked against the hash pinned here before it is unpacked.
# Neither is kept in the Actions cache: the toolchain alone is 0.76 GB of the
# 10 the repository is given (docs/design/ci.md, Caches from main)
set -euo pipefail
ELAN_URL=https://github.com/leanprover/elan/releases/download/v4.5.0/elan-x86_64-unknown-linux-gnu.tar.gz
ELAN_SHA256=797beeb1244d07a6887942f85b32b5c03339c5a69adbb24ffa6ca747eb6bd5e4
LEAN=v4.36.0
LEAN_SHA256=2b7ab1ed8b92d2e6abfaf41344823b510064dbc9c0260cac73eb496ab2dea6eb

want=$(tr -d '[:space:]' < lean-toolchain)
if [ "$want" != "leanprover/lean4:$LEAN" ]; then
  echo "::error::lean-toolchain says $want; .github/lean.sh pins $LEAN: change both, with the new hash" >&2
  exit 1
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
get() { # url sha256 file
  curl --proto '=https' --tlsv1.2 --retry 5 -sSfL "$1" -o "$3"
  echo "$2  $3" | sha256sum -c --quiet
}
get "$ELAN_URL" "$ELAN_SHA256" "$tmp/elan.tar.gz"
tar -xzf "$tmp/elan.tar.gz" -C "$tmp"
"$tmp/elan-init" -y --no-modify-path --default-toolchain none
get "https://github.com/leanprover/lean4/releases/download/$LEAN/lean-${LEAN#v}-linux.tar.zst" "$LEAN_SHA256" "$tmp/lean.tar.zst"
# where elan looks for the toolchain lean-toolchain names
to="${ELAN_HOME:-$HOME/.elan}/toolchains/leanprover--lean4---$LEAN"
mkdir -p "$to"
tar --zstd -xf "$tmp/lean.tar.zst" -C "$to" --strip-components=1
