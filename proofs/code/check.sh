#!/bin/sh
# Build the proofs and fail if a headline theorem rests on anything beyond Lean's standard axioms.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# the extracted accounts core must come from the core/accounts/core in this tree
if ! git -C "$here" diff --quiet "$(cat "$here/accounts-lean/SOURCE_REV")" -- ../../core/accounts/core/src; then
  echo "accounts-lean is older than core/accounts/core: run ./extract-accounts.sh" >&2; exit 1
fi
cd "$here/lean"
export PATH="$HOME/.elan/bin:$PATH"
FBUILD_MEM=${FBUILD_MEM:-6G} ~/.local/bin/fbuild lake build
out=$(FBUILD_MEM=${FBUILD_MEM:-6G} ~/.local/bin/fbuild lake env lean Audit.lean 2>&1)
echo "$out"
if echo "$out" | grep -v "depends on axioms: \[propext, Classical.choice, Quot.sound\]" | grep -q .; then
  echo "audit failed" >&2; exit 1
fi
echo "audit ok"
