# The CI image in use stays listed until the next one is built, and one that is
# built is listed (os/services/ci/images.nix). $1 and $2 are the script with two
# pins whose guests speak protocol 4 and 5, with a made-up nix
# (tests/default.nix): an image is a file named after its revision.
set -eu
w=$(mktemp -d)
mkdir -p "$w/var" "$w/store"
export IMAGES=$w/store
for n in 4 5; do
  sed "s|/var/lib|$w/var|g; s|df --output=size,avail -B1G /nix|printf '1000 900\\\\n'|" "$1" > "$w/$n"
  chmod +x "$w/$n"
  shift
done
list=$w/var/commonty-ci-installed/images.json
look() { "$w/$1" > "$w/said" 2>&1 || { cat "$w/said"; exit 1; }; }
# what a host of protocol $1 runs jobs in (adapter.rs, ready_images)
runs() { jq -r --argjson g "$1" '[.[] | select(.guest_protocol == $g and (.previous | not)) | .name] | join(" ")' "$list"; }
has() { [ "$(runs "$1")" = nixos ] || { echo "$2: not listed"; cat "$w/said" "$list"; exit 1; }; }

look 4; has 4 "the first image, built"
FAILS=1 look 5; has 4 "the image in use, the next one not built"
[ -z "$(runs 5)" ]
look 5; has 5 "the next one, built"
[ "$(jq length "$list")" = 2 ]
echo '{}' > "$list"
look 5; has 5 "one that was built before"
look 5; has 5 "and at the next look"
echo ok
