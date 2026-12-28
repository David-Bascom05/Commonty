# shellcheck shell=bash disable=SC2154 # adb, pkg: walk.sh's; dump and the rest: signin.sh's
# What comes after signing in, as a person does it: the real app and the real
# device, signed up with an invite at a made-up fleet's users service on this
# machine (commonty-users-local, reached over `adb reverse`; the app takes its
# address from test-fleet.json, which only a debuggable build reads). Then the
# first unlock, an hour away, and the service gone and back. No box: nothing
# uploads here. Sourced by walk.sh after signin.sh

port=8788
: > users.log
# a made-up fleet's seed, fresh each run, on stdin as the command takes seeds
# (from a file: a background command's stdin is otherwise /dev/null)
(umask 077; head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > names.seed)
"$userslocal" invite "127.0.0.1:$port" - < names.seed > users.log 2>&1 &
userspid=$!
users_serving() { grep -q "serving the users log" users.log; }
most=30 until_ok "the users service serving" users_serving || { cat users.log >&2; exit 1; }
code=$(sed -n 's/^Invite code: //p' users.log)
names=$(sed -n 's/.*names key \([0-9a-f]*\),.*/\1/p' users.log)
printf '{"usersUrl":"http://127.0.0.1:%s","usersOwner":"%s","adminKeys":["%s"],"usersNamesKey":"%s","sshDomain":"commonty.org"}' \
  "$port" "$(printf '05%.0s' {1..32})" "$("$userslocal" admin-key)" "$names" > test-fleet.json
reach() { $adb reverse "tcp:$port" "tcp:$port" >&2; }
reach

set_pin
$adb shell pm grant $pkg android.permission.POST_NOTIFICATIONS
$adb shell run-as $pkg mkdir -p files
$adb shell "run-as $pkg sh -c 'cat > files/test-fleet.json'" < test-fleet.json
$adb logcat -c
open_app() { $adb shell am start -W -n $pkg/.MainActivity >&2; }
open_app

# sign-up: the invite, a username, the recovery key shown and typed back
button 'Join with an invite'
field 1
$adb shell input text "$code"
button 'Continue'
expect "Choose a username" "the invite taken"
field 1
$adb shell input text david
button 'Continue'
expect "Save your recovery key" "a username held" 30
key=$(dump | grep -o 'CRK1\(-[A-Z0-9]\{5\}\)\+' | head -1) || true
[ -n "$key" ] || { say "after: no recovery key on screen"; exit 1; }
touch_at Button 'saved it'
expect "Check your recovery key" "the two groups asked"
i=0
for g in $(dump | grep -o 'Group [0-9]\+' | awk '!had[$2]++ { print $2 }'); do
  i=$((i + 1))
  field "$i"
  $adb shell input text "$(cut -d- -f$((g + 1)) <<<"$key")"
done
button 'Create account'
at_home() { says '"Files"' && says '"Photos"' && says '"Mail"'; }
most=60 until_ok "Home, signed up" at_home || { dump >&2; log >&2; exit 1; }
say "after: signed up and on Home"

# the phone locked and unlocked: the app locks with it, and opens with one tap
unlock_phone() {
  $adb shell input keyevent KEYCODE_SLEEP
  asleep() { ! awake_power; }
  most=30 until_ok "the emulator asleep" asleep
  $adb shell input keyevent KEYCODE_WAKEUP
  lock_screen() { awake_power && $adb shell dumpsys window | grep -q "isKeyguardShowing=true"; }
  most=30 until_ok "the lock screen" lock_screen
  $adb shell input keyevent KEYCODE_MENU
  most=30 until_ok "the PIN pad" screen_says "com.android.systemui:id/pinEntry"
  $adb shell input text 1111
  $adb shell input keyevent KEYCODE_ENTER
  most=30 until_ok "the emulator unlocked" awake
}
unlock_app() {
  expect '"Unlock"' "$1: the app is locked" 30
  button 'Unlock'
  most=30 until_ok "Home, unlocked" at_home || { dump >&2; log >&2; exit 1; }
  say "after: $1: unlocked to Home"
}
unlock_phone
unlock_app "after the phone was locked"

# put away for an hour: the clock is moved on, as the idle lock reads it
service() { local s; s=$($adb shell dumpsys activity services $pkg); grep -q UnlockedService <<<"$s"; }
no_service() { ! service; }
$adb shell input keyevent KEYCODE_HOME
most=30 until_ok "unlocked off the screen" service
$adb shell settings put global auto_time 0
real=$($adb shell date +%s | tr -d '\r')
$adb shell su 0 date -s "@$((real + 3660))" >&2
most=60 until_ok "locked after an hour away" no_service || { log >&2; exit 1; }
$adb shell su 0 date -s "@$(date +%s)" >&2
open_app
unlock_app "back after an hour"

