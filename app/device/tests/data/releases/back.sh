#!/usr/bin/env bash
# Every release's data folder opened by this build and then by 0.13 again
# (../../../src/e2e_upgrade.rs). Builds 0.13's opener from its tag in a
# worktree under target/; the first run takes some minutes.
set -euo pipefail
repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
work=$repo/target/app-back
here=$repo/app/device/tests/data/releases
[ -d "$work/tree" ] || git -C "$repo" worktree add -q --detach "$work/tree" app-v0.13
git -C "$work/tree" checkout -q -f app-v0.13
cat "$here/open.rs" >> "$work/tree/app/tauri/src/e2e.rs"
opener=$(cd "$work/tree" && CARGO_TARGET_DIR=${APP_BACK_TARGET:-$work/target} CARGO_PROFILE_TEST_DEBUG=0 \
  cargo test --no-run -p commonty-app --lib --message-format=json |
  jq -r 'select(.reason == "compiler-artifact" and .executable != null and .target.name == "commonty_app") | .executable')
git -C "$work/tree" checkout -q -f app-v0.13
[ -x "$opener" ] || { echo "no opener was built" >&2; exit 1; }
cd "$repo"
cargo build -q -p commonty
COMMONTY_APP_BACK=$opener cargo test -p commonty-app-device --lib e2e_upgrade
