# shellcheck shell=bash disable=SC2154 # adb, pkg: walk.sh's; dump and the rest: signin.sh's
# What comes after signing in, as a person does it: the real app and the real
# device, signed up with an invite at a made-up fleet's users service on this
# machine (commonty-users-local, reached over `adb reverse`; the app takes its
# address from test-fleet.json, which only a debuggable build reads). Then the
# first unlock, an hour away, and the service gone and back. No box until then;
# with one, photos.sh. Sourced by walk.sh after signin.sh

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
  most=30 until_ok "the PIN pad" pin_pad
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
# Photos' backup from this phone, turned on as a person does it: Android's own
# question, the camera's photos up and its screenshots not, until they are
# chosen; what is on the phone stays as it is
# a picture made here, each its own: the app's window lets no one take a
# screenshot, so screencap writes an empty file while it is in front
picture() {
  node -e '
    const { deflateSync, crc32 } = require("node:zlib"), [w, h, n] = [900, 600, +process.argv[1]];
    const crc = b => { if (crc32) return crc32(b); let c = ~0; for (const x of b) { c ^= x; for (let i = 0; i < 8; i++) c = c >>> 1 ^ (c & 1 ? 0xedb88320 : 0); } return ~c >>> 0; };
    const part = (t, d) => { const b = Buffer.concat([Buffer.from(t), d]), o = Buffer.alloc(b.length + 8); o.writeUInt32BE(d.length); b.copy(o, 4); o.writeUInt32BE(crc(b), b.length + 4); return o; };
    const head = Buffer.alloc(13); head.writeUInt32BE(w); head.writeUInt32BE(h, 4); head[8] = 8; head[9] = 2;
    const rows = Buffer.alloc(h * (w * 3 + 1));
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) rows.set([x * n >> 2 & 255, y * n >> 1 & 255, n * 60 & 255], y * (w * 3 + 1) + 1 + x * 3);
    process.stdout.write(Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), part("IHDR", head), part("IDAT", deflateSync(rows)), part("IEND", Buffer.alloc(0))]));
  ' "$1"
}
pictures=0
photo_on_phone() {
  pictures=$((pictures + 1))
  picture $pictures > "$2"
  $adb shell mkdir -p "/sdcard/$1"
  $adb push -a "$2" "/sdcard/$1/$2" >&2
}
in_gallery() { local g; g=$($adb shell content query --uri content://media/external/images/media --projection relative_path:_display_name | tr -d '\r'); [ "$(grep -c "_display_name=$1" <<<"$g")" -ge 1 ]; }
photo_on_phone DCIM/Camera walk-one.png
photo_on_phone DCIM/Camera walk-two.png
photo_on_phone Pictures/Screenshots walk-screen.png
$adb shell content call --uri content://media --method scan_volume --arg external_primary >&2
most=60 until_ok "the phone's gallery listing them" in_gallery walk-screen.png
sums() { $adb shell 'cd /sdcard && md5sum DCIM/Camera/* Pictures/Screenshots/*'; }
before=$(sums)
# a thing by its words, of whatever kind; the menu's row is dragged to it
by_words() {
  dump | grep -F -- "\"$1\"" | sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' |
    awk '$3 > $1 && $4 > $2 && $3 < 1080 { print int(($1 + $3) / 2), int(($2 + $4) / 2) }' | head -1
}
menu_to() {
  local at row end
  end=$(( $(date +%s) + 60 ))
  while :; do
    # the row's height, by whichever of its words is on the screen
    row=$(by_words Albums | cut -d' ' -f2)
    [ -n "$row" ] || row=$(by_words Trash | cut -d' ' -f2)
    at=$(by_words "$1")
    [ -n "$at" ] && [ "${at#* }" = "$row" ] && break
    if [ "$(date +%s)" -ge "$end" ]; then say "photos: no $1 in the menu"; dump >&2; return 1; fi
    if [ -n "$row" ]; then $adb shell input swipe 900 "$row" 300 "$row" 300; fi
    sleep 0.5
  done
  # shellcheck disable=SC2086
  $adb shell input tap $at
}
open_photos() { local at; at=$(by_words Photos) || true; [ -n "$at" ] || return 1
  # shellcheck disable=SC2086
  $adb shell input tap $at; says '"Albums"'; }
most=60 until_ok "Photos opened" open_photos || { dump >&2; log >&2; exit 1; }
menu_to 'Backup and Trash'
expect "Backup from this phone" "the backup's page" 30
# a WebView of before 2024 calls a switch a toggle button
switch() { local kind=Switch; [ -z "$(middle ToggleButton "\"$1\"")" ] || kind=ToggleButton; touch_at $kind "\"$1\""; }
switch 'Back up new photos and videos'
asked() { local f; f=$(focus); grep -qF GrantPermissions <<<"$f"; }
most=30 until_ok "Android asking for the photos" asked || { dump >&2; log >&2; exit 1; }
touch_at Button 'permission_allow_button'
in_photos() { expect "Everything is in Photos" "$1" 90 || {
  $adb shell "date +%s; content query --uri content://media/external/images/media --projection relative_path:_size:date_modified:is_pending" >&2
  log | grep -F "photos:" >&2; exit 1; }; }
in_photos "the camera's photos are up"
says '"Screenshots"' || { say "photos: no folder but the camera's"; dump >&2; exit 1; }
say "after: Android let Commonty see the photos, and the camera's went up"
# a folder chosen goes up too, then a new photo of the camera's
switch 'Screenshots'
in_photos "the screenshots after them"
# looked for again now, not in five minutes: a setting changed looks at once
photo_on_phone DCIM/Camera walk-three.png
$adb shell content call --uri content://media --method scan_volume --arg external_primary >&2
most=60 until_ok "the new photo in the gallery" in_gallery walk-three.png
switch 'Only while charging'
in_photos "a new photo"
log | grep -F "photos:" >&2 || true
if log | grep -qF "photos: no backup from this phone"; then exit 1; fi
$adb shell am force-stop $pkg
open_app
unlock_app "after the app was stopped"
most=60 until_ok "Photos opened again" open_photos || { dump >&2; log >&2; exit 1; }
in_library() { [ "$(dump | grep -c '"Photo, ')" -ge 4 ]; }
most=60 until_ok "four photos in the library" in_library || { dump >&2; exit 1; }
[ "$(sums | grep -v walk-three)" = "$before" ] || { say "photos: something on the phone changed"; printf '%s\n' "$before" >&2; sums >&2; exit 1; }
say "after: four photos in Photos, and the phone's own as they were"
# by the header's button, once: a second Back before Home is drawn leaves the app
button 'Photos: go home'
most=60 until_ok "Home again" at_home || { dump >&2; exit 1; }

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

# a box from here on (commonty-box-local, tests only), for the app started anew
"$boxlocal" 127.0.0.1:7481 box "http://127.0.0.1:$port" "$(printf '05%.0s' {1..32})" "$("$userslocal" admin-key)" 127.0.0.1:7481 > box.json 2> box.log &
boxpid=$!
box_serving() { [ -s box.json ]; }
most=30 until_ok "the box serving" box_serving || { cat box.log >&2; exit 1; }
$adb reverse tcp:7481 tcp:7481 >&2
sed "s|}\$|,\"testBoxes\":[$(cat box.json)]}|" test-fleet.json > with-box.json
$adb shell am force-stop $pkg
$adb shell "run-as $pkg sh -c 'cat > files/test-fleet.json'" < with-box.json
open_app
unlock_app "with a box"
# shellcheck disable=SC1090
. "$photossh"

# nothing of this left for the walk
kill "$boxpid" "$userspid"
$adb reverse --remove tcp:7481
$adb reverse --remove "tcp:$port"
$adb shell settings put global auto_time 1
$adb shell locksettings clear --old 1111 >&2
$adb shell pm clear $pkg >&2
