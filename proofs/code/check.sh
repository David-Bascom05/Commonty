#!/bin/sh
# Build the proofs and fail if a headline theorem rests on anything beyond Lean's standard axioms.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
python3 "$here/check-source.py"
cd "$here/lean"
export PATH="$HOME/.elan/bin:$PATH"
FBUILD_MEM=${FBUILD_MEM:-6G} ~/.local/bin/fbuild lake build
out=$(FBUILD_MEM=${FBUILD_MEM:-6G} ~/.local/bin/fbuild lake env lean Audit.lean 2>&1)
echo "$out"
ok="^'[^']+' (does not depend on any axioms|depends on axioms: \[(propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*\])$"
if echo "$out" | grep -Ev "$ok" | grep -q .; then
  echo "audit failed" >&2; exit 1
fi
echo "audit ok"
