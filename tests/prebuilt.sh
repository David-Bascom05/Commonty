#!/usr/bin/env bash
# The VM tests' Rust builds, made once and taken by their hashes
# (docs/design/repository-ci.md, VM tests' builds): every crate and wrkflw, as
# a Nix binary cache in parts, published as release assets and pinned in
# tests/prebuilt.json. Nix takes a path from it only where a test would build
# that very derivation, so a changed or missing one is built as before. Run
# from the repository's root. Nothing is uploaded here.
#   prebuilt.sh make <dir> [check...]  build (every VM test's by default),
#                          write the parts and <dir>/prebuilt.json, print the
#                          command that publishes them
#   prebuilt.sh stale <prebuilt.json>  the share, in percent, of the crates
#                          and engines the tests would build now that the pin
#                          does not hold (100 with no pin). Evaluates, builds nothing
#   prebuilt.sh take <prebuilt.json> <dir>  fetch, check and unpack into <dir>;
#                          prints the substituter, or nothing when there is
#                          no pin or no download
set -euo pipefail

# the derivations of every crate and engine the tests (or those named) build
crates() {
  local names=$* batch list
  [ -n "$names" ] || names=$(nix eval --json .#checks.x86_64-linux \
    --apply 'c: builtins.filter (n: c.${n} ? driver) (builtins.attrNames c)' | jq -r '.[]')
  # three tests an evaluation: they share nixpkgs, and all at once take more
  # memory than a runner has
  tr ' ' '\n' <<<"$names" | xargs -n3 | while read -r batch; do
    # shellcheck disable=SC2086
    list=$(printf '"%s" ' $batch)
    nix eval --json .#checks.x86_64-linux --apply "c: map (n: c.\${n}.driver.drvPath) [ $list ]" |
      jq -r '.[]' | xargs nix-store -qR
  done | grep -E '^/nix/store/[a-z0-9]{32}-(rust_|commonty-wrkflw)[^/]*\.drv$' | sort -u
}

stale() {
  local now
  now=$(crates)
  [ -n "$now" ] || { echo "no crates found" >&2; return 1; }
  if [ ! -f "$1" ]; then echo 100; return; fi
  local missing
  missing=$(comm -23 <(cut -c12-43 <<<"$now" | sort) <(jq -r '.drvs[]?' "$1" | sort) | wc -l)
  echo $((100 * missing / $(wc -l <<<"$now")))
}

make_cache() {
  [ -f tests/default.nix ] || { echo "run from the repository's root"; exit 1; }
  local dir drvs
  dir=$(mkdir -p "$1" && cd "$1" && pwd)
  shift
  drvs=$(crates "$@")
  echo "$(wc -l <<<"$drvs") crates and engines"
  # shellcheck disable=SC2046
  nix build --no-link --print-out-paths $(sed 's/$/^*/' <<<"$drvs") > "$dir/paths"
  rm -rf "$dir/cache" "$dir"/crates.tar.part-*
  # a binary cache holds whole closures; what nixpkgs' own cache has is then
  # taken out again, and comes from there
  nix copy --to "file://$dir/cache?compression=zstd" --stdin < "$dir/paths"
  prune "$dir/cache" '^Sig: cache.nixos.org-1:'
  # GitHub takes 2 GiB a file
  tar -C "$dir/cache" -cf - . | split -b 1900M -d -a 3 - "$dir/crates.tar.part-"
  rm -rf "$dir/cache"
  local whole tag url parts='[]' f
  whole=$(cat "$dir"/crates.tar.part-* | sha256sum | cut -c1-12)
  tag=ci-inputs-vm-crates-$whole
  url=https://github.com/David-Bascom05/Commonty/releases/download/$tag
  for f in "$dir"/crates.tar.part-*; do
    parts=$(jq -c --arg url "$url/$(basename "$f")" --arg sha256 "$(sha256sum "$f" | cut -d' ' -f1)" \
      --argjson size "$(stat -c %s "$f")" '. + [{url: $url, sha256: $sha256, size: $size}]' <<<"$parts")
  done
  # each derivation's hash, for `stale`
  jq -n --argjson parts "$parts" --argjson drvs "$(cut -c12-43 <<<"$drvs" | jq -R . | jq -sc .)" \
    '{parts: $parts, drvs: $drvs}' > "$dir/prebuilt.json"
  jq .parts "$dir/prebuilt.json"
  echo
  echo "To publish (the coordinator's step), then commit prebuilt.json as tests/prebuilt.json:"
  echo "  gh release create $tag --latest=false --title $tag --notes 'CI test input: the VM tests crates' $dir/crates.tar.part-*"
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
  [ -f "$pin" ] || { echo "no $pin: nothing published, every crate is built" >&2; return 0; }
  mkdir -p "$dir/parts" "$dir/cache"
  while read -r url sha; do
    i=$((i + 1))
    if ! curl -sSfL --retry 3 -o "$dir/parts/$(printf %03d $i)" "$url"; then
      echo "::warning::$url did not download: every crate is built" >&2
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
stale) stale "$2" ;;
prune) prune "$2" "$3" ;;
*) sed -n '2,18p' "$0"; exit 2 ;;
esac
