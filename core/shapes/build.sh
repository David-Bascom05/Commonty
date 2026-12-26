#!/usr/bin/env bash
# commonty-shapes, the program that draws a STEP file (docs/design/previews.md,
# STEP): the one place that fetches what it is made of, tries from inside that
# it can do nothing else, and builds it. A machine that can't shut it in fails
# here. Linux only.
#   build.sh            try it
#   build.sh <folder>   try it, and put it there under the name Tauri bundles
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[ "$(uname -s)" = Linux ] || { echo "commonty-shapes is for Linux" >&2; exit 1; }
to=${1:+$(mkdir -p "$1" && cd "$1" && pwd)}
export CARGO_TARGET_DIR=${SHAPES_TARGET_DIR:-$here/program/target}
bash "$here/fetch.sh"
cd "$here/program"
cargo clippy --locked --release --all-targets --features probe -- -D warnings
cargo test --locked --release --features probe
[ -n "$to" ] || exit 0
# as it ships: without what the trying needs
cargo build --locked --release
cp "$CARGO_TARGET_DIR/release/commonty-shapes" "$to/commonty-shapes-$(rustc -vV | sed -n 's/^host: //p')"