# the service gone: an unlock still shows everything the device knew, and says
# it is offline; back, and it says so no more
$adb reverse --remove "tcp:$port"
unlock_phone
unlock_app "with the service gone"
# said within seconds of an unlock nothing answered (online.rs)
most=15 until_ok "saying it is offline" says "Offline. Showing" || { dump >&2; log >&2; exit 1; }
at_home || { say "after: offline, something left Home"; dump >&2; exit 1; }
say "after: offline said, and nothing left Home"
reach
button 'Try now'
online() { ! says "Offline. Showing"; }
most=60 until_ok "back online" online || { dump >&2; log >&2; exit 1; }
at_home || { say "after: back online, something left Home"; dump >&2; exit 1; }
say "after: the service back, and no longer offline"

# A login filled in another app through the phone's own autofill
# (docs/design/passwords.md, Filling on a phone): kept for that app in the real
# vault, offered under its field after the phone was told to fill with Commonty,
# and not a word of it while the app is locked
other=org.commonty.testdistributor
$adb install -r "$distributor" >&2
# every window, the system's list under a field with them
windows() { $adb shell uiautomator dump --windows /sdcard/w.xml >/dev/null 2>&1; $adb exec-out cat /sdcard/w.xml 2>/dev/null | tr '>' '\n'; }
offered() { local w; w=$(windows); grep -qF -- "text=\"$1\"" <<<"$w"; }
press_offered() {
  local at
  at=$(windows | grep -F -- "text=\"$1\"" | head -1 | sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | awk '{ print int(($1 + $3) / 2), int(($2 + $4) / 2) }')
  # shellcheck disable=SC2086
  $adb shell input tap $at
}
# the phone's own check of the person: its PIN
prove() {
  proving() { $adb shell dumpsys window | grep -qiE "BiometricPrompt|ConfirmLockPassword|ConfirmDeviceCredential"; }
  most=30 until_ok "the phone asks for its PIN" proving || { windows >&2; exit 1; }
  $adb shell input text 1111
  $adb shell input keyevent KEYCODE_ENTER
}
button 'Passwords'
button 'Set up'
prove
button 'Add a login'
i=0
for words in Shop ana@mail.example made-up-1 GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ "androidapp://$other"; do
  i=$((i + 1))
  field "$i"
  $adb shell input text "$words"
done
button 'Save'
expect "Saved" "a login kept for the other app" 30
$adb shell settings put secure autofill_service $pkg/.FillService
sign_in_there() {
  $adb shell am force-stop $other
  $adb shell am start -W -n $other/.Form >&2
  touch_at EditText '' 1
}
sign_in_there
most=30 until_ok "the login under the other app's field" offered Shop || { windows >&2; log >&2; exit 1; }
press_offered Shop
filled() { $adb shell dumpsys window | grep mCurrentFocus | grep -q "$other/.Form" && says "ana@mail.example"; }
most=30 until_ok "the user name filled" filled || { windows >&2; log >&2; exit 1; }
$adb logcat -c
touch_at Button 'Sign in'
signed() { $adb logcat -d -s TestForm | grep -qF "signed in: ana@mail.example made-up-1"; }
most=20 until_ok "both filled in the other app" signed || { $adb logcat -d -s TestForm >&2; exit 1; }
say "after: a login filled in another app"
# its one-time code, a digit into each of six boxes
$adb shell am start -W -n $other/.Code >&2
touch_at EditText '' 1
most=30 until_ok "the login under a box for its code" offered Shop || { windows >&2; log >&2; exit 1; }
$adb logcat -c
press_offered Shop
coded() { touch_at Button 'Go on' && $adb logcat -d -s TestForm | grep -qE "code: [0-9]{6}\b"; }
most=30 until_ok "six digits in six boxes" coded || { windows >&2; $adb logcat -d -s TestForm >&2; exit 1; }
say "after: a one-time code filled in another app"
# another one typed there by hand: the system asks, and after a yes it is in
# the real vault, and offered the next time
sign_in_there
$adb shell input text bea@mail.example
touch_at EditText '' 2
$adb shell input text made-up-2
$adb shell input keyevent KEYCODE_BACK
touch_at Button 'Sign in'
yes_there() { windows | grep -qF 'resource-id="android:id/autofill_save_yes"'; }
most=30 until_ok "the system asks to keep it" yes_there || { windows >&2; log >&2; exit 1; }
at=$(windows | grep -F 'resource-id="android:id/autofill_save_yes"' | head -1 | sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' | awk '{ print int(($1 + $3) / 2), int(($2 + $4) / 2) }')
# shellcheck disable=SC2086
$adb shell input tap $at
kept() { sign_in_there; sleep 1; offered bea@mail.example; }
most=60 until_ok "the typed login offered" kept || { windows >&2; log >&2; exit 1; }
say "after: a login typed in another app, kept"
# the phone locked: the app with it, and only that is said
unlock_phone
sign_in_there
most=30 until_ok "locked: only that it is" offered 'Unlock Commonty' || { windows >&2; log >&2; exit 1; }
if offered Shop; then say "after: a locked app told a login's name"; exit 1; fi
say "after: locked, and nothing told"
$adb shell settings delete secure autofill_service >&2
$adb uninstall $other >&2
open_app

# nothing of this left for the walk
kill "$userspid"
$adb reverse --remove "tcp:$port"
$adb shell settings put global auto_time 1
$adb shell locksettings clear --old 1111 >&2
$adb shell pm clear $pkg >&2
