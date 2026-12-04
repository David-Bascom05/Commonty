#!/bin/sh
# usage: proofs/code/extract.sh <crate dir> <Lean module dir under proofs/code/lean> <Lean namespace> [charon args...]
# Copies the crate to a fresh proofs/code/target/src/<name>-<time> (the source tree is never written), runs
# Charon then Aeneas, and writes <dir>/<Module>.lean into proofs/code/lean. Every heavy step runs under fbuild.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
crate=$(cd "$1" && pwd); sub=$2; ns=$3; shift 3
name=$(basename "$sub")
[ -x "$here/result-tools/bin/aeneas" ] || FBUILD_MEM=8G ~/.local/bin/fbuild nix build "$here#default" -o "$here/result-tools"
bin=$here/result-tools/bin
work=$here/target/src/$name-$(date +%Y%m%d%H%M%S)
mkdir -p "$work"
rsync -a --exclude target --exclude .git "$crate/" "$work/"
cd "$work"
CARGO_TARGET_DIR=$here/target/cargo-$name FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild \
  "$bin/charon" cargo --preset=aeneas --dest-file="$here/target/$name.llbc" "$@"
cd "$here"
FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild "$bin/aeneas" -backend lean -loops-to-rec \
  -dest "$here/lean" -subdir "$sub" -namespace "$ns" "$here/target/$name.llbc" 2>&1 \
  | tr '\r' '\n' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -v '^Applied\|^Translated\|^Post-processed' | tee "$here/target/$name.aeneas.log"
