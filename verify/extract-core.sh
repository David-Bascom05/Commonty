#!/bin/sh
# usage: verify/extract-core.sh [storage-core checkout] [git rev]
# Takes storage/core at a commit of the storage-core branch (git archive, so the checkout is only read),
# runs Charon on it alone, and writes verify/core-lean/Core/Core.lean (namespace StorageCore).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=${1:-$HOME/projects/Commonty-storage-core}
rev=$(git -C "$repo" rev-parse "${2:-HEAD}")
[ -x "$here/result-tools/bin/aeneas" ] || FBUILD_MEM=8G ~/.local/bin/fbuild nix build "$here#default" -o "$here/result-tools"
bin=$here/result-tools/bin
work=$here/target/src/core-$(echo "$rev" | cut -c1-12)
mkdir -p "$work"
git -C "$repo" archive "$rev" storage/Cargo.toml storage/Cargo.lock storage/core | tar -x -C "$work"
# the core alone: the sibling crates of the workspace are not needed
sed -i 's/^members = .*/members = ["core"]/' "$work/storage/Cargo.toml"
cd "$work/storage/core"
CARGO_TARGET_DIR=$here/target/cargo-core FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild \
  "$bin/charon" cargo --preset=aeneas --dest-file="$here/target/core.llbc"
cd "$here"
FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild "$bin/aeneas" -backend lean -loops-to-rec -split-files \
  -dest "$here/core-lean" -subdir Core -namespace StorageCore "$here/target/core.llbc" 2>&1 \
  | tr '\r' '\n' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -v '^Applied\|^Translated\|^Post-processed' | tee "$here/target/core.aeneas.log"
echo "$rev" > "$here/core-lean/SOURCE_REV"
# Aeneas bug: a `let x = a || b > 0;` in a loop body becomes `ok (b > 0)` with no expected type,
# which Lean reads as a Prop. Until the Rust moves it into a bool-returning fn (BLOCKERS.md),
# add the `decide` the elaborator would otherwise insert. Same meaning, so no trust added.
if grep -q 'else ok (taken > 0#u64)$' "$here/core-lean/Core/Funs.lean"; then
  sed -i 's/else ok (taken > 0#u64)$/else ok (decide (taken > 0#u64))/' "$here/core-lean/Core/Funs.lean"
  echo "note: patched the Prop-valued let in place.choose (BLOCKERS.md)"
fi
