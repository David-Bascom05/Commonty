#!/usr/bin/env bash
# WireGuard's Wintun, the driver under the private networks on Windows, as it
# is signed and published at wintun.net: fetched when the app is built, never
# kept in this repository. Its licence allows it to be passed on unchanged
# beside a program that uses it by wintun.h alone, so it is not repacked,
# stripped or signed anew, and its licence goes with it.
#   wintun.sh <folder>    puts wintun.dll and wintun-LICENSE.txt there
set -euo pipefail
version=0.14.1
zip_sha=07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51
# src/place.rs holds the program to the same file
dll_sha=e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce

to=$(cd "$1" && pwd)
at=$(mktemp -d)
trap 'rm -rf "$at"' EXIT
is() { python3 -c 'import hashlib, sys; sys.exit(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest() != sys.argv[2])' "$1" "$2" || { echo "$1 is not the pinned one" >&2; exit 1; }; }
curl -sSfL --retry 5 -o "$at/wintun.zip" "https://www.wintun.net/builds/wintun-$version.zip"
is "$at/wintun.zip" "$zip_sha"
# (GitHub's Windows has no unzip)
python3 -m zipfile -e "$at/wintun.zip" "$at"
is "$at/wintun/bin/amd64/wintun.dll" "$dll_sha"
cp "$at/wintun/bin/amd64/wintun.dll" "$to/wintun.dll"
cp "$at/wintun/LICENSE.txt" "$to/wintun-LICENSE.txt"
