# shellcheck shell=bash disable=SC2154 # adb, pkg: walk.sh's
# The phone's sign-in in its real window: no walk, no made-up device. Each
# way in is taken by tapping what the screen shows, and the answer on screen
# must be the real device's. The test machine has no network, so the answer
# for a way that reaches the accounts service is that it cannot be reached:
# the buttons, the page's scripts, the calls into the app, the phone's
# keystore and the camera's screen are what this proves, not an account.
# Sourced by walk.sh with the app just installed and showing its first screen

# the app's window and whatever is in front of it
focus() { local d; d=$($adb shell dumpsys window); grep -m1 mCurrentFocus <<<"$d" | tr -d '\r'; }

# without a screen lock the device can make no key: it says so first, its
# button opens Android's screen for one, and back with one it goes on by itself
says "Set a screen lock on this phone first" || { dump >&2; exit 1; }
button 'Set a screen lock'
settings() { local f; f=$(focus); grep -qF "com.android.settings" <<<"$f"; }
most=60 until_ok "Android's screen lock settings" settings || { dump >&2; log >&2; exit 1; }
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
scanner_gone() { local a; a=$($adb shell dumpsys activity activities); ! grep -q 'Hist .*CaptureActivity' <<<"$a"; }
most=30 until_ok "the scanner's screen gone" scanner_gone
