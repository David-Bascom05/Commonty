#!/bin/sh
# usage: proofs/code/extract-mail.sh [checkout] [git rev]
# Takes core/mail/core at a commit (git archive, so the checkout is only read), runs Charon on it
# alone, and writes proofs/code/mail-lean/Mail/ (namespace MailCore).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=${1:-$here/../..}
rev=$(git -C "$repo" rev-parse "${2:-HEAD}")
[ -x "$here/result-tools/bin/aeneas" ] || FBUILD_MEM=8G ~/.local/bin/fbuild nix build "$here#default" -o "$here/result-tools"
bin=$here/result-tools/bin
work=$here/target/src/mail-$(echo "$rev" | cut -c1-12)
mkdir -p "$work"
git -C "$repo" archive "$rev" Cargo.toml Cargo.lock core/mail/core | tar -x -C "$work"
# the core alone: the rest of the workspace is not needed
sed -i '/^members = \[/,/^\]/c\members = ["core/mail/core"]' "$work/Cargo.toml"
# the vendored transport patch is outside the extracted core
sed -i '/^\[patch\.crates-io\]/,/^$/d' "$work/Cargo.toml"
cd "$work/core/mail/core"
CARGO_TARGET_DIR=$here/target/cargo-mail FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild \
  "$bin/charon" cargo --preset=aeneas --dest-file="$here/target/mail.llbc"
cd "$here"
FBUILD_MEM=${FBUILD_MEM:-4G} ~/.local/bin/fbuild "$bin/aeneas" -backend lean -loops-to-rec -split-files \
  -dest "$here/mail-lean" -subdir Mail -namespace MailCore "$here/target/mail.llbc" 2>&1 \
  | tr '\r' '\n' | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -v '^Applied\|^Translated\|^Post-processed' | tee "$here/target/mail.aeneas.log"
echo "$rev" > "$here/mail-lean/SOURCE_REV"
"$here/record-source.sh" mail-lean core/mail/core/src "$repo"
