#!/usr/bin/env bash
set -euo pipefail
commonty-ci-source-guard "$PWD"
# This recipe is trusted runner policy. Candidate extraction scripts are not run.
python3 - <<'PY'
from pathlib import Path
import re
p=Path('Cargo.toml')
s=p.read_text()
s,n=re.subn(r'(?ms)^members = \[.*?^\]', 'members = ["core/storage/core"]',s,count=1)
if n != 1:
    raise SystemExit('workspace members section not found')
p.write_text(s)
crate=Path('core/storage/core/Cargo.toml')
crate.write_text(re.sub(r'(?ms)^\[dev-dependencies\].*?(?=^\[|\Z)', '', crate.read_text()))
PY
# The guarded crate has no dependencies after dev-dependencies are removed.
# A workspace lockfile therefore is not an input to this reduced extraction.
rm -f Cargo.lock
export CARGO_NET_OFFLINE=true
export CARGO_HOME="$TMPDIR/cargo"
export CARGO_TARGET_DIR="$TMPDIR/target"
mkdir -p "$out" "$CARGO_HOME"
cd core/storage/core
charon cargo --preset=aeneas --dest-file="$TMPDIR/core.llbc"
aeneas -backend lean -loops-to-rec -split-files -dest "$out" -subdir Core -namespace StorageCore "$TMPDIR/core.llbc"
