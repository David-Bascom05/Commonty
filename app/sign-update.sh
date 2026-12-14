#!/usr/bin/env bash
# Offline, on the admin's laptop: sign one updater package of an app release
# with the update key, once GitHub has passed every required check on the
# commit it was built from (docs/internal/releases.md, App releases).
#   app/sign-update.sh <package> <0.N> <commit>
# Writes <package>.minisig and <package>.sig beside it. The trusted comment
# names the version, which the app requires, and the commit.
set -euo pipefail
[ "$#" -eq 3 ] || { echo "usage: $0 <package> <0.N> <commit>" >&2; exit 2; }
package=$1
version=$2
rev=$3
[[ $version =~ ^0\.[1-9][0-9]*$ ]] || { echo "the version is 0.N" >&2; exit 1; }
[ ! -e "$package.minisig" ] && [ ! -e "$package.sig" ] || { echo "$package is signed already" >&2; exit 1; }
repo=$(git rev-parse --show-toplevel)
keys=${COMMONTY_KEYS:-$HOME/.config/commonty-os/keys}
tools() { nix shell --inputs-from "$repo" nixpkgs#minisign -c "$@"; }

# pending, failed or missing checks refuse; the key is not read before this
"${COMMONTY:-commonty}" checks "$rev"

# Tauri's key file is a minisign secret key in base64, with an empty
# password: given on stdin, so the script runs without a terminal
echo | tools minisign -S -s <(base64 -d "$keys/app-update") -m "$package" -x "$package.minisig" \
  -t "timestamp:$(date +%s)	file:$(basename "$package")	version:$version.0	rev:$rev"
# checked against the update key the app holds
pub=$(python3 -c 'import json,sys,base64; print(base64.b64decode(json.load(open(sys.argv[1]))["plugins"]["updater"]["pubkey"]).decode().splitlines()[1])' \
  "$repo/app/tauri/tauri.conf.json")
tools minisign -V -P "$pub" -m "$package" -x "$package.minisig" -q
base64 -w0 "$package.minisig" > "$package.sig"
echo "signed $package: version $version.0, commit $rev" >&2
