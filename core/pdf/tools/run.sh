#!/bin/bash
# Draws the first pages of every PDF in a folder with our crate and compares them with poppler's pdftoppm (the
# reference, used only here: it is not a dependency). Usage: core/pdf/tools/run.sh <folder of PDFs> [lines to show]
# The folder is the person's own: no file of it goes into the repository (docs/internal/pdf-corpus.md).
set -e
corpus=$(realpath "$1"); here=$(cd "$(dirname "$0")" && pwd); out=${OUT:-/tmp/pdf-compare}
cd "$here/../../.." && cargo build --release -p commonty-pdf --example render
rm -rf "$out" && mkdir -p "$out/ours" "$out/ref"
for f in "$corpus"/*.pdf; do
  s=$(basename "${f%.pdf}")
  timeout 120 target/release/examples/render "$f" "$out/ours" 10 >> "$out/ours.log" 2>&1 || true
  timeout 120 pdftoppm -r 72 -f 1 -l 10 -png "$f" "$out/ref/$s" 2>/dev/null || true
done
python3 "$here/compare.py" "$out/ours" "$out/ref" | head -"${2:-40}"
