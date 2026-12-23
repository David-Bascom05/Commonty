# shellcheck shell=bash disable=SC2154 # adb, pkg: walk.sh's; dump and the rest: signin.sh's
# What comes after signing in, as a person does it: the real app and the real
# device, signed up with an invite at a made-up fleet's users service on this
# machine (commonty-users-local, reached over `adb reverse`; the app takes its
# address from test-fleet.json, which only a debuggable build reads). Then the
# first unlock, a lock while an upload waits on a box that has gone silent, an
# hour away, the service gone and back, and the network lost and regained with
# the app open. The box is commonty-storage-box on this machine, reached the
# same way. Sourced by walk.sh after signin.sh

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
owner=$(printf '05%.0s' {1..32})
admin=$("$userslocal" admin-key)

# a box of this made-up fleet's, which takes its members from that service
boxport=7480
printf '{"listen":"127.0.0.1:%s","data":"%s/boxdata","key_file":"%s/boxkey","name":"testbox","users":"http://127.0.0.1:%s","users_owner":"%s","users_names_key":"%s","admin_keys":["%s"],"transport":false}' \
  "$boxport" "$PWD" "$PWD" "$port" "$owner" "$names" "$admin" > box.json
boxkey=$("$storagebox" --config box.json key)
"$storagebox" --config box.json serve > box.log 2>&1 &
boxpid=$!
box_serving() { grep -q "serving 1 disk" box.log; }
most=30 until_ok "the box serving" box_serving || { cat box.log >&2; exit 1; }
printf '{"usersUrl":"http://127.0.0.1:%s","usersOwner":"%s","adminKeys":["%s"],"usersNamesKey":"%s","sshDomain":"commonty.org","testBoxes":[{"key":"%s","url":"http://127.0.0.1:%s"}]}' \
  "$port" "$owner" "$admin" "$names" "$boxkey" "$boxport" > test-fleet.json
reach() { $adb reverse "tcp:$port" "tcp:$port" >&2; }
reach
$adb reverse "tcp:$boxport" "tcp:$boxport" >&2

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

# a lock while something uploads: the box goes silent (stopped, its port still
# taking connections), a new page waits on it, and the phone is locked. It
# unlocks as fast as ever, and what waited goes up once the box answers
kept() { find boxdata -type f | wc -l; }
quiet() { local n; n=$(kept); sleep 10; [ "$n" = "$(kept)" ] && [ "$n" -gt 0 ]; }
most=180 until_ok "the sign-up's files on the box" quiet || { cat box.log >&2; log >&2; exit 1; }
button 'Pages'
expect "No pages yet" "Pages, empty" 30
before=$(kept)
kill -STOP "$boxpid"
button 'New page'
sleep 8 # the upload gathered and on its way to the box
unlock_phone
expect '"Unlock"' "with an upload waiting: the app is locked" 30
button 'Unlock'
opened() { ! says '"Unlock"' && says "Pages"; }
most=20 until_ok "unlocked, the box still silent" opened || { dump >&2; log >&2; exit 1; }
say "after: unlocked while the box was silent"
[ "$(kept)" = "$before" ] || { say "after: the stopped box took files"; exit 1; }
kill -CONT "$boxpid"
went_up() { [ "$(kept)" -gt "$before" ]; }
most=240 until_ok "what waited, on the box" went_up || { cat box.log >&2; log >&2; exit 1; }
say "after: the box back, and what waited went up"
# to Home, as the steps below expect
open_home() { at_home || { $adb shell input keyevent KEYCODE_BACK; false; }; }
most=30 until_ok "Home again" open_home || { dump >&2; log >&2; exit 1; }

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

# the network lost and regained with the app open, nobody touching it: said
# and taken back by the app's own look (online.rs). adb, and what is reached
# over it, outlives the emulator's network, so the service goes with it: its
# port first, which nothing notices until something asks, and the services
# were asked a moment ago, so only the lost network asks within the hour
network() { $adb shell svc wifi "$1" >&2; $adb shell svc data "$1" >&2; }
routes() { $adb shell 'ip route show table all; dumpsys connectivity | grep -i "default network"' >&2 || true; }
$adb reverse --remove "tcp:$port"
network disable
most=20 until_ok "offline said, the network lost" says "Offline. Showing" || { routes; dump >&2; log >&2; exit 1; }
at_home || { say "after: network lost, something left Home"; dump >&2; exit 1; }
say "after: the network lost: offline said by itself, and nothing left Home"
reach
network enable
most=90 until_ok "online again, the network back" online || { routes; dump >&2; log >&2; exit 1; }
at_home || { say "after: network back, something left Home"; dump >&2; exit 1; }
say "after: the network back: no longer offline, nothing pressed"

# nothing of this left for the walk
kill "$userspid" "$boxpid"
$adb reverse --remove "tcp:$port"
$adb reverse --remove "tcp:$boxport"
$adb shell settings put global auto_time 1
$adb shell locksettings clear --old 1111 >&2
$adb shell pm clear $pkg >&2
