#!/usr/bin/env bash
# The library for words while speaking (core/listen), where tauri.listen.json
# takes it from for the deb, the rpm and the AppImage: tauri/listen, its
# licences beside it. Its build takes about an hour, ONNX Runtime's nearly all
# of it, so it is made once and taken by its hash: tauri/listen.json names the
# published file, its SHA-256, and the key of what it was built from. Run from
# anywhere. Nothing is uploaded here.
#   listen.sh          take it, or build it where it cannot be taken
#   listen.sh take     take it; "made=yes" or "made=no" to stdout. No, when
#                      core/listen changed since or the file did not download;
#                      a file that is not the one named stops the job
#   listen.sh build    build it, with Nix, from this commit's own source
#   listen.sh publish <dir>  build it, write the file and <dir>/listen.json,
#                      print the command that publishes them
set -euo pipefail
cd "$(dirname "$0")"

# what decides the library: its recipe, with every source and flag, its own
# source, and ONNX Runtime's. Not what only checks it, nor the compiler, which flake.lock names: the Nix check `listen`
# builds and tries the library with the newest one
key() {
  (cd ../../core/listen && find package.nix native/listen.cpp native/exports.map native/onnxruntime -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) | sha256sum | cut -c1-16
}

build() {
  local built
  built=$(nix --extra-experimental-features 'nix-command flakes' build --no-link --print-out-paths ../..#checks.x86_64-linux.listen)
  rm -rf listen
  cp -rL --no-preserve=mode "$built" listen
}

take() {
  local url sha tmp
  if [ "$(jq -r .key listen.json)" != "$(key)" ]; then
    echo "::warning::core/listen changed since its library was published: it is built (about an hour). Publish it: listen.sh publish" >&2
    echo made=no
    return 0
  fi
  url=$(jq -r .url listen.json) sha=$(jq -r .sha256 listen.json)
  tmp=$(mktemp -d)
  if ! curl -sSfL --retry 3 -o "$tmp/listen.tar.gz" "$url"; then
    echo "::warning::$url did not download: the library is built (about an hour)" >&2
    rm -rf "$tmp"
    echo made=no
    return 0
  fi
  # a file that is not what the commit names is never packed
  echo "$sha  $tmp/listen.tar.gz" | sha256sum -c --status ||
    { echo "::error::$url is not the file listen.json names" >&2; rm -rf "$tmp"; return 1; }
  rm -rf listen
  mkdir listen
  tar -C listen --no-same-owner --no-same-permissions -xzf "$tmp/listen.tar.gz"
  rm -rf "$tmp"
  echo made=yes
}

publish() {
  local dir tag file
  dir=$(mkdir -p "$1" && cd "$1" && pwd)
  build
  tag=listen-$(key)
  file=commonty-listen-linux-x86_64.tar.gz
  tar -C listen --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode='a+rX,u+w,go-w' -cf - . | gzip -9n > "$dir/$file"
  jq -n --arg key "$(key)" --arg url "https://github.com/David-Bascom05/Commonty/releases/download/$tag/$file" \
    --arg sha256 "$(sha256sum "$dir/$file" | cut -d' ' -f1)" --argjson size "$(stat -c %s "$dir/$file")" \
    '{key: $key, url: $url, sha256: $sha256, size: $size}' | tee "$dir/listen.json"
  echo
  echo "Commit listen.json as app/tauri/listen.json, and publish (the coordinator's step):"
  echo "  gh release create $tag --prerelease --latest=false --title $tag --notes 'The library for words while speaking, built from core/listen by app/tauri/listen.sh' $dir/$file"
}

case ${1:-} in
  '') made=$(take)
    [ "$made" = made=yes ] || build ;;
  take) take ;;
  build) build ;;
  publish) publish "${2:?a folder}" ;;
  *) echo "usage: listen.sh [take|build|publish <dir>]" >&2; exit 2 ;;
esac
