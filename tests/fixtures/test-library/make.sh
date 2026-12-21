#!/usr/bin/env bash
# The test account's library from recipe.json, in a folder outside the
# repository (docs/internal/test-account.md). The same recipe makes the same
# files: the film and the raw files are fetched and checked by digest, the
# photos drawn by ffmpeg, dated and placed by exiftool, some as HEIC.
#   make.sh [out]   (out: /home/david-bascom/data/test-account-library)
# Kept fetches go in $TEST_LIBRARY_CACHE (out/../test-library-cache).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-/home/david-bascom/data/test-account-library}
cache=${TEST_LIBRARY_CACHE:-$(dirname "$out")/test-library-cache}
if [ -z "${TEST_LIBRARY_TOOLS:-}" ]; then
  exec env TEST_LIBRARY_TOOLS=1 nix shell nixpkgs#exiftool nixpkgs#libheif nixpkgs#ffmpeg-headless nixpkgs#unzip nixpkgs#git -c "$0" "$out"
fi
recipe=$here/recipe.json
# a value of the recipe by its path (raw.0.name); "#" for a list's length (#raw)
j() { python3 -I -c "
import json, sys
v = json.load(open(sys.argv[1])); p = sys.argv[2]; n = p.startswith('#')
for k in p.lstrip('#').split('.'):
    v = v[int(k)] if isinstance(v, list) else v[k]
print(len(v) if n else v)" "$recipe" "$1"; }
mkdir -p "$out/movies" "$out/photos" "$cache/raw"
work=$(mktemp -d "$out/.work.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
ok() { [ -f "$1" ] && [ "$(sha256sum "$1" | cut -c1-64)" = "$2" ]; }

# the film: the copy kept beside the movies tests, else Blender's own
film=$(j "film.name"); sum=$(j "film.sha256")
if ! ok "$out/movies/$film" "$sum"; then
  local_copy=/home/david-bascom/data/movies-test/$film
  if ok "$local_copy" "$sum"; then
    cp --reflink=auto "$local_copy" "$out/movies/$film"
  else
    curl -sSfL -o "$work/film.zip" "$(j "film.url")"
    unzip -q -o "$work/film.zip" -d "$work/film"
    find "$work/film" -name "$film" -exec mv {} "$out/movies/$film" \;
  fi
  ok "$out/movies/$film" "$sum" || { echo "make.sh: $film does not match the recipe" >&2; exit 1; }
fi

# where and when each photo is: dates in turn, every few a place
n_dates=$(j "#dates"); n_places=$(j "#places")
located=$(j "photos.located")
stamp() { # index -> exiftool arguments
  local i=$1 date place lat lon
  date=$(j "dates.$((i % n_dates))")
  set -- "-DateTimeOriginal=${date//-/:} $(printf '%02d:%02d:%02d' $((8 + i % 12)) $((i * 7 % 60)) $((i * 13 % 60)))" "-Make=Commonty Test" "-Model=Generated"
  if python3 -I -c "import sys; sys.exit(0 if (int(sys.argv[1]) * 0.618034) % 1 < float(sys.argv[2]) else 1)" "$i" "$located"; then
    place=$((i % n_places)); lat=$(j "places.$place.lat"); lon=$(j "places.$place.lon")
    set -- "$@" "-GPSLatitude=${lat#-}" "-GPSLatitudeRef=$([ "${lat#-}" = "$lat" ] && echo N || echo S)" \
      "-GPSLongitude=${lon#-}" "-GPSLongitudeRef=$([ "${lon#-}" = "$lon" ] && echo E || echo W)"
  fi
  printf '%s\n' "$@"
}

# the raw files, fetched once, then each copy dated and placed of its own
copies=$(j "rawCopies"); n_raw=$(j "#raw")
for r in $(seq 0 $((n_raw - 1))); do
  name=$(j "raw.$r.name"); sum=$(j "raw.$r.sha256")
  ok "$cache/raw/$name" "$sum" || curl -sSfL -o "$cache/raw/$name" "$(j "raw.$r.url")"
  ok "$cache/raw/$name" "$sum" || { echo "make.sh: $name does not match the recipe" >&2; exit 1; }
  for c in $(seq 1 "$copies"); do
    to=$out/photos/raw-$c-$name
    [ -f "$to" ] && continue
    cp "$cache/raw/$name" "$work/$name"
    mapfile -t args < <(stamp $((1000 + r * copies + c)))
    exiftool -q -overwrite_original "${args[@]}" "$work/$name"
    mv "$work/$name" "$to"
  done
done

# the drawn photos: four kinds of picture, each frame its own
jpeg=$(j "photos.jpeg"); heic=$(j "photos.heic")
total=$((jpeg + heic))
if [ "$(find "$out/photos" -name 'photo-*' | wc -l)" -ne "$total" ]; then
  rm -f "$out"/photos/photo-*
  per=$(( (total + 3) / 4 ))
  q=(-hide_banner -loglevel error -y)
  ffmpeg "${q[@]}" -f lavfi -i "mandelbrot=size=1600x1200:rate=4:start_scale=3:end_scale=0.05" -frames:v "$per" -q:v 4 "$work/a-%03d.jpg"
  ffmpeg "${q[@]}" -f lavfi -i "gradients=size=1600x1200:rate=1:nb_colors=5:seed=7:speed=0.2" -frames:v "$per" -q:v 4 "$work/b-%03d.jpg"
  ffmpeg "${q[@]}" -f lavfi -i "cellauto=size=1600x1200:rate=2:rule=110:random_seed=3,format=yuv420p,hue=h=t*40:s=2" -frames:v "$per" -q:v 4 "$work/c-%03d.jpg"
  ffmpeg "${q[@]}" -f lavfi -i "testsrc2=size=1600x1200:rate=1" -frames:v "$per" -q:v 4 "$work/d-%03d.jpg"
  i=0
  for f in "$work"/[abcd]-*.jpg; do
    [ "$i" -lt "$total" ] || break
    mapfile -t args < <(stamp $i)
    exiftool -q -overwrite_original "${args[@]}" "$f"
    if [ "$i" -lt "$heic" ]; then
      heif-enc -q 60 "$f" -o "$out/photos/$(printf 'photo-%03d.heic' $i)" > /dev/null
    else
      mv "$f" "$out/photos/$(printf 'photo-%03d.jpg' $i)"
    fi
    i=$((i + 1))
  done
fi

# a small repository: a README and a script, three commits by a made-up author
repo=$(j "git.repo")
if [ ! -d "$out/git/$repo/.git" ]; then
  rm -rf "$out/git/$repo"; mkdir -p "$out/git/$repo"
  g() { git -C "$out/git/$repo" -c user.name="Test Account" -c user.email="test-account@example.invalid" "$@"; }
  g init -q -b main
  printf '# test-library\n\nA repository the test account keeps.\n' > "$out/git/$repo/README.md"
  GIT_AUTHOR_DATE=2025-01-01T12:00:00Z GIT_COMMITTER_DATE=2025-01-01T12:00:00Z g add -A
  GIT_AUTHOR_DATE=2025-01-01T12:00:00Z GIT_COMMITTER_DATE=2025-01-01T12:00:00Z g commit -q -m "A README"
  printf '#!/bin/sh\necho hello from the test account\n' > "$out/git/$repo/hello.sh"
  GIT_AUTHOR_DATE=2025-01-02T12:00:00Z GIT_COMMITTER_DATE=2025-01-02T12:00:00Z g add -A
  GIT_AUTHOR_DATE=2025-01-02T12:00:00Z GIT_COMMITTER_DATE=2025-01-02T12:00:00Z g commit -q -m "A script"
  # shellcheck disable=SC2016
  printf '\nRun `sh hello.sh`.\n' >> "$out/git/$repo/README.md"
  GIT_AUTHOR_DATE=2025-01-03T12:00:00Z GIT_COMMITTER_DATE=2025-01-03T12:00:00Z g commit -q -am "How to run it"
fi
echo "library in $out: $(find "$out/photos" -type f | wc -l) photos, $(find "$out/movies" -type f | wc -l) film, repository $repo"
