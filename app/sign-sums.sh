#!/usr/bin/env bash
# Write and sign a release's SHA256SUMS (docs/internal/releases.md, step 6):
# every file commonty.org offers, the Mac disk images included, signed
# offline with the app's update key, the trusted comment naming the file and
# the version. commonty.org refuses a release from SUMS_SINCE
# (workers/site/release.mjs) without it, or with a file it does not name.
#   app/sign-sums.sh <folder of the release's files> 0.N <update key file>
set -euo pipefail
dir=$1 version=$2 key=$3
[[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || { echo "not a version: $version" >&2; exit 1; }
v=$version.0
# the names workers/site/release.mjs offers, from SUMS_SINCE on
files=("Commonty_${v}_amd64.AppImage" "Commonty_${v}_amd64.deb" "Commonty_${v}_x64-setup.exe"
  "Commonty_${v}_x64_en-US.msi" "Commonty_${v}_aarch64.dmg" "Commonty_${v}_x64.dmg" "commonty-${version}.apk")
cd "$dir"
for f in "${files[@]}"; do [ -f "$f" ] || { echo "missing $f" >&2; exit 1; }; done
sha256sum "${files[@]}" > SHA256SUMS
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
(umask 077 && base64 -d "$key" > "$tmp/update.minisign")
minisign -S -s "$tmp/update.minisign" -m SHA256SUMS -x "$tmp/SHA256SUMS.minisig" \
  -t "timestamp:$(date +%s)	file:SHA256SUMS	version:$v"
base64 -w0 "$tmp/SHA256SUMS.minisig" > SHA256SUMS.sig
echo "signed SHA256SUMS for $version: upload SHA256SUMS and SHA256SUMS.sig to app-v$version"
