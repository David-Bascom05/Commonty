#!/usr/bin/env bash
# Write and sign a release's SHA256SUMS (docs/internal/releases.md, step 6):
# every file commonty.org offers, the Mac disk images included, signed
# offline with the app's update key, the trusted comment naming the file and
# the version. commonty.org refuses a release from SUMS_SINCE
# (workers/site/release.mjs) without it, or with a file it does not name.
#
# Nothing is signed blind. Each file with an updater signature (<file>.sig)
# must verify with the update key's public half (app/tauri/tauri.conf.json)
# for exactly that file and version; the disk images, which nothing signs,
# must match the SHA-256 GitHub recorded for the asset CI uploaded to the
# release. The list, sizes and hashes are shown, and signing waits for "y".
#   app/sign-sums.sh <folder of the release's files> 0.N <update key file>
set -euo pipefail
dir=$1 version=$2 key=$3
here=$(cd "$(dirname "$0")" && pwd)
repo=David-Bascom05/Commonty
[[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || { echo "not a version: $version" >&2; exit 1; }
v=$version.0
# the names workers/site/release.mjs offers, from SUMS_SINCE on
files=("Commonty_${v}_amd64.AppImage" "Commonty_${v}_amd64.deb" "Commonty_${v}_x64-setup.exe"
  "Commonty_${v}_x64_en-US.msi" "Commonty_${v}_aarch64.dmg" "Commonty_${v}_x64.dmg" "commonty-${version}.apk")
# the public key, as Tauri keeps it (the minisign file in base64); a test
# may name another
pubkey=${COMMONTY_UPDATE_PUBKEY:-$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["plugins"]["updater"]["pubkey"])' "$here/tauri/tauri.conf.json")}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf '%s' "$pubkey" | base64 -d > "$tmp/update.pub"

cd "$dir"
for f in "${files[@]}"; do [ -f "$f" ] || { echo "missing $f" >&2; exit 1; }; done
for f in "${files[@]}"; do
  if [ -f "$f.sig" ]; then
    base64 -d "$f.sig" > "$tmp/one.minisig"
    comment=$(minisign -V -Q -p "$tmp/update.pub" -m "$f" -x "$tmp/one.minisig") ||
      { echo "$f: not signed with the update key" >&2; exit 1; }
    case "$comment" in
      *"file:$f	version:$v"*) ;;
      *) echo "$f: its signature names \"$comment\", not $f $v" >&2; exit 1 ;;
    esac
  elif [[ $f == *.dmg ]]; then
    recorded=$(gh api "repos/$repo/releases/tags/app-v$version" --jq ".assets[] | select(.name == \"$f\") | .digest")
    [[ $recorded =~ ^sha256:[0-9a-f]{64}$ ]] || { echo "$f: GitHub has no SHA-256 for it on app-v$version" >&2; exit 1; }
    [ "sha256:$(sha256sum "$f" | cut -d' ' -f1)" = "$recorded" ] ||
      { echo "$f: not the file CI uploaded to app-v$version" >&2; exit 1; }
  else
    echo "$f has no updater signature" >&2
    exit 1
  fi
done

sha256sum "${files[@]}" > "$tmp/SHA256SUMS"
echo "SHA256SUMS for $version:"
for f in "${files[@]}"; do
  printf '  %12s  %s\n' "$(stat -c %s "$f")" "$(grep -F "  $f" "$tmp/SHA256SUMS")"
done
read -r -p "Sign this with the update key? [y/N] " answer
[ "$answer" = y ] || { echo "not signed" >&2; exit 1; }
cp "$tmp/SHA256SUMS" SHA256SUMS
(umask 077 && base64 -d "$key" > "$tmp/update.minisign")
minisign -S -s "$tmp/update.minisign" -m SHA256SUMS -x "$tmp/SHA256SUMS.minisig" \
  -t "timestamp:$(date +%s)	file:SHA256SUMS	version:$v"
base64 -w0 "$tmp/SHA256SUMS.minisig" > SHA256SUMS.sig
echo "signed SHA256SUMS for $version: upload SHA256SUMS and SHA256SUMS.sig to app-v$version"
