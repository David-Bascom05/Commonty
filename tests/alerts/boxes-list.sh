# What the box report says of the boxes storing with it (os/base/alerts/report.sh):
# run as the report runs its functions, with the list's program a stand-in.
# usage: boxes-list.sh <report.sh>
set -euo pipefail

sed -n '/^check() {/,/^}/p; /^boxes() {/,/^}/p; /^listing() {/,/^}/p; /^alone() {/,/^}/p; /^storage() {/,/^}/p; /^homes() {/,/^}/p' "$1" >fns.sh
cat >peers <<'END'
#!/bin/sh
[ "$1" = peers ] || exit 2
[ -e "$ANSWER" ] || exit 1
cat "$ANSWER"
END
chmod +x peers
export BOX=home1 STORAGE_ALONE=1 STORAGE_PEERS=$PWD/peers ANSWER=$PWD/answer STATE_DIRECTORY=$PWD/state
journalctl() { [ -z "${LOG:-}" ] || printf '%s\n' "$LOG"; }
# shellcheck source=/dev/null
. ./fns.sh

fail() {
  echo "FAIL: $1: $said" >&2
  exit 1
}
# one report: what it says of the list and of storage
report() {
  said=$(boxes && listing && storage)
}
storage_says() { jq -e --argjson ok "$1" 'select(.name == "storage") | .ok == $ok' <<<"$said" >/dev/null; }
list_says() { jq -e --argjson ok "$1" 'select(.name == "boxes-list") | .ok == $ok' <<<"$said" >/dev/null; }
# the list in hand, or the first failure, is this many seconds old
aged() {
  local file=$state/boxes
  [ -e "$file" ] || file=$state/boxes-unread
  sed -i "1s/.*/$(($(date +%s) - $1))/" "$file"
}
state=$STATE_DIRECTORY
fresh() {
  rm -rf "$state" answer
  mkdir -p "$state"
}

# never fetched: nothing is claimed, and after a day it is said as what it is
fresh
report
storage_says true || fail "a list never fetched is not ONE COPY ONLY"
list_says true || fail "not said within a day"
grep -q 'ONE COPY' <<<"$said" && fail "ONE COPY ONLY without a list"
aged 3600
report
list_says true || fail "nor an hour on"
aged 86500
report
list_says false || fail "said after a day"
grep -q 'the list of boxes could not be fetched' <<<"$said" || fail "in true words"
storage_says true || fail "still not ONE COPY ONLY"

# the last list read stands while fetches fail
fresh
printf 'home1\nhome2\n' >answer
report
storage_says true || fail "another box stores"
rm answer
report
storage_says true || fail "a failed fetch changes nothing"
list_says true || fail "not said within a day"
aged 86500
report
storage_says true || fail "the old list is still used"
list_says false || fail "its age is said after a day"
grep -q 'the list read at .* is used' <<<"$said" || fail "with when it was read"
printf 'home1\nhome2\n' >answer
report
list_says true || fail "well once fetched again"

# only a list that was read and names no other box says ONE COPY ONLY
fresh
printf 'home1\n' >answer
report
storage_says false || fail "alone"
grep -q 'ONE COPY ONLY' <<<"$said" || fail "alone, in words"
rm answer
report
storage_says false || fail "still alone while the fetch fails"
# none of its entries check out: the program prints none, and that is alone
fresh
: >answer
report
storage_says false || fail "a list whose signatures do not check fails closed"

# a box whose settings name a peer asks nothing
fresh
STORAGE_ALONE='' report
storage_says true || fail "a named peer"
grep -q boxes-list <<<"$said" && fail "no list to say anything of"
# and one with no storage Worker is alone
fresh
STORAGE_PEERS='' report
storage_says false || fail "no Worker to ask"

# too few homes: said as the piece server last said it, always as a check that
# is well, and nothing from a release that does not protect
says=$(homes)
[ -z "$says" ] || fail "homes, of a server that says nothing"
says=$(LOG=$'homes: well\nhomes: too few' homes)
jq -e '.name == "homes" and .ok and .few' <<<"$says" >/dev/null || fail "too few homes"
says=$(LOG=$'homes: too few\nhomes: well' homes)
jq -e '.name == "homes" and .ok and (has("few") | not)' <<<"$says" >/dev/null || fail "enough homes"
