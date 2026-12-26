# shellcheck shell=bash disable=SC2154 # adb, pkg: walk.sh's
# The phone's sign-in in its real window: no walk, no made-up device. Each
# way in is taken by tapping what the screen shows, and the answer on screen
# must be the real device's. The test machine has no network, so the answer
# for a way that reaches the accounts service is that it cannot be reached:
# the buttons, the page's scripts, the calls into the app, the phone's
# keystore and the camera's screen are what this proves, not an account.
# Sourced by walk.sh with the app just installed and showing its first screen

dump() { $adb exec-out uiautomator dump /dev/tty 2>/dev/null | tr '>' '\n'; }
# the middle of the nth (`$3`) thing on screen of the kind `$1` whose line holds `$2`
middle() {
  dump | grep -F -- "class=\"android.widget.$1\"" | grep -F -- "$2" | sed -n "${3:-1}p" |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' |
    awk '$3 > $1 && $4 > $2 { print int(($1 + $3) / 2), int(($2 + $4) / 2) }'
}
# tapped once it is on screen, scrolled to if it is further down
touch_at() {
  local end at
  end=$(( $(date +%s) + 60 ))
  until at=$(middle "$1" "$2" "${3:-1}") && [ -n "$at" ]; do
    if [ "$(date +%s)" -ge "$end" ]; then say "sign-in: nothing to tap: $1 $2"; dump >&2; return 1; fi
    $adb shell input swipe 540 1800 540 900 200
    sleep 0.5
  done
  # shellcheck disable=SC2086
  $adb shell input tap $at
}
# read whole first: under walk.sh's pipefail a `grep -q` that stops early
# fails the pipe that feeds it, and a screen that says it reads as not
says() { local d; d=$(dump); grep -qF -- "$1" <<<"$d"; }
# within `$3` seconds (90): an app answering by itself takes one, a way to a
# service that never answers 15 (accounts.md, No answer) and the screen's read
expect() {
  most=${3:-90} until_ok "the sign-in saying: $1" says "$1" || { dump >&2; log >&2; return 1; }
  say "sign-in: $2: $1"
}
# a button or a link by its words; the nth field
button() { touch_at Button "\"$1\""; }
field() { touch_at EditText '' "$1"; }

# the app's window and whatever is in front of it
focus() { local d; d=$($adb shell dumpsys window); grep -m1 mCurrentFocus <<<"$d" | tr -d '\r'; }

# without a screen lock the device can make no key: it says so first, its
# button opens Android's screen for one, and back with one it goes on by itself
says "Set a screen lock on this phone first" || { dump >&2; exit 1; }
button 'Set a screen lock'
settings() { local f; f=$(focus); grep -qF "com.android.settings" <<<"$f"; }
most=60 until_ok "Android's screen lock settings" settings || {
  # scratch: was the tap lost, or the call?
  $adb logcat -d -v time 2>/dev/null | grep -iE "START u0|Phone  |chromium|Console|org.commonty|InputDispatcher|SetNewPassword" | tail -60 | sed 's/^/  probe: /' >&2
  $adb shell dumpsys input 2>/dev/null | grep -A14 "RecentQueue" | sed 's/^/  probe: /' >&2
  say "probe: middle is $(middle Button '"Set a screen lock"')"
  button 'Set a screen lock'; sleep 10
  say "probe: after a second tap: $(focus)"
  $adb shell am start -a android.app.action.SET_NEW_PASSWORD >&2; sleep 6
  say "probe: started by hand: $(focus)"
  $adb logcat -d -v time -s ActivityTaskManager:I 2>/dev/null | tail -12 | sed 's/^/  probe: /' >&2
  exit 1; }
say "sign-in: without a screen lock, the button opened $(focus | awk '{print $NF}')"
set_pin
gone_on() { says "Join with an invite" || { settings && $adb shell input keyevent KEYCODE_BACK; false; }; }
most=60 until_ok "back with a screen lock, the first screen by itself" gone_on || { dump >&2; log >&2; exit 1; }
say "sign-in: with a screen lock, the app went on by itself"

# a signed-in device's code, typed: a part of one is refused by the app
button 'Type the code instead'
field 1
$adb shell input text K7D2
button 'Continue'
expect "That code is not complete" "a typed code reached the app"

# a username and password
button 'Back to sign in'
button 'I have a username and password'
field 1
$adb shell input text nobodyhere
field 2
$adb shell input text not-a-real-password
button 'Sign in'
expect "cannot be reached" "a password sign-in reached for the service" 25

# this phone showing its own code: its key is made in the phone's keystore
# before the service is asked. From a fresh screen, so what it says is its own
button 'Back to scanning'
button 'I have a username and password'
gone_quiet() { ! says "cannot be reached"; }
most=30 until_ok "a fresh sign-in screen" gone_quiet
button 'Show a code for a signed-in device'
expect "cannot be reached" "showing a code reached for the service" 25

# the camera: the first screen's own button opens it, and closing it is not
# an error
button 'Back to scanning'
button 'Scan a code from your computer'
camera() { local f; f=$(focus); grep -qE "GrantPermissions|CaptureActivity" <<<"$f"; }
most=60 until_ok "the camera's screen" camera || { dump >&2; log >&2; exit 1; }
say "sign-in: the scan button opened $(focus | awk '{print $NF}')"
closed() { says "Join with an invite" || { $adb shell input keyevent KEYCODE_BACK; false; }; }
most=60 until_ok "back on the first screen" closed

# nothing of this left for the walk: the app as installed, the phone unlocked
$adb shell locksettings clear --old 1111 >&2
$adb shell pm clear $pkg >&2
