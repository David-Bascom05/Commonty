#!/usr/bin/env bash
# GitHub's finished disk (every stage but ours), for the full image's test to
# start from instead of building it (default.nix, testImage). Run from the
# repository's root on a machine with KVM. Nothing is uploaded here.
#   stored.sh make <dir>   build the recipe, write the parts and
#                          <dir>/stored.json, print their sizes and hashes and
#                          the command that publishes them
#   stored.sh check        build the recipe and compare it with stored.json
set -euo pipefail
here=core/ci/images/ubuntu-full
full="(import (builtins.getFlake (toString ./.)).inputs.nixpkgs { system = \"x86_64-linux\"; }).callPackage ./$here { }"
[ -f "$here/default.nix" ] || { echo "run from the repository's root"; exit 1; }
evald() { nix eval --impure --raw --expr "($full).$1"; }
build() { nix build --impure --no-link --print-out-paths -L --expr "($full).github"; }
flatten() {
  nix shell nixpkgs#qemu-utils -c qemu-img convert -p -O qcow2 -c -o compression_type=zstd "$1/disk.qcow2" "$2"
}
recipe=$(evald recipe)
case ${1:-} in
make)
  dir=$(mkdir -p "$2" && cd "$2" && pwd)
  out=$(build)
  flatten "$out" "$dir/github.qcow2"
  whole=$(sha256sum "$dir/github.qcow2" | cut -d' ' -f1)
  report=$(sha256sum "$out/results/imagegeneration/software-report.json" | cut -d' ' -f1)
  tag=ci-layers-ubuntu-full-${whole:0:12}
  url=https://github.com/David-Bascom05/Commonty/releases/download/$tag
  # GitHub takes 2 GiB a file
  split -b 1900M -d -a 3 "$dir/github.qcow2" "$dir/github.qcow2.part-"
  rm "$dir/github.qcow2"
  parts='[]'
  for f in "$dir"/github.qcow2.part-*; do
    parts=$(jq -c --arg url "$url/$(basename "$f")" --arg hash "sha256-$(sha256sum "$f" | cut -d' ' -f1 | xxd -r -p | base64 -w0)" \
      --argjson size "$(stat -c %s "$f")" '. + [{url: $url, hash: $hash, size: $size}]' <<<"$parts")
  done
  jq -n --arg recipe "$recipe" --arg sha256 "$whole" --arg report "$report" --argjson parts "$parts" \
    '{recipe: $recipe, sha256: $sha256, software_report_sha256: $report, parts: $parts}' > "$dir/stored.json"
  ls -l "$dir"
  jq . "$dir/stored.json"
  echo
  echo "To publish (the coordinator's step), then commit stored.json as $here/stored.json:"
  echo "  gh release create $tag --latest=false --title $tag --notes 'CI test input: the full image before our stage' $dir/github.qcow2.part-*"
  ;;
check)
  [ -f "$here/stored.json" ] || { echo "no stored.json: nothing published"; exit 0; }
  [ "$(jq -r .recipe "$here/stored.json")" = "$recipe" ] || {
    echo "the recipe moved since stored.json was made: run stored.sh make"
    exit 1
  }
  out=$(build)
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  flatten "$out" "$tmp/github.qcow2"
  if echo "$(jq -r .sha256 "$here/stored.json")  $tmp/github.qcow2" | sha256sum -c - >/dev/null 2>&1; then
    echo "byte-identical to the published disk"
  else
    echo "not byte-identical to the published disk"
  fi
  report=$(sha256sum "$out/results/imagegeneration/software-report.json" | cut -d' ' -f1)
  [ "$report" = "$(jq -r .software_report_sha256 "$here/stored.json")" ] || {
    echo "the recipe installs something else than the published disk has (software-report.json)"
    exit 1
  }
  echo "the same software report"
  ;;
*)
  sed -n '2,9p' "$0"
  exit 2
  ;;
esac
