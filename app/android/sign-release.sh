#!/usr/bin/env bash
# Offline, on the admin's laptop, from the repository's root: the APK of an
# app release prepared with the APK key, then validated before the update key authorizes
# its version, as the other systems' packages are (docs/internal/releases.md,
# App releases). The tools come from the repository's own pinned nixpkgs.
#   app/android/sign-release.sh <unsigned.apk> <0.N>
# Writes commonty-0.N.apk for release validation. It does not authorize publication.
set -euo pipefail
unsigned=$1
version=$2
[[ $version =~ ^0\.[1-9][0-9]*$ ]] || { echo "the version is 0.N" >&2; exit 1; }
repo=$(git rev-parse --show-toplevel)
keys=${COMMONTY_KEYS:-$HOME/.config/commonty-os/keys}
apk=commonty-$version.apk
[ ! -e "$apk" ] || { echo "$apk is here already" >&2; exit 1; }
tools() { nix shell --inputs-from "$repo" nixpkgs#apksigner nixpkgs#minisign nixpkgs#openssl -c "$@"; }

# compare with the APK a build machine made from the same commit
echo "unsigned: $(sha256sum < "$unsigned" | cut -d' ' -f1)" >&2

tools apksigner sign --key "$keys/apk-release.pk8" --cert "$keys/apk-release.x509.pem" \
  --v1-signing-enabled false --v2-signing-enabled true --v3-signing-enabled true \
  --out "$apk" "$unsigned"
# signed by the key whose certificate the repository holds
want=$(tools openssl x509 -in "$repo/app/android/release.x509.pem" -outform DER | sha256sum | cut -d' ' -f1)
tools apksigner verify --print-certs "$apk" | grep -qi "SHA-256 digest: $want" \
  || { echo "$apk is not signed with app/android/release.x509.pem's key" >&2; exit 1; }

# APK signing changes its bytes. Validate this final APK, then separately
# authorize it with the app update key. Rebuilding/re-signing after validation
# would require new evidence; the updater also verifies the exact final bytes.
printf 'Prepared %s. Validate this exact APK, then run:\n' "$apk" >&2
printf 'app/sign-update.sh %q %q android-aarch64 VALIDATION.json POLICY.json\n' "$apk" "$version" >&2
