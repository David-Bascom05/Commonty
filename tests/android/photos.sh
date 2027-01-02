# shellcheck shell=bash
# Photos' backup from a phone while Commonty is locked or closed, on an
# Android 16 emulator: Android's own jobs (PhotosJob.kt) send to the two boxes
# of a made-up fleet, and a computer of the same person files the photos in.
# Each photo there is compared with the file on the phone by its hash. Run by
# a_locked_phone_backs_up (app/tauri/src/e2e_every_device_lost/backup.rs),
# which keeps the fleet and the computer and answers what `ask` asks.
#   photos.sh <apk> <sdk> <folder with test-fleet.json and recovery-key>
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
at=$3
here=$(cd "$(dirname "$0")" && pwd)
export TMPDIR=$at/phone PHONE_IMAGE=android-36/google_apis/x86_64 PHONE_DATA=6G
mkdir -p "$TMPDIR"
cd "$TMPDIR"
# shellcheck source=tests/android/emulator.sh
. "$here/emulator.sh"
# the step under way, for whoever reads why it stopped (backup.rs says it too)
step() { echo "$*" > "$at/step"; say "photos: $*"; }
failed() {
  trap - ERR
  say "photos: stopped at: $(cat "$at/step"): $*"
  echo "$(cat "$at/step"): $*" > "$at/stopped"
  focus >&2 || true
  dump >&2 || true
  $adb shell dumpsys jobscheduler $pkg 2>/dev/null | head -250 >&2 || true
  $adb logcat -d -v time -s Commonty:V RustStdoutStderr:I AndroidRuntime:E DEBUG:F 2>/dev/null | tail -150 >&2 || true
  exit 1
}
# a command that fails by itself, wherever it is
set -E
trap 'failed "line $LINENO: $BASH_COMMAND"' ERR
step "the emulator started and the app installed"
# shellcheck source=tests/android/phone.sh
. "$here/phone.sh"


ports=$(grep -o '127\.0\.0\.1:[0-9]*' "$at/test-fleet.json" | cut -d: -f2 | sort -u)
on_network() { local p; for p in $ports; do $adb reverse "tcp:$p" "tcp:$p" >&2; done; }
off_network() { $adb reverse --remove-all >&2; }

# one question to the test that runs this, each with a number of its own, and its answer
asked=0
ask() {
  asked=$(( $(cat "$at/asked" 2>/dev/null || echo 0) + 1 ))
  echo "$asked" > "$at/asked"
  printf '%s' "$1" > "$at/ask.new"
  mv "$at/ask.new" "$at/ask-$asked"
  until [ -e "$at/answer-$asked" ]; do sleep 0.2; done
  cat "$at/answer-$asked"
}
# the sealed parts of uploads that lie at the boxes
parts() { ask parts; }
# the computer files in what waits; then the hashes of all it has, sorted
library() { ask library; }

open_app() { $adb shell am start -W -n $pkg/.MainActivity >&2; }
at_home() { says '"Files"' && says '"Photos"'; }
sign_in() {
  $adb shell run-as $pkg mkdir -p files
  $adb shell run-as $pkg touch files/test-run
  $adb shell "run-as $pkg sh -c 'cat > files/test-fleet.json'" < "$at/test-fleet.json"
  $adb shell pm grant $pkg android.permission.POST_NOTIFICATIONS
  open_app
  onto '"Use your recovery key"' button 'I have a username and password'
  onto '"Recovery key"' button 'Use your recovery key'
  fill 1 ann || failed "no username typed"
  fill 2 "$(cat "$at/recovery-key")" || failed "no recovery key typed"
  button 'Continue'
  most=120 until_ok "Home, signed in" at_home || failed "not signed in"
}
permission_asked() { local f; f=$(focus); grep -qF GrantPermissions <<<"$f"; }
turn_on() {
  most=60 until_ok "Photos opened" open_photos || failed "Photos does not open"
  menu_to 'Backup and Trash'
  expect "Backup from this phone" "the backup's page" 30
  switch 'Back up new photos and videos'
  most=30 until_ok "Android asking for the photos" permission_asked || failed "Android did not ask"
  touch_at Button 'permission_allow_all_button'
}

