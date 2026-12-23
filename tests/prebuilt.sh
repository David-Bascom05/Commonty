#!/usr/bin/env bash
# The VM tests' Rust builds, made once and taken by their hashes
# (docs/design/repository-ci.md, VM tests' builds): every crate and wrkflw, as
# a Nix binary cache in parts, published as release assets and pinned in
# tests/prebuilt.json. Nix takes a path from it only where a test would build
# that very derivation, so a changed or missing one is built as before. The
# Ubuntu slim roots are stored the same way, pinned apart in
# tests/prebuilt-root.json, for the two tests that boot one. Run from the
# repository's root. Nothing is uploaded here.
#   prebuilt.sh make <dir> [check...]  build (every VM test's by default),
#                          write the parts, <dir>/prebuilt.json and
#                          <dir>/prebuilt-root.json, print the commands that
#                          publish them
#   prebuilt.sh timed <check-ref> [substituter]  make the slim root a test
#                          boots, and say whether it was fetched or built,
#                          and in how long
#   prebuilt.sh take <prebuilt.json> <dir>  fetch, check and unpack into <dir>;
#                          prints the substituter, or nothing when there is
#                          no pin or no download
set -euo pipefail

# the slim Ubuntu root's derivation, by either of its names (core/ci/images)
ROOT_DRV='^/nix/store/[a-z0-9]{32}-(0-)?ubuntu-slim-root\.drv$'

make_cache() {
  [ -f tests/default.nix ] || { echo "run from the repository's root"; exit 1; }
  local dir names closure drvs roots
  dir=$(mkdir -p "$1" && cd "$1" && pwd)
  shift
  names=$*
  [ -n "$names" ] || names=$(nix eval --json .#checks.x86_64-linux \
    --apply 'c: builtins.filter (n: c.${n} ? driver) (builtins.attrNames c)' | jq -r '.[]')
  closure=$(for n in $names; do
    nix-store -qR "$(nix eval --raw ".#checks.x86_64-linux.$n.driver.drvPath")"
  done | sort -u)
  drvs=$(grep -E '^/nix/store/[a-z0-9]{32}-(rust_|commonty-wrkflw)[^/]*\.drv$' <<<"$closure" || true)
  if [ -n "$drvs" ]; then
    echo "$(wc -l <<<"$drvs") crates and engines"
    publish "$dir" crates prebuilt.json "CI test input: the VM tests crates" "$drvs"
  fi
  roots=$(grep -E "$ROOT_DRV" <<<"$closure" || true)
  if [ -n "$roots" ]; then
    echo "$(wc -l <<<"$roots") Ubuntu slim roots"
    publish "$dir" ubuntu-root prebuilt-root.json "CI test input: the Ubuntu slim roots" "$roots"
  fi
}

# builds the derivations and writes their outputs as a binary cache in parts,
# the pin beside them
publish() {
  local dir=$1 name=$2 pin=$3 notes=$4 drvs=$5 start
  start=$(date +%s)
  # shellcheck disable=SC2046
  nix build --no-link --print-out-paths $(sed 's/$/^*/' <<<"$drvs") > "$dir/paths"
  echo "$name: built in $(($(date +%s) - start)) s"
  rm -rf "$dir/cache" "$dir/$name".tar.part-*
  # a binary cache holds whole closures; what nixpkgs' own cache has is then
  # taken out again, and comes from there
  nix copy --to "file://$dir/cache?compression=zstd" --stdin < "$dir/paths"
  prune "$dir/cache" '^Sig: cache.nixos.org-1:'
  # GitHub takes 2 GiB a file
  tar -C "$dir/cache" -cf - . | split -b 1900M -d -a 3 - "$dir/$name.tar.part-"
  rm -rf "$dir/cache"
  local whole tag url parts='[]' f
  whole=$(cat "$dir/$name".tar.part-* | sha256sum | cut -c1-12)
  tag=ci-inputs-vm-$name-$whole
  url=https://github.com/David-Bascom05/Commonty/releases/download/$tag
  for f in "$dir/$name".tar.part-*; do
    parts=$(jq -c --arg url "$url/$(basename "$f")" --arg sha256 "$(sha256sum "$f" | cut -d' ' -f1)" \
      --argjson size "$(stat -c %s "$f")" '. + [{url: $url, sha256: $sha256, size: $size}]' <<<"$parts")
  done
  jq -n --argjson parts "$parts" '{parts: $parts}' > "$dir/$pin"
  jq . "$dir/$pin"
  echo
  echo "To publish (the coordinator's step), then commit $pin as tests/$pin:"
  echo "  gh release create $tag --latest=false --title $tag --notes '$notes' $dir/$name.tar.part-*"
}

# the job's own measure of the slim root: fetched where the pin holds this very
# derivation, else built, its disk with it
timed() {
  local ref=$1 from=${2:-} drv how=fetched start plan
  local -a more=()
  [ -z "$from" ] || more=(--fallback --option extra-substituters "$from")
  drv=$(nix-store -qR "$(nix eval --raw "$ref.drvPath")" | grep -E "$ROOT_DRV")
  plan=$(nix build --dry-run --no-link "$drv^*" "${more[@]}" 2>&1)
  # a derivation to be built is listed by its path
  if grep -qF "$drv" <<<"$plan"; then how=built; fi
  start=$(date +%s)
  nix build -L --no-link "$drv^*" "${more[@]}"
  echo "::notice::Ubuntu slim root $how in $(($(date +%s) - start)) s"
}

# takes out of a binary cache the entries whose narinfo has the line; a file
# two entries share (the same contents) stays while one names it
prune() {
  local cache=$1 line=$2
  (grep -lE "$line" "$cache"/*.narinfo || true) | xargs -r rm
  comm -23 <(cd "$cache" && ls nar/* | sort) <(sed -n 's/^URL: //p' "$cache"/*.narinfo | sort -u) |
    (cd "$cache" && xargs -r rm)
}

# only the substituter goes to stdout
take() {
  local pin=$1 dir=$2 url sha i=0
  [ -f "$pin" ] || { echo "no $pin: nothing published, it is built here" >&2; return 0; }
  mkdir -p "$dir/parts" "$dir/cache"
  while read -r url sha; do
    i=$((i + 1))
    if ! curl -sSfL --retry 3 -o "$dir/parts/$(printf %03d $i)" "$url"; then
      echo "::warning::$url did not download: it is built here" >&2
      rm -rf "$dir"
      return 0
    fi
    # an asset that is not what the commit names stops the job
    echo "$sha  $dir/parts/$(printf %03d $i)" | sha256sum -c --status ||
      { echo "::error::$url is not the file $pin names" >&2; rm -rf "$dir"; return 1; }
  done < <(jq -r '.parts[] | "\(.url) \(.sha256)"' "$pin")
  # part by part, so the disk holds one copy and a part
  local f
  for f in "$dir"/parts/*; do
    cat "$f"
    rm "$f"
  done | tar -x -C "$dir/cache"
  rmdir "$dir/parts"
  # its paths carry no signature: the hashes above stand for them
  echo "file://$dir/cache?trusted=true"
}

case ${1:-} in
make) shift; make_cache "$@" ;;
take) take "$2" "$3" ;;
timed) timed "$2" "${3:-}" ;;
prune) prune "$2" "$3" ;;
*) sed -n '2,22p' "$0"; exit 2 ;;
esac
