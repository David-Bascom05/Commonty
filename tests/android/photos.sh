# shellcheck shell=bash disable=SC2154 # adb, pkg: walk.sh's; button, says, open_photos and the rest: signin.sh's and after.sh's
# New photos sent while Commonty is locked (docs/design/add-key.md): a real
# phone, signed up for real, with its backup on (after.sh), and a real box on
# this machine. The app locks with the phone and its process ends, a photo is
# taken, and Android's job sends it: it lies at the box, sealed, before the
# app is opened again. The next unlock files it into the library, and it is
# cleared from the box after that. Sourced by after.sh, with the app unlocked on Home

at_box() { find box -type f -path "*$1*"; }
granted() { [ -n "$(at_box /adders/)" ]; }
dropped() { local d; d=$(at_box /drops/); grep -q '/header$' <<<"$d"; }
none_dropped() { [ -z "$(at_box /drops/)" ]; }
jobs_of() { $adb shell dumpsys jobscheduler | grep "JOB #.*PhotosJob"; }
armed() { local d; d=$(jobs_of) || true; grep -q "/42: " <<<"$d"; }
away() { ! $adb shell pidof $pkg; }
stuck() {
  say "photos: $1"; dump >&2; find box -type f >&2; cat box.log >&2; jobs_of >&2 || true
  $adb logcat -d -v time -s RustStdoutStderr:I Commonty:I JobScheduler:W | tail -150 >&2
  # what each thread of the app waits for, and what it keeps on the phone
  local p; for p in $($adb shell pidof $pkg | tr -d '\r'); do $adb shell su 0 debuggerd -b "$p" | grep -vE "^ *$|BuildId: [0-9a-f]+\)$.*(libart|libhwui)" | head -900 >&2 || true; done
  $adb shell "run-as $pkg find photos files/photos -type f" >&2 || true
  exit 1
}

most=120 until_ok "the box holding the phone's add key" granted || stuck "no add key at the box"
none_dropped || stuck "the unlocked app sent as a locked one does"

$adb shell input keyevent KEYCODE_SLEEP
most=60 until_ok "locked with the phone" no_service || stuck "not locked"
most=30 until_ok "Android's job waiting" armed || stuck "no job"
# as Android ends one it wants the memory of; run-as may not send this signal
$adb shell su 0 kill -9 "$($adb shell pidof $pkg | tr -d '\r')" >&2
most=30 until_ok "the app's process gone" away || stuck "the app still runs"

photo_on_phone DCIM/Camera walk-locked.png
$adb shell content call --uri content://media --method scan_volume --arg external_primary >&2
most=60 until_ok "the photo in the gallery" in_gallery walk-locked.png
# now, not within the hour
$adb shell cmd jobscheduler run -f $pkg 42 >&2 || true
most=120 until_ok "a photo at the box while locked" dropped || stuck "nothing sent"
away || stuck "the app itself ran"
if grep -rqF "walk-locked" box; then stuck "its name can be read at the box"; fi
say "photos: a photo sent while locked, the app not running"

unlock_phone
open_app
unlock_app "after a photo was sent while locked"
most=60 until_ok "Photos opened" open_photos || stuck "Photos did not open"
five() { says '"5 photos"'; }
most=240 until_ok "five photos in the library" five || stuck "not in the library"
say "photos: filed into the library at the unlock"
# each look takes it one step on (photos_filing.rs): on the account's list
# once it reads back from the box, then its parts go. A look is at an unlock,
# or minutes later
for n in 1 2 3 4 5; do
  none_dropped && break
  unlock_phone
  open_app
  unlock_app "look $n at what was filed in"
  for _ in $(seq 40); do if none_dropped; then break; fi; sleep 1; done
done
none_dropped || stuck "not cleared from the box"
most=60 until_ok "Photos opened again" open_photos || stuck "Photos did not open"
most=60 until_ok "still five photos" five || stuck "not five photos once cleared"
say "photos: cleared from the box, and one photo in the library"
