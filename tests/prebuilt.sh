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
#   prebuilt.sh take <prebuilt.json> <dir>  fetch, check and unpack into <dir>;
#                          prints the substituter, or nothing when there is
#                          no pin or no download. With COMMONTY_CACHE set (our
#                          own cache's address, docs/design/build-cache.md),
#                          each part is asked of it first, for a short time
#   prebuilt.sh cache <prebuilt.json> <dir>  main's job: fetch the parts from
#                          the release and put them into our cache with
#                          commonty-s3 (on PATH, with its key in AWS_*)
set -euo pipefail

# our cache takes files of 256 MiB: a larger part is kept there in pieces,
# <sha256 of the part>.000 and on
PIECE=${PREBUILT_PIECE:-$((256 << 20))}

make_cache() {
  [ -f tests/default.nix ] || { echo "run from the repository's root"; exit 1; }
  local dir names drvs
  dir=$(mkdir -p "$1" && cd "$1" && pwd)
  shift
  names=$*
  [ -n "$names" ] || names=$(nix eval --json .#checks.x86_64-linux \
    --apply 'c: builtins.filter (n: c.${n} ? driver) (builtins.attrNames c)' | jq -r '.[]')
  drvs=$(for n in $names; do
    nix-store -qR "$(nix eval --raw ".#checks.x86_64-linux.$n.driver.drvPath")"
  done | grep -E '^/nix/store/[a-z0-9]{32}-(rust_|commonty-wrkflw)[^/]*\.drv$' | sort -u)
  echo "$(wc -l <<<"$drvs") crates and engines"
  # shellcheck disable=SC2046
  nix build --no-link --print-out-paths $(sed 's/$/^*/' <<<"$drvs") > "$dir/paths"
  rm -rf "$dir/cache" "$dir"/crates.tar.part-*
  # a binary cache holds whole closures; what nixpkgs' own cache has is then
  # taken out again, and comes from there
  nix copy --to "file://$dir/cache?compression=zstd" --stdin < "$dir/paths"
  prune "$dir/cache" '^Sig: cache.nixos.org-1:'
  # GitHub takes 2 GiB a file
  # and our own cache takes a file of 256 MiB
  tar -C "$dir/cache" -cf - . | split -b 256M -d -a 3 - "$dir/crates.tar.part-"
  rm -rf "$dir/cache"
  local whole tag url parts='[]' f
  whole=$(cat "$dir"/crates.tar.part-* | sha256sum | cut -c1-12)
  tag=ci-inputs-vm-crates-$whole
  url=https://github.com/David-Bascom05/Commonty/releases/download/$tag
  for f in "$dir"/crates.tar.part-*; do
    parts=$(jq -c --arg url "$url/$(basename "$f")" --arg sha256 "$(sha256sum "$f" | cut -d' ' -f1)" \
      --argjson size "$(stat -c %s "$f")" '. + [{url: $url, sha256: $sha256, size: $size}]' <<<"$parts")
  done
  jq -n --argjson parts "$parts" '{parts: $parts}' > "$dir/prebuilt.json"
  jq . "$dir/prebuilt.json"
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

# one part from our own cache, piece by piece: it gives up soon, and is never
# asked twice
from_cache() {
  local sha=$1 size=$2 to=$3 i name
  : >"$to"
  for ((i = 0; i < (size + PIECE - 1) / PIECE; i++)); do
    printf -v name '%s.%03d' "$sha" "$i"
    curl -sSf --connect-timeout 5 --speed-limit 10000000 --speed-time 10 --max-time 240 \
      --max-filesize "$PIECE" "$COMMONTY_CACHE/ci-cache/sha256/$name" >>"$to" || return 1
  done
  echo "$sha  $to" | sha256sum -c --status
}

# only the substituter goes to stdout
take() {
  local pin=$1 dir=$2 url sha size i=0
  [ -f "$pin" ] || { echo "no $pin: nothing published, every crate is built" >&2; return 0; }
  mkdir -p "$dir/parts" "$dir/cache"
  while read -r url sha size; do
    i=$((i + 1))
    if [ -n "${COMMONTY_CACHE:-}" ]; then
      if from_cache "$sha" "$size" "$dir/parts/$(printf %03d $i)"; then
        continue
      fi
      # away, slow or wrong: not asked again in this run
      echo "::warning::our cache did not give $sha: the release's copy is taken" >&2
      rm -f "$dir/parts/$(printf %03d $i)"
      COMMONTY_CACHE=
    fi
    if ! curl -sSfL --retry 3 -o "$dir/parts/$(printf %03d $i)" "$url"; then
      echo "::warning::$url did not download: every crate is built" >&2
      rm -rf "$dir"
      return 0
    fi
    # an asset that is not what the commit names stops the job
    echo "$sha  $dir/parts/$(printf %03d $i)" | sha256sum -c --status ||
      { echo "::error::$url is not the file $pin names" >&2; rm -rf "$dir"; return 1; }
  done < <(jq -r '.parts[] | "\(.url) \(.sha256) \(.size // 0)"' "$pin")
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

# every part put again, so what is pinned is the newest there, then what is
# old or over the cap deleted
fill() {
  local pin=$1 dir=$2 url sha piece
  mkdir -p "$dir"
  while read -r url sha; do
    curl -sSfL --retry 3 -o "$dir/part" "$url"
    echo "$sha  $dir/part" | sha256sum -c --status || { echo "::error::$url is not the file $pin names" >&2; return 1; }
    split -b "$PIECE" -d -a 3 "$dir/part" "$dir/piece."
    rm "$dir/part"
    for piece in "$dir"/piece.*; do
      commonty-s3 put "ci-cache/sha256/$sha.${piece##*.}" "$piece"
      rm "$piece"
    done
  done < <(jq -r '.parts[] | "\(.url) \(.sha256)"' "$pin")
  commonty-s3 delete ci-cache/sha256/ --older-days 14 --keep-bytes $((4 << 30))
}

case ${1:-} in
make) shift; make_cache "$@" ;;
take) take "$2" "$3" ;;
cache) fill "$2" "$3" ;;
prune) prune "$2" "$3" ;;
*) sed -n '2,21p' "$0"; exit 2 ;;
esac
