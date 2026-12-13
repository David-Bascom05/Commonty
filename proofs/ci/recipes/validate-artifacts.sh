#!/usr/bin/env bash
set -euo pipefail
# Driver comes from the reviewed build expression, with the exact produced
# packages in its input closure. Its result is executed on every validation.
mkdir -p "$out"
export LOGFILE="$out/driver.log"
"$validationDriver/bin/nixos-test-driver" --keep-vm-state -o "$out"
test -s "$out/driver.log"
