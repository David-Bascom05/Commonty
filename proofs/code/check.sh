#!/bin/sh
# Build the proofs and fail if a headline theorem rests on anything beyond Lean's standard axioms.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# the extracted accounts core must come from the core/accounts/core in this tree
if ! git -C "$here" diff --quiet "$(cat "$here/accounts-lean/SOURCE_REV")" -- ../../core/accounts/core/src; then
  echo "accounts-lean is older than core/accounts/core: run ./extract-accounts.sh" >&2; exit 1
fi
if ! git -C "$here" diff --quiet "$(cat "$here/mail-lean/SOURCE_REV")" -- ../../core/mail/core/src; then
  echo "mail-lean is older than core/mail/core: run ./extract-mail.sh" >&2; exit 1
fi
if ! git -C "$here" diff --quiet "$(cat "$here/control-lean/SOURCE_REV")" -- ../../core/control/core/src; then
  echo "control-lean is older than core/control/core: run ./extract-control.sh" >&2; exit 1
fi
if ! git -C "$here" diff --quiet "$(cat "$here/updates-lean/SOURCE_REV")" -- ../../core/updates/core/src; then
  echo "updates-lean is older than core/updates/core: run ./extract-updates.sh" >&2; exit 1
fi
if ! git -C "$here" diff --quiet "$(cat "$here/ci-lean/SOURCE_REV")" -- ../../core/ci/core/src; then
  echo "ci-lean is older than core/ci/core: run ./extract-ci.sh" >&2; exit 1
fi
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
