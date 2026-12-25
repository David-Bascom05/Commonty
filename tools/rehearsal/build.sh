#!/bin/sh
# build.sh old|new
R=$(dirname "$(realpath "$0")")
cd $R/$1 || exit 1
export CARGO_TARGET_DIR=$R/t-$1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo test -q -p commonty-app --lib --no-run 2>&1 | grep -E "^error|Executable" 
cargo build -q -p commonty-storage-net -p commonty-mail-box -p commonty -p commonty-agent --bins 2>&1 | grep -E "^error" 
cargo build -q -p commonty-accounts-worker --example reh_users 2>&1 | grep -E "^error"
echo BUILT $1
