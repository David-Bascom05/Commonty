#!/usr/bin/env bash
# Offline, on the admin's laptop: sign one updater package of an app release
# with the update key (docs/internal/releases.md, App releases). Only a package
# GitHub built is signed: the bundle of the app workflow's run for the push of
# the tag app-v0.N, which points at <commit>, a commit on main that passed
# every required check. The artifact's bytes must match the digest GitHub
# recorded for it. Never a file from elsewhere.
#   app/sign-update.sh <0.N> <commit> <platform> <file in the artifact> [<out dir>]
# e.g. app/sign-update.sh 0.8 <sha> linux-x86_64 appimage/Commonty_0.8.0_amd64.AppImage
# Writes the package, <package>.minisig and <package>.sig into <out dir> (here).
set -euo pipefail
[ "$#" -ge 4 ] && [ "$#" -le 5 ] || {
  echo "usage: $0 <0.N> <commit> <platform> <file in the artifact> [<out dir>]" >&2; exit 2; }
version=$1
rev=$2
platform=$3
inside=$4
out=${5:-.}
repo_slug=David-Bascom05/Commonty
[[ $version =~ ^0\.[1-9][0-9]*$ ]] || { echo "the version is 0.N" >&2; exit 1; }
[[ $rev =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] || { echo "the commit is a full id" >&2; exit 1; }
[[ $platform =~ ^[a-z0-9]+-[a-z0-9_]+$ ]] || { echo "invalid platform" >&2; exit 1; }
case "/$inside/" in */../*|*/./*|//*) echo "invalid path in the artifact" >&2; exit 1;; esac
tag=app-v$version
package=$out/$(basename "$inside")
[ ! -e "$package" ] && [ ! -e "$package.minisig" ] && [ ! -e "$package.sig" ] \
  || { echo "$package is here already" >&2; exit 1; }
repo=$(git rev-parse --show-toplevel)
keys=${COMMONTY_KEYS:-$HOME/.config/commonty-os/keys}
tools() { nix shell --inputs-from "$repo" nixpkgs#minisign -c "$@"; }
api() { gh api -H 'Accept: application/vnd.github+json' "repos/$repo_slug/$1"; }

# the commit: on main, and every required check passed on its push to main
"${COMMONTY:-commonty}" checks "$rev"

# the tag names exactly that commit (an annotated tag is followed to its commit)
ref=$(api "git/ref/tags/$tag")
kind=$(jq -r .object.type <<<"$ref")
sha=$(jq -r .object.sha <<<"$ref")
[ "$kind" = tag ] && sha=$(api "git/tags/$sha" | jq -r 'select(.object.type == "commit") | .object.sha')
[ "$sha" = "$rev" ] || { echo "$tag is $sha, not $rev" >&2; exit 1; }

# the app workflow's finished, passing run for the push of that tag, in this repository
run=$(api "actions/runs?head_sha=$rev&event=push&per_page=100" | jq -r --arg tag "$tag" --arg repo "$repo_slug" --arg rev "$rev" '
  [.workflow_runs[]
   | select(.path == ".github/workflows/app.yml" and .event == "push" and .head_branch == $tag
            and .head_sha == $rev and .head_repository.full_name == $repo)]
  | max_by(.run_number) // empty
  | select(.status == "completed" and .conclusion == "success") | .id')
[ -n "$run" ] || { echo "no passing app run for the push of $tag at $rev" >&2; exit 1; }

# its bundle for this platform, and the digest GitHub recorded when it was uploaded
artifact=$(api "actions/runs/$run/artifacts?per_page=100" | jq -c --arg name "app-$platform" '
  [.artifacts[] | select(.name == $name and .expired == false)] | if length == 1 then .[0] else empty end')
[ -n "$artifact" ] || { echo "run $run has no app-$platform bundle" >&2; exit 1; }
digest=$(jq -r '.digest // empty' <<<"$artifact")
[[ $digest =~ ^sha256:[0-9a-f]{64}$ ]] || { echo "GitHub recorded no digest for app-$platform" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
api "actions/artifacts/$(jq -r .id <<<"$artifact")/zip" > "$work/bundle.zip"
got=sha256:$(sha256sum "$work/bundle.zip" | cut -d' ' -f1)
[ "$got" = "$digest" ] || { echo "the bundle is $got, GitHub recorded $digest" >&2; exit 1; }
# only the one file asked for comes out, never a path leading elsewhere
python3 -I - "$work/bundle.zip" "$inside" "$work/package" <<'PY'
import shutil, sys, zipfile
archive, name, dest = sys.argv[1:]
with zipfile.ZipFile(archive) as z:
    found = [i for i in z.infolist() if i.filename == name and not i.is_dir()]
    if len(found) != 1:
        sys.exit(f"{name} is not in the bundle")
    with z.open(found[0]) as src, open(dest, "wb") as dst:
        shutil.copyfileobj(src, dst)
PY
mkdir -p "$out"
cp "$work/package" "$package"

# Tauri's key file is a minisign secret key in base64, with an empty
# password: given on stdin, so the script runs without a terminal. The
# trusted comment names the version, which the app requires, and the commit
echo | tools minisign -S -s <(base64 -d "$keys/app-update") -m "$package" -x "$package.minisig" \
  -t "timestamp:$(date +%s)	file:$(basename "$package")	version:$version.0	rev:$rev"
# checked against the update key the app holds
pub=$(python3 -c 'import json,sys,base64; print(base64.b64decode(json.load(open(sys.argv[1]))["plugins"]["updater"]["pubkey"]).decode().splitlines()[1])' \
  "$repo/app/tauri/tauri.conf.json")
tools minisign -V -P "$pub" -m "$package" -x "$package.minisig" -q
base64 -w0 "$package.minisig" > "$package.sig"
echo "signed $package: GitHub's bundle from run $run, version $version.0, commit $rev" >&2
