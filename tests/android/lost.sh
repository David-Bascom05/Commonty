# shellcheck shell=bash
# Every device lost, the new one a phone: the app on an Android emulator,
# signed in on its own screens with the recovery key alone, shows what the
# lost device had. Run by a_phone_shows_it_too
# (app/tauri/src/e2e_every_device_lost/phone.rs), which keeps the fleet.
#   lost.sh <apk> <sdk> <folder with test-fleet.json and recovery-key>
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
at=$3
export HOME=$at/phone ANDROID_SDK_ROOT=$sdk ANDROID_HOME=$sdk
export ANDROID_USER_HOME=$HOME/.android ANDROID_AVD_HOME=$HOME/.android/avd ANDROID_EMULATOR_HOME=$HOME/.android
mkdir -p "$ANDROID_AVD_HOME/walk.avd"
adb=$sdk/platform-tools/adb
pkg=org.commonty.app
# shellcheck source=tests/android/phone.sh
. "$(dirname "$0")/phone.sh"

# the fleet of the test, under the same addresses on the phone
grep -o '127\.0\.0\.1:[0-9]*' "$at/test-fleet.json" | cut -d: -f2 | sort -u | while read -r port; do
  $adb reverse "tcp:$port" "tcp:$port" < /dev/null >&2
done
$adb shell "run-as $pkg sh -c 'cat > files/test-fleet.json'" < "$at/test-fleet.json"
$adb shell pm grant $pkg android.permission.POST_NOTIFICATIONS
set_pin

open_app() { $adb shell am start -W -n $pkg/.MainActivity >&2; }
# what is on screen under exactly these words, whatever it is
place_of() {
  dump | grep -F -e "text=\"$1" -e "content-desc=\"$1" | head -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' |
    awk '$3 > $1 && $4 > $2 { print int(($1 + $3) / 2), int(($2 + $4) / 2) }'
}
on_screen() { spot=$(place_of "$1") && [ -n "$spot" ]; }
failed() { dump >&2; log >&2; exit 1; }
tap() {
  # shellcheck disable=SC2310 # tried until it is there
  most=60 until_ok "on screen: $1" on_screen "$1" || failed
  # shellcheck disable=SC2086
  $adb shell input tap $spot
}
# taps `${@:2}` until the screen it leads to says `$1`: a tap on a page that
# is still coming up is lost
onto() {
  local next=$1 end; shift
  end=$(( $(date +%s) + 120 * ${SLOW:-1} ))
  "$@" || failed
  # shellcheck disable=SC2310 # asked until it is there
  until came "$next"; do
    if [ "$(date +%s)" -ge "$end" ]; then say "lost: not on screen after $*: $next"; why; failed; fi
    # gone from the screen: it did lead on, and what comes is on its way
    # shellcheck disable=SC2310
    if on_screen "${@: -1}"; then say "lost: tapped again: $*"; "$@" || failed; fi
  done
}
# within some ten seconds
came() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if says "$1"; then return 0; fi
    sleep 1
  done
  return 1
}
# Mail's button says how many are unread too, so it is not asked for
at_home() { says '"Files"' && says '"Photos"' && says '"Projects"'; }

open_app
onto '"Use your recovery key"' button 'I have a username and password'
onto '"Recovery key"' button 'Use your recovery key'
field 1
$adb shell input text ann
field 2
$adb shell input text "$(cat "$at/recovery-key")"
onto '"Projects"' button 'Continue'
most=120 until_ok "Home, with the recovery key" at_home || failed
say "lost: signed in with the recovery key alone"

# each app from a fresh start, unlocked as a person does
shows() {
  local app=$1; shift
  $adb shell am force-stop $pkg
  open_app
  onto '"Projects"' button 'Unlock'
  most=60 until_ok "Home, unlocked" at_home || failed
  # what is tapped on the way, each until the next is there, then what must be
  set -- "$app" "$@"
  while [ $# -gt 1 ]; do onto "$2" tap "$1"; shift; done
  say "lost: $app shows what the lost device had: $1"
}
shows Files notes.txt "s notes"
shows Pages Trip "Pack the tent"
# not assigned to anyone: on the list of what ann created
shows Projects Created "Paint the door"
# the README's own heading, read from the repository
shows Git garden '"Garden"'
echo "every device lost: the phone shows Files, Pages, Projects and Git as they were"
