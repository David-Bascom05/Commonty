#!/usr/bin/env bash
# Extract only the committed pure update policy; never mutate the source tree.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=${1:-$here/../..}
rev=$(git -C "$repo" rev-parse "${2:-HEAD}")
bin=${AENEAS_TOOLS:-$here/result-tools/bin}
if [ ! -x "$bin/aeneas" ]; then
  FBUILD_MEM=8G ~/.local/bin/fbuild nix build "$here#default" -o "$here/result-tools"
  bin=$here/result-tools/bin
fi
work=$here/target/src/updates-${rev:0:12}
mkdir -p "$work" "$here/updates-lean"
git -C "$repo" archive "$rev" Cargo.toml Cargo.lock core/updates/core | tar -x -C "$work"
sed -i '/^members = \[/,/^\]/c\members = ["core/updates/core"]' "$work/Cargo.toml"
# the vendored transport patch is outside the extracted core
sed -i '/^\[patch\.crates-io\]/,/^$/d' "$work/Cargo.toml"
cd "$work/core/updates/core"
CARGO_TARGET_DIR=$here/target/cargo-updates FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild \
  "$bin/charon" cargo --preset=aeneas --dest-file="$here/target/updates.llbc"
cd "$here"
if ! FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild "$bin/aeneas" -backend lean -loops-to-rec -split-files \
  -dest "$here/updates-lean" -subdir Updates -namespace UpdatesCore "$here/target/updates.llbc" \
  > "$here/target/updates.aeneas.log" 2>&1; then
  cat "$here/target/updates.aeneas.log"
  exit 1
fi
cat "$here/target/updates.aeneas.log"
echo "$rev" > "$here/updates-lean/SOURCE_REV"
"$here/record-source.sh" updates-lean core/updates/core/src "$repo"
