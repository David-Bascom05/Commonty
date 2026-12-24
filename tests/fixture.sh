#!/usr/bin/env bash
# The installed box that some VM tests start from (tests/default.nix,
# fromEnrolled): one job of a run installs it and hands it to the others as a
# Nix binary cache (docs/design/ci.md, VM tests). A test takes it only for the
# very derivation it would build, so without it, or with another's, it builds
# its own.
#   fixture.sh name <check-ref>       the name the box a check starts from (or
#                                     is) is shared under
#   fixture.sh give <check-ref> <dir>  write that box, built, as a cache in <dir>
set -euo pipefail

# the one installed box in a check's derivations, its own when the check is one
box() {
  nix-store -qR "$(nix eval --raw "$1.drvPath")" | grep -E '^/nix/store/[a-z0-9]{32}-vm-test-run-enrolled\.drv$'
}

name() {
  local drv out
  drv=$(box "$1")
  out=$(nix-store -q --outputs "$drv")
  echo "fixture-$(basename "$out" | cut -c1-32)"
}

give() {
  local ref=$1 dir=$2 drv
  drv=$(box "$ref")
  nix copy --to "file://$dir?compression=zstd" "$(nix-store -q --outputs "$drv")"
  # what nixpkgs' own cache has comes from there
  bash "$(dirname "$0")/prebuilt.sh" prune "$dir" '^Sig: cache.nixos.org-1:'
}

case ${1:-} in
name) name "$2" ;;
give) give "$2" "$3" ;;
*) sed -n '2,10p' "$0"; exit 2 ;;
esac
