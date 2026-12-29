#!/usr/bin/env bash
# Builds cargo's wrapper for the tests' build (test-rustc.rs) with the job's own
# compiler, in a second, and prints its path
set -euo pipefail
out=${RUNNER_TEMP:-$(mktemp -d)}
exe=; [ "${RUNNER_OS:-}" != Windows ] || exe=.exe
rustc --edition 2024 "$(dirname "$0")/test-rustc.rs" --out-dir "$out"
echo "$out/test-rustc$exe"
