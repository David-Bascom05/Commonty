#!/bin/sh
# usage: proofs/code/record-source.sh <core-lean|accounts-lean> <crate src dir> [checkout]
# Writes <lean dir>/SOURCE_HASHES: the sha256 of each file of the Rust at <lean dir>/SOURCE_REV.
# The flake's proofs-current check compares them with the tree, without Lean.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
dir=$here/$1
src=$2
repo=${3:-$here/../..}
rev=$(cat "$dir/SOURCE_REV")
git -C "$repo" ls-tree -r --name-only "$rev" -- "$src" | LC_ALL=C sort | while read -r f; do
  printf '%s  %s\n' "$(git -C "$repo" show "$rev:$f" | sha256sum | cut -d' ' -f1)" "$f"
done > "$dir/SOURCE_HASHES"
