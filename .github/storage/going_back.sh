#!/usr/bin/env bash
# Home-loss protection on, off and on again over the same disks, each step in
# the build that does it (core/storage/store/tests/protection_going_back.rs)
set -euo pipefail
cd "$(dirname "$0")/../.."
GOING_BACK=$(mktemp -d)
export GOING_BACK
trap 'rm -rf "$GOING_BACK"' EXIT
step() {
  local name=$1
  shift
  cargo test --locked -p commonty-storage "$@" --test protection_going_back -- --ignored --exact "$name" | tee "$GOING_BACK/said"
  # a name that matches no test would pass
  grep -q "1 passed" "$GOING_BACK/said"
}
step step_1_with_the_protection --features home-loss-protection
step step_2_without_it
step step_3_with_it_again --features home-loss-protection
