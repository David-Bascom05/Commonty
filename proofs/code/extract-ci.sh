#!/bin/sh
# Extract committed Rust, never handwritten Lean or an uncommitted approximation.
# Run inside the caller's single memory-limited build lane.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=${1:-$here/../..}
rev=$(git -C "$repo" rev-parse "${2:-HEAD}")
bin=${COMMONTY_PROOF_TOOLS:-$here/result-tools}/bin
if [ ! -x "$bin/aeneas" ] || [ ! -x "$bin/charon" ]; then
  echo "Set COMMONTY_PROOF_TOOLS to the restored pinned proof tools; this script never starts a Nix build." >&2
  exit 1
fi
work=$here/target/src/ci-$(echo "$rev" | cut -c1-12)
mkdir -p "$work"
git -C "$repo" archive "$rev" Cargo.toml Cargo.lock core/ci/core | tar -x -C "$work"
sed -i '/^members = \[/,/^\]/c\members = ["core/ci/core"]' "$work/Cargo.toml"
# the vendored transport patch is outside the extracted core
sed -i '/^\[patch\.crates-io\]/,/^$/d' "$work/Cargo.toml"
cd "$work/core/ci/core"
CARGO_TARGET_DIR=$here/target/cargo-ci "$bin/charon" cargo --preset=aeneas --dest-file="$here/target/ci.llbc"
cd "$here"
# Preserve Aeneas's status; a logging pipeline must not turn extraction failure
# into success and then write misleading source provenance.
if ! "$bin/aeneas" -backend lean -loops-to-rec -split-files \
  -dest "$here/ci-lean" -subdir CI -namespace CICore "$here/target/ci.llbc" \
  > "$here/target/ci.aeneas.log" 2>&1; then
  cat "$here/target/ci.aeneas.log"
  exit 1
fi
echo "$rev" > "$here/ci-lean/SOURCE_REV"
"$here/record-source.sh" ci-lean core/ci/core/src "$repo"
