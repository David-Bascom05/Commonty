#!/usr/bin/env bash
# Extract only the committed pure rules of Records; never mutate the source tree.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=${1:-$here/../..}
rev=$(git -C "$repo" rev-parse "${2:-HEAD}")
bin=${AENEAS_TOOLS:-$here/result-tools/bin}
if [ ! -x "$bin/aeneas" ]; then
  FBUILD_MEM=8G ~/.local/bin/fbuild nix build "$here#default" -o "$here/result-tools"
  bin=$here/result-tools/bin
fi
work=$here/target/src/records-${rev:0:12}
mkdir -p "$work" "$here/records-lean"
git -C "$repo" archive "$rev" Cargo.toml Cargo.lock core/records/rules | tar -x -C "$work"
sed -i '/^members = \[/,/^\]/c\members = ["core/records/rules"]' "$work/Cargo.toml"
cd "$work/core/records/rules"
CARGO_TARGET_DIR=$here/target/cargo-records FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild \
  "$bin/charon" cargo --preset=aeneas --dest-file="$here/target/records.llbc"
cd "$here"
if ! FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild "$bin/aeneas" -backend lean -loops-to-rec -split-files \
  -dest "$here/records-lean" -subdir RecordsCode -namespace RecordsRules "$here/target/records.llbc" \
  > "$here/target/records.aeneas.log" 2>&1; then
  cat "$here/target/records.aeneas.log"
  exit 1
fi
cat "$here/target/records.aeneas.log"
echo "$rev" > "$here/records-lean/SOURCE_REV"
"$here/record-source.sh" records-lean core/records/rules/src "$repo"
