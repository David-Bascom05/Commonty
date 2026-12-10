#!/usr/bin/env bash
# The finished image, read from outside (guestfish, read-only): nothing of
# the build that could run as SYSTEM or an administrator from a disk a job
# brings (the stage task, its script, the build key, the stage's copy), and
# none of the build's network trust (its CA's files) is left.
#   check.sh <disk.qcow2>   GUESTFISH
set -euo pipefail
left=$("$GUESTFISH" --ro -a "$1" -i <<'GF'
-is-file "/Windows/System32/Tasks/Commonty image stage"
-is-file /ProgramData/Commonty/ci/stage.ps1
-is-file /ProgramData/Commonty/ci/stage.key
-is-dir /ProgramData/Commonty/ci/stage
-is-dir /Windows/Temp/commonty-stage
-is-file /msys64/etc/pki/ca-trust/source/anchors/commonty-stage.crt
GF
)
if grep -q true <<<"$left"; then
  echo "the image keeps what its build left: $(tr '\n' ' ' <<<"$left")"
  exit 1
fi
echo "the image keeps nothing of its build's stages"
