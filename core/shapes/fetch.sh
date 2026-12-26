#!/usr/bin/env bash
# What commonty-shapes reads shapes with: the folders of ForgeCAD (David's
# own, MPL-2.0) that its language (.fg) and its reader of STEP files are made
# of, at one commit, into forgecad/ beside this file. Git checks what it is
# given against the commit's hash; forgecad.patch and WITHOUT are then all that
# is changed.
# Nothing else of that repository is fetched: it is large
set -euo pipefail
FROM=https://github.com/David-Bascom05/ForgeCAD
AT=d0277cc43ef77bf4dd52d11368c38d38cdf0a236
HAS="interface/forge-agent interface/forge-history interface/forge-keep interface/forge-lang interface/forge-units kernel/forge-alloc kernel/forge-asm kernel/forge-bb kernel/forge-bool kernel/forge-bool-core kernel/forge-brake kernel/forge-cam-geom kernel/forge-dirs kernel/forge-draw kernel/forge-dwg kernel/forge-font kernel/forge-geom kernel/forge-git kernel/forge-gpu kernel/forge-harness kernel/forge-material kernel/forge-math kernel/forge-mesh kernel/forge-model kernel/forge-num kernel/forge-num-core kernel/forge-ops kernel/forge-par kernel/forge-sheet kernel/forge-sheet-core kernel/forge-simplify kernel/forge-sketch kernel/forge-step kernel/forge-thermo kernel/forge-topo kernel/forge-vendor kernel/forge-weld"
# its materials without the numbers for cutting them: some are whole tables of
# others', and nothing here cuts
MATERIALS=kernel/forge-material/data/materials.toml
WITHOUT="/^(source_|kind_)?machining\./d"

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
to=$here/forgecad
# no settings of the computer's own, nor its git's hooks
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null GIT_TERMINAL_PROMPT=0 GIT_DIR=$to/.git GIT_WORK_TREE=$to
wanted=$(echo /Cargo.toml; echo /LICENSE; for c in $HAS; do echo "/$c/"; for not in tests examples benches stdparts/third_party stdparts/resolutions data/tooling data/presses data/benchmarks; do echo "!/$c/$not/"; done; done; echo "!/kernel/forge-vendor/data/")
if [ "$(git rev-parse -q --verify HEAD 2>/dev/null)" = "$AT" ] && [ "$(cat "$to/.git/info/sparse-checkout")" = "$wanted" ] && [ "$(git diff HEAD --name-only)" = "$( (echo "$MATERIALS"; sed -n 's|^+++ b/||p' "$here/forgecad.patch") | LC_ALL=C sort)" ] && ! grep -qE '^(source_|kind_)?machining' "$to/$MATERIALS" && (cd "$to" && git apply -R --check "$here/forgecad.patch" 2>/dev/null); then exit 0; fi
mkdir -p "$to"
cd "$to"
git init -q
git config core.sparseCheckout true
echo "$wanted" > .git/info/sparse-checkout
for try in 1 2 3; do
  if git fetch -q --depth 1 --filter=blob:none "$FROM" "$AT" && git -c "remote.origin.url=$FROM" -c remote.origin.promisor=true -c remote.origin.partialclonefilter=blob:none checkout -q -f --detach "$AT"; then break; fi
  [ "$try" = 3 ] && { echo "ForgeCAD can't be fetched from $FROM at $AT. If that repository is no longer public, commonty-shapes can't be built from it: use the source a release was built with (docs/design/previews.md, STEP)" >&2; exit 1; }
  sleep $((try * 5))
done
[ "$(git rev-parse HEAD)" = "$AT" ] || { echo "not the commit asked for" >&2; exit 1; }
for c in $HAS; do [ -f "$c/Cargo.toml" ] || { echo "no $c at $AT" >&2; exit 1; }; done
git apply "$here/forgecad.patch"
sed -i -E "$WITHOUT" "$MATERIALS"
