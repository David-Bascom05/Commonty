#!/bin/sh
# usage: proofs/code/extract-core.sh [checkout] [git rev]
# Takes core/storage/core at a commit (git archive, so the checkout is only read),
# runs Charon on it alone, and writes proofs/code/core-lean/Core/Core.lean (namespace StorageCore).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=${1:-$here/../..}
rev=$(git -C "$repo" rev-parse "${2:-HEAD}")
[ -x "$here/result-tools/bin/aeneas" ] || FBUILD_MEM=8G ~/.local/bin/fbuild nix build "$here#default" -o "$here/result-tools"
bin=$here/result-tools/bin
work=$here/target/src/core-$(echo "$rev" | cut -c1-12)
mkdir -p "$work"
git -C "$repo" archive "$rev" Cargo.toml Cargo.lock core/storage/core | tar -x -C "$work"
# the core alone: the rest of the workspace is not needed
sed -i '/^members = \[/,/^\]/c\members = ["core/storage/core"]' "$work/Cargo.toml"
# the vendored transport patch is outside the extracted core
sed -i '/^\[patch\.crates-io\]/,/^$/d' "$work/Cargo.toml"
cd "$work/core/storage/core"
CARGO_TARGET_DIR=$here/target/cargo-core FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild \
  "$bin/charon" cargo --preset=aeneas --dest-file="$here/target/core.llbc"
cd "$here"
FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild "$bin/aeneas" -backend lean -loops-to-rec -split-files \
  -dest "$here/core-lean" -subdir Core -namespace StorageCore "$here/target/core.llbc" 2>&1 \
  | tr '\r' '\n' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -v '^Applied\|^Translated\|^Post-processed' | tee "$here/target/core.aeneas.log"
echo "$rev" > "$here/core-lean/SOURCE_REV"
"$here/record-source.sh" core-lean core/storage/core/src "$repo"
