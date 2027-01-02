#!/usr/bin/env bash
# Offline, on the admin's laptop, from the repository's root: the APKs of an
# app release, for phones and for TVs whose Android is 32-bit, built here by Nix from exactly <commit> (a commit on main that
# passed every required check on GitHub), signed with the APK key, then with
# the update key for its version (docs/internal/releases.md, App releases).
# No APK from elsewhere is signed. The tools come from the repository's own
# pinned nixpkgs.
#   app/android/sign-release.sh <0.N or 0.N.P> <commit>
# Writes commonty-<version>.apk, commonty-<version>-tv32.apk and a .sig of each here, and
# prints their entries for update.json's platforms.
set -euo pipefail
[ "$#" -eq 2 ] || { echo "usage: $0 <0.N or 0.N.P> <commit>" >&2; exit 2; }
version=$1
rev=$2
[[ $version =~ ^0\.[1-9][0-9]*(\.[1-9][0-9]*)?$ ]] || { echo "the version is 0.N, or 0.N.P for a patch" >&2; exit 1; }
# the whole number the app and its files carry: 0.14 is 0.14.0, a patch has its own
case $version in *.*.*) semver=$version;; *) semver=$version.0;; esac
[[ $rev =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] || { echo "the commit is a full id" >&2; exit 1; }
repo=$(git rev-parse --show-toplevel)
keys=${COMMONTY_KEYS:-$HOME/.config/commonty-os/keys}
for apk in "commonty-$version.apk" "commonty-$version-tv32.apk"; do
  [ ! -e "$apk" ] && [ ! -e "$apk.minisig" ] && [ ! -e "$apk.sig" ] || { echo "$apk is here already" >&2; exit 1; }
done
tools() { nix shell --inputs-from "$repo" nixpkgs#apksigner nixpkgs#minisign nixpkgs#openssl -c "$@"; }
# before anything is built or any key read: a commit GitHub has not passed is never released
"${COMMONTY:-commonty}" checks "$rev"

# `$1` the file, `$2` the flake's package, `$3` its platform in update.json
sign() {
  local apk=$1 out unsigned want pub
  # built from the commit's own tree, not from this checkout's files
  out=$(nix build --no-link --print-out-paths "git+file://$repo?rev=$rev#$2")
  unsigned=$out/commonty.apk
  echo "$apk unsigned, built from $rev: $(sha256sum < "$unsigned" | cut -d' ' -f1)" >&2

  tools apksigner sign --key "$keys/apk-release.pk8" --cert "$keys/apk-release.x509.pem" \
    --v1-signing-enabled false --v2-signing-enabled true --v3-signing-enabled true \
    --out "$apk" "$unsigned"
  # signed by the key whose certificate the repository holds
  want=$(tools openssl x509 -in "$repo/app/android/release.x509.pem" -outform DER | sha256sum | cut -d' ' -f1)
  tools apksigner verify --print-certs "$apk" | grep -qi "SHA-256 digest: $want" \
    || { echo "$apk is not signed with app/android/release.x509.pem's key" >&2; exit 1; }

  # Tauri's key file is a minisign secret key in base64, with an empty
  # password: given on stdin, so the script runs without a terminal. The
  # trusted comment names the version, which the app requires, and the commit
  echo | tools minisign -S -s <(base64 -d "$keys/app-update") -m "$apk" -x "$apk.minisig" \
    -t "timestamp:$(date +%s)	file:$apk	version:$semver	rev:$rev"
  # checked against the update key the app holds
  pub=$(python3 -c 'import json,sys,base64; print(base64.b64decode(json.load(open(sys.argv[1]))["plugins"]["updater"]["pubkey"]).decode().splitlines()[1])' \
    "$repo/app/tauri/tauri.conf.json")
  tools minisign -V -P "$pub" -m "$apk" -x "$apk.minisig" -q
  base64 -w0 "$apk.minisig" > "$apk.sig"
  printf '"%s": { "url": "https://github.com/David-Bascom05/Commonty/releases/download/app-v%s/%s", "signature": "%s" }\n' \
    "$3" "$version" "$apk" "$(cat "$apk.sig")"
}
sign "commonty-$version.apk" android-apk android-aarch64
sign "commonty-$version-tv32.apk" android-tv-apk android-armv7