# a photo with the place it was taken in its EXIF, each its own
with_place() {
  picture "$1" > plain.png
  node -e '
    const { readFileSync } = require("node:fs"), { crc32 } = require("node:zlib");
    const png = readFileSync("plain.png");
    // a TIFF with a GPS folder: 52 30 0 N, 13 24 0 E
    const t = Buffer.alloc(128); t.write("II*\0", 0, "latin1"); t.writeUInt32LE(8, 4);
    t.writeUInt16LE(1, 8); t.writeUInt16LE(0x8825, 10); t.writeUInt16LE(4, 12); t.writeUInt32LE(1, 14); t.writeUInt32LE(26, 18);
    t.writeUInt16LE(4, 26);
    const at = (n, tag, kind, count, v) => { const o = 28 + n * 12; t.writeUInt16LE(tag, o); t.writeUInt16LE(kind, o + 2); t.writeUInt32LE(count, o + 4); typeof v === "string" ? t.write(v, o + 8, "latin1") : t.writeUInt32LE(v, o + 8); };
    at(0, 1, 2, 2, "N\0"); at(1, 2, 5, 3, 80); at(2, 3, 2, 2, "E\0"); at(3, 4, 5, 3, 104);
    [52, 1, 30, 1, 0, 1, 13, 1, 24, 1, 0, 1].forEach((v, i) => t.writeUInt32LE(v, 80 + i * 4));
    const body = Buffer.concat([Buffer.from("eXIf"), t]), c = Buffer.alloc(body.length + 8);
    c.writeUInt32BE(t.length); body.copy(c, 4); c.writeUInt32BE(crc32(body), body.length + 4);
    process.stdout.write(Buffer.concat([png.subarray(0, 33), c, png.subarray(33)]));
  '
}
scan() { $adb shell content call --uri content://media --method scan_volume --arg external_primary >&2; }
# a file put in the camera's folder, as the camera leaves it
camera() {
  $adb shell mkdir -p /sdcard/DCIM/Camera
  $adb push "$1" "/sdcard/DCIM/Camera/$1" >&2
  scan
}
photo() { with_place "$1" > "photo-$1.png"; camera "photo-$1.png"; }
# a video of `$2` MB; its picture does not matter here
video() {
  node -e '
    const b = require("node:crypto").createHash("shake256", { outputLength: +process.argv[2] << 20 }).update(process.argv[1]).digest();
    Buffer.from("\0\0\0\x18ftypmp42\0\0\0\0mp42isom", "latin1").copy(b);
    require("node:fs").writeFileSync(process.argv[1], b);
  ' "$1" "$2"
  camera "$1"
}
phone_hashes() { $adb shell 'cd /sdcard/DCIM/Camera && sha256sum *' | awk '{ print $1 }' | tr -d '\r' | sort -u; }

# Android's jobs by number (PhotosJob.kt)
CHANGED=7301 LOOK=7302 SEND=7303 FIRST=7304
planned() { local d; d=$($adb shell dumpsys jobscheduler $pkg); grep -qE "JOB .*/$1:" <<<"$d"; }
job_said() { local d; d=$($adb logcat -d -v raw -s Commonty:I); grep -qE "photos: job $1: $2" <<<"$d"; }
plans() { most=120 until_ok "a change in the gallery plans the sending" planned $SEND || failed "$1: nothing is planned"; }
# the random while is not waited for, and a job Android would put off is run
# now; what the app itself holds to (Wi-Fi, battery saver) still counts
run_send() { $adb logcat -c; $adb shell cmd jobscheduler run -f $pkg $SEND >&2; }
# "later": a photo came after the job was planned, and goes with the next one
sends() {
  run_send
  most=${3:-120} until_ok "the job ending: $2" job_said $SEND "($2|later)" || failed "$1: the job did not end so: $2"
  ! job_said $SEND later || { plans "$1, a later photo"; run_send; most=120 until_ok "the next one ending: $2" job_said $SEND "$2" || failed "$1: the next job did not end so: $2"; }
}
# no sending is planned from before now: the gallery's last change is told of by
# then, and what it planned has run
none_planned() {
  local n
  for n in 1 2 3 4 5; do
    sleep 15
    planned $SEND || return 0
    sends "what was planned before, $n" all
  done
  failed "a sending is planned again and again"
}
# everything on the phone is in the computer's library, byte for byte, and nothing twice
all_there() {
  local want have
  want=$(phone_hashes); have=$(library)
  if [ "$want" != "$have" ]; then
    printf 'the phone:\n%s\nthe library:\n%s\n' "$want" "$have" >&2
    failed "$1: the library is not what the phone has"
  fi
  say "photos: $1: $(wc -l <<<"$have") in the library, each as it is on the phone"
}
# the same where a file was deleted on the phone since
still_there() {
  local have h
  have=$(library)
  for h in $(phone_hashes); do grep -q "$h" <<<"$have" || failed "$1: a file of the phone's is missing"; done
  [ "$(wc -l <<<"$have")" = "$(sort -u <<<"$have" | wc -l)" ] || failed "$1: a photo is there twice"
  say "photos: $1: every file of the phone's is in the library, none twice"
}
lock_phone() {
  sleep_now
  most=30 until_ok "the app locked" not_dumped UnlockedService activity services $pkg
}
app_gone() { ! $adb shell pidof $pkg; }

on_network
step "a PIN set, and the phone locked and unlocked with it"
set_pin
step "signed in, and the backup turned on"
photo 1
most=60 until_ok "the gallery listing it" in_gallery photo-1.png
sign_in
turn_on
expect "Everything is in Photos" "the first photo, by the unlocked app" 120
all_there "unlocked"
planned $CHANGED || failed "nothing watches the gallery"
planned $LOOK || failed "no look is planned"

step "locked"
# locked, with the app still there: the gallery's change alone plans it
lock_phone
photo 2
plans "locked"
sends "locked" all
all_there "locked"
most=60 until_ok "the gallery watched again" planned $CHANGED || failed "nothing watches the gallery any more"

step "closed"
# closed: no process of the app's own is there, and none is started
# The app is the front one under the lock too, and am kill leaves that one
# (and any the phone counts as recent): the home screen goes in front, and the
# process is ended as in walk.sh. Not waited for: nothing is drawn while asleep
$adb shell am start -a android.intent.action.MAIN -c android.intent.category.HOME >&2
in_back() { local d; d=$($adb shell dumpsys activity activities | grep -F 'Hist  #'); [ -n "$d" ] && ! grep -qF "$pkg/" <<<"${d%%$'\n'*}"; }
most=30 until_ok "the home screen in front" in_back || failed "the app is still the front one"
pid=$($adb shell pidof $pkg | tr -d '\r') || true
[ -z "$pid" ] || $adb shell run-as $pkg kill $pid
most=30 until_ok "the app gone" app_gone || failed "the app is still there"
photo 3
plans "closed"
sends "closed" all
all_there "closed"
app_gone || failed "the job started the app itself"

step "a large video, its network cut off"
# a large video goes on where its network was cut off: 23 parts and a header,
# at two boxes
some_sent() { [ "$(parts)" -ge $((before + 6)) ]; }
before=$(parts)
video film.mp4 90
plans "a large video"
run_send
most=120 until_ok "some of the video sent" some_sent
off_network
most=180 until_ok "the job ending without a network" job_said $SEND "(no box|stopped)" || failed "the job goes on with no network"
half=$(parts)
[ "$half" -lt $((before + 48)) ] || failed "the video was all sent before the network was cut: $half parts"
on_network
sends "cut off" all 300
[ "$(parts)" = $((before + 48)) ] || failed "cut off: $(parts) parts, not $((before + 48))"
all_there "cut off at $half parts"

step "a file deleted while it is sent"
# deleted while it is sent: it holds back no other
before=$(parts)
video gone.mp4 90
plans "a second video"
run_send
most=120 until_ok "some of the second video sent" some_sent
$adb shell rm /sdcard/DCIM/Camera/gone.mp4
photo 4
most=180 until_ok "the job ending" job_said $SEND "(all|later|no box)" || failed "a deleted file: the job does not end"
plans "after a deleted file"
sends "after a deleted file" all
still_there "deleted while it was sent"

step "battery saver"
# battery saver: nothing goes until it is off
$adb shell cmd battery unplug
$adb shell settings put global low_power 1
most=30 until_ok "battery saver" dumped "mIsPowerSaveMode=true|Battery saver is currently ON|mBatterySaverEnabled=true|isEnabled=true" power
photo 5
plans "battery saver"
sends "battery saver" waits
$adb shell settings put global low_power 0
$adb shell cmd battery reset
sends "battery saver off" all
still_there "battery saver"

step "a photo after the plan"
# a run takes none from after it was planned: that one gets a while of its own
none_planned
before=$(parts)
photo 8
plans "before a later photo"
sleep 2
photo 9
run_send
most=120 until_ok "the job leaving the later photo" job_said $SEND later || failed "the later photo was not left"
[ "$(parts)" = $((before + 4)) ] || failed "a photo after the plan: $(parts) parts, not $((before + 4))"
plans "the later photo"
sends "the later photo" all
still_there "a photo after the plan"

step "a setting being changed"
# a job that starts while a setting is written finds no choice: the jobs stay
photo 10
plans "a setting being changed"
choice=$($adb shell run-as $pkg find . -name choice -path '*photos/locked*' | tr -d '\r')
[ -n "$choice" ] || failed "the phone keeps no choice"
$adb shell run-as $pkg mv "$choice" "$choice.away"
run_send
most=120 until_ok "the job finding no choice" job_said $SEND off || failed "the job did not end so: off"
$adb shell run-as $pkg mv "$choice.away" "$choice"
planned $LOOK || failed "no look is planned after a setting was changed"
planned $CHANGED || failed "nothing watches the gallery after a setting was changed"
plans "the setting changed"
sends "the setting changed" all
still_there "a setting being changed"

step "a full phone"
# no room left on the phone: what can't be noted is not sent, and goes later
photo 6
plans "a full phone"
$adb shell "su 0 sh -c 'dd if=/dev/zero of=/data/local/tmp/full bs=1M; dd if=/dev/zero of=/data/local/tmp/full2 bs=4k'" >&2 || true
# tried for real: one that left the photo for later runs again
sends "a full phone" "(error|all)"
$adb shell su 0 rm /data/local/tmp/full /data/local/tmp/full2
$adb shell su 0 sync
plans "room again"
sends "room again" all
still_there "a full phone"

step "restarted"
# restarted, and unlocked by its PIN alone: the app is not opened
$adb reboot
most=60 until_ok "the phone going down" not_dumped "mWakefulness" power || true
$adb wait-for-device
most=300 until_ok "the phone back" booted
on_network
$adb shell input keyevent KEYCODE_WAKEUP
most=60 until_ok "the PIN pad" pin_pad
$adb shell input text 1111
$adb shell input keyevent KEYCODE_ENTER
most=60 until_ok "the phone unlocked" awake
most=180 until_ok "the gallery watched after the restart" planned $CHANGED || failed "nothing watches the gallery after a restart"
photo 7
plans "restarted"
sends "restarted" all
app_gone || failed "the app was started"
still_there "restarted, and the app not opened"

step "many at once"
# many at once: begun with the app on the screen, they go on as a transfer a
# person began, with the app locked
# (older than an hour: it leaves newer ones to the job that waits)
for n in $(seq 100 170); do picture "$n" > "many-$n.png"; done
touch -d "2 hours ago" many-*.png
$adb push many-*.png /sdcard/DCIM/Camera/ >&2
scan
most=60 until_ok "the gallery listing them" in_gallery many-170.png
$adb logcat -c
open_app
button 'Unlock'
most=60 until_ok "the transfer planned" planned $FIRST || failed "no transfer for many photos"
lock_phone
most=300 until_ok "the transfer's end" job_said $FIRST all || failed "the transfer did not end"
still_there "many at once"

step "installed again"
# installed again: what the library has gets no second entry
have=$(library)
$adb uninstall $pkg >&2
unlock_phone
install "$apk"
sign_in
turn_on
expect "Everything is in Photos" "the same phone, set up again" 300
again=$(library)
if [ "$again" != "$have" ]; then
  printf 'before:\n%s\nafter:\n%s\n' "$have" "$again" >&2
  failed "installed again: the library is another one"
fi
echo "photos: a locked, closed, restarted and reinstalled phone: each photo once, as it is on the phone"
