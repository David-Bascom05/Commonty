#!/usr/bin/env bash
# The networks' service and its set-up, built one into the other (build.rs),
# and the driver fetched beside the set-up. Run in the app's folder.
#   parts.sh <profile> <folder for wintun.dll and its licence>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
target=../target
built=$target/$([ "$1" = dev ] && echo debug || echo "$1")
bash "$here/wintun.sh" "$2"
cargo build --profile "$1" -p commonty-adapter --bin commonty-network-adapter
mkdir -p "$target/adapter-parts"
cp "$built/commonty-network-adapter.exe" "$2/wintun-LICENSE.txt" "$target/adapter-parts/"
# Windows' own form of the path, for the build script
COMMONTY_ADAPTER_PARTS=$(cd "$target/adapter-parts" && { pwd -W 2>/dev/null || pwd; })
export COMMONTY_ADAPTER_PARTS
cargo build --profile "$1" -p commonty-adapter --bin commonty-network-setup
