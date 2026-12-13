#!/usr/bin/env bash
set -euo pipefail
mkdir -p "$out"
# Reviewed executable driver, built by the isolated evaluator and pinned in
# this exact producer closure. Candidate code executes only in this sandbox.
"$validationDriver/bin/validate" > "$out/check.log" 2>&1
