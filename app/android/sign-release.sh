#!/usr/bin/env bash
# Offline, on the admin's laptop, from the repository's root: the APK of an
# app release signed with the APK key, then signed with the update key for
# its version once GitHub passed its commit, as the other systems' packages are
# (docs/internal/releases.md, App releases). The tools come from the
# repository's own pinned nixpkgs.
#   app/android/sign-release.sh <unsigned.apk> <0.N> <commit it was built from>
# Writes commonty-0.N.apk and commonty-0.N.apk.sig here, and prints the
# entry for update.json's platforms.
set -euo pipefail
unsigned=$1
version=$2
rev=$3
[[ $version =~ ^0\.[1-9][0-9]*$ ]] || { echo "the version is 0.N" >&2; exit 1; }
repo=$(git rev-parse --show-toplevel)
keys=${COMMONTY_KEYS:-$HOME/.config/commonty-os/keys}
apk=commonty-$version.apk
[ ! -e "$apk" ] || { echo "$apk is here already" >&2; exit 1; }
tools() { nix shell --inputs-from "$repo" nixpkgs#apksigner nixpkgs#openssl -c "$@"; }
# before any key is read: a commit GitHub has not passed is never released
"${COMMONTY:-commonty}" checks "$rev"

# compare with the APK a build machine made from the same commit
echo "unsigned: $(sha256sum < "$unsigned" | cut -d' ' -f1)" >&2

tools apksigner sign --key "$keys/apk-release.pk8" --cert "$keys/apk-release.x509.pem" \
  --v1-signing-enabled false --v2-signing-enabled true --v3-signing-enabled true \
  --out "$apk" "$unsigned"
# signed by the key whose certificate the repository holds
want=$(tools openssl x509 -in "$repo/app/android/release.x509.pem" -outform DER | sha256sum | cut -d' ' -f1)
tools apksigner verify --print-certs "$apk" | grep -qi "SHA-256 digest: $want" \
  || { echo "$apk is not signed with app/android/release.x509.pem's key" >&2; exit 1; }

"$repo/app/sign-update.sh" "$apk" "$version" "$rev"
printf '"android-aarch64": { "url": "https://github.com/David-Bascom05/Commonty/releases/download/app-v%s/%s", "signature": "%s" }\n' \
  "$version" "$apk" "$(cat "$apk.sig")"
