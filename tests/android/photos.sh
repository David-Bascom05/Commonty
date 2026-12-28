# shellcheck shell=bash disable=SC2154 # adb, pkg: walk.sh's; button, says, expect and the rest: signin.sh's and after.sh's
# New photos sent while Commonty is locked (docs/design/add-key.md): a real
# phone, signed up for real, and a real box on this machine. The backup is
# turned on as a person does it, the app locks with the phone and its process
# ends, a photo is taken, and Android's job sends it: it lies at the box,
# sealed, before the app is opened again. The next unlock files it into the
# library. Sourced by after.sh, with the app unlocked on Home

shot() { # a photo into the camera's folder, as the camera puts one there
  $adb push "$1" "/sdcard/DCIM/Camera/$2" >&2
  $adb shell content call --uri content://media --method scan_volume --arg external_primary >&2
}
# what lies in the box's folder under the account's drops
drops() { find box -type f -path '*drops*' | grep -c 'header' || true; }
dropped() { [ "$(drops)" -ge 1 ]; }
none_dropped() { [ "$(find box -type f -path '*drops*' | wc -l)" = 0 ]; }
job() { $adb shell cmd jobscheduler run -f $pkg 42; }
armed() { local d; d=$($adb shell dumpsys jobscheduler "$pkg"); grep -q "PhotosJob" <<<"$d"; }
stuck() { dump >&2; log | tail -60 >&2; $adb logcat -d -v brief | grep -iE "photos|jni|Commonty" | tail -40 >&2; find box -path '*drops*' >&2; $adb shell dumpsys jobscheduler $pkg | head -80 >&2; exit 1; }

$adb shell mkdir -p /sdcard/DCIM/Camera
$adb exec-out screencap -p > first.png
shot first.png first.png
for p in READ_MEDIA_IMAGES READ_MEDIA_VIDEO ACCESS_MEDIA_LOCATION; do $adb shell pm grant $pkg android.permission.$p; done
button 'Photos'
expect "Backup and Trash" "Photos open" 60 || stuck
button 'Backup and Trash'
expect "Back up new photos and videos" "the backup's page" 30 || stuck
touch_at ToggleButton "Back up new photos and videos" || touch_at Switch "Back up new photos and videos" || stuck
expect "in Photos" "the backup turned on" 60 || stuck
# the emulator's network may count as a metered one
if says "go up on Wi-Fi"; then touch_at ToggleButton "Only on Wi-Fi"; fi
expect "All 1 are in Photos" "the unlocked phone sent the first" 120 || stuck
most=60 until_ok "the jobs armed" armed || stuck
none_dropped || { say "photos: the unlocked app sent as a locked one"; stuck; }

# locked with the phone, and its process gone
$adb shell input keyevent KEYCODE_SLEEP
most=60 until_ok "locked with the phone" no_service || stuck
$adb shell run-as $pkg kill "$($adb shell pidof $pkg | tr -d '\r')"
away() { ! $adb shell pidof $pkg; }
most=30 until_ok "the app's process gone" away || stuck
dd if=/dev/zero bs=1 count=1 2>/dev/null | cat first.png - > second.png
shot second.png second.png
$adb logcat -c
job >&2
most=120 until_ok "a photo at the box while locked" dropped || stuck
away || { say "photos: the app itself ran"; stuck; }
say "photos: one photo sent while locked, the app not running"
if grep -rqF "second.png" box; then say "photos: its name lies open at the box"; exit 1; fi

# the next unlock files it in and clears it from the box
unlock_phone
open_app
unlock_app "after a photo was sent while locked"
most=240 until_ok "filed in and cleared from the box" none_dropped || stuck
button 'Photos'
expect "Backup and Trash" "Photos open" 60 || stuck
button 'Backup and Trash'
expect "All 2 are in Photos" "both in the library" 120 || stuck
say "photos: filed into the library at the unlock"
