#!/usr/bin/env bash
# Every Linux, Windows and Android job of this repository's workflows, planned
# by the pinned engine (core/ci/executor/tests/plan_repository.rs).
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ -z "${COMMONTY_CI_ENGINE:-}" ]; then
  out=$(nix build --no-link --print-out-paths --impure --expr \
    'let f = builtins.getFlake "git+file://'"$PWD"'?shallow=1"; in f.inputs.nixpkgs.legacyPackages.x86_64-linux.callPackage ./core/ci/engine.nix {}')
  export COMMONTY_CI_ENGINE="$out/bin/wrkflw"
fi
exec cargo test -p commonty-ci-executor --test plan_repository -- --ignored --nocapture
