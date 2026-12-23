#!/usr/bin/env bash
# The storage of a released version beside this tree's: the same steps on both,
# then the same answers and the same files on the boxes' disks (src/main.rs).
#   run.sh <work folder> [program arguments]
# The release is taken from its tag into the work folder, never into this
# repository's dependencies. RELEASE (v0.46) names the tag.
set -euo pipefail
work=$(mkdir -p "$1" && realpath "$1"); shift
here=$(realpath "$(dirname "$0")"); tree=$(git -C "$here" rev-parse --show-toplevel)
release=${RELEASE:-v0.46}
old=$work/$release
if [ ! -e "$old/Cargo.toml" ]; then
  mkdir -p "$old"
  git -C "$tree" archive "$release" Cargo.toml Cargo.lock core app | tar -x -C "$old"
  # two packages of one name need two versions in one program
  sed -i '/^\[workspace.package\]/,/^\[/ s/^version = .*/version = "0.0.46"/' "$old/Cargo.toml"
fi
mkdir -p "$work/program/src"
cp "$here"/src/*.rs "$work/program/src/"
# a later box erases through its store, not its folder
if grep -rqs "fn erase(&\?.*PieceStore" "$tree/core/storage/net/src" || grep -rqsA3 "fn erase(" "$tree/core/storage/net/src" | grep -q PieceStore; then
  sed -i 's#|p| p /\* folder or store \*/#|p: \&std::path::Path| Box::leak(Box::new(new::boxes::DirStore::create(p).unwrap()))#' "$work/program/src/main.rs"
fi
cp "$tree/Cargo.lock" "$work/program/Cargo.lock"
cat > "$work/program/Cargo.toml" <<TOML
[package]
name = "storage-releases"
version = "0.0.0"
edition = "2021"
[workspace]
[dependencies]
old = { package = "commonty-storage", path = "$old/core/storage/store" }
new = { package = "commonty-storage", path = "$tree/core/storage/store" }
old_net = { package = "commonty-storage-net", path = "$old/core/storage/net" }
new_net = { package = "commonty-storage-net", path = "$tree/core/storage/net" }
blake3 = "1"
ed25519-dalek = "2"
hex = "0.4"
tempfile = "3"
[profile.dev]
opt-level = 1
TOML
cd "$work/program"
gcc -shared -fPIC -O2 -o "$work/fixed.so" "$here/fixed.c" -ldl
cargo build -q -j "${JOBS:-3}"
LD_PRELOAD=$work/fixed.so RAYON_NUM_THREADS=1 exec "${CARGO_TARGET_DIR:-$work/program/target}/debug/storage-releases" "$@"
