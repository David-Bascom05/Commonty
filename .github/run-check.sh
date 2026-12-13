#!/usr/bin/env bash
# Run once. An unsuitable runner is inconclusive, never a successful check.
set -euo pipefail
: "${CHECK:?CHECK must name a flake check}"
if [[ ! "$CHECK" =~ ^[a-zA-Z0-9_-]+$ ]]; then
  echo "::error::invalid flake check name"
  exit 1
fi
name=$(nix eval --raw ".#checks.x86_64-linux.$CHECK.name")
if [[ "$name" == vm-test-run-* ]] && grep -q AuthenticAMD /proc/cpuinfo; then
  reason="VM test requires an authoritative runner; AMD nested KVM is unsuitable. Run lapbuild on the same commit."
  echo "::error title=inconclusive::$CHECK: $reason"
  echo "INCONCLUSIVE $CHECK: $reason (no correctness result)" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
  exit 1
fi
# A failed build can contain both a test failure and cache warnings. Log-text
# matching cannot safely authorize a retry. Preserve the original exit status.
nix build ".#checks.x86_64-linux.$CHECK" -L --no-link --fallback
