#!/usr/bin/env bash
# Make every icon again from app/logo/logo.svg, with the tools the check uses
# (nixpkgs as flake.lock pins it), so what is committed matches it byte for byte
set -euo pipefail
cd "$(dirname "$0")/../.."
exec nix shell --inputs-from . nixpkgs#python3 nixpkgs#librsvg nixpkgs#imagemagick \
  -c python3 -B app/logo/generate.py .
