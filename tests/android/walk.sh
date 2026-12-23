# The app on an Android emulator (headless, KVM): installed from its APK,
# started as a person starts it (the sign-in screen, from the real device),
# then walked through signing in and the phone's screens with the made-up
# account (app/tauri/src/walk.rs), every step waiting on what it should show.
#   walk.sh <apk> <sdk> <distributor apk> <workers> <push.mjs> <feed-note.mjs> [drive]
#   (tests/default.nix, android-vm; with `drive`, android-vm-drive: the
#   sign-in screen and the drive's section alone)
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
distributor=$3 workers=$4 pushmjs=$5 notemjs=$6
only=${7:-}
mailworker=$workers/mail
export HOME=$TMPDIR/home ANDROID_SDK_ROOT=$sdk ANDROID_HOME=$sdk
export ANDROID_USER_HOME=$HOME/.android ANDROID_AVD_HOME=$HOME/.android/avd ANDROID_EMULATOR_HOME=$HOME/.android
mkdir -p "$ANDROID_AVD_HOME/walk.avd"
adb=$sdk/platform-tools/adb
pkg=org.commonty.app

say() { echo "android: $*" >&2; }

# What the phone was doing when a step did not come: what answers slowly
# (ANRs and their main threads), the busiest processes, the memory left
why() {
  { $adb shell dumpsys activity processes 2>/dev/null | grep -iE "notResponding|crashing" | head -10
    $adb shell 'dumpsys activity lastanr 2>/dev/null | head -150'
    # the image is userdebug: the traces of what stopped answering
    $adb shell "su 0 sh -c 'ls -l /data/anr; for f in /data/anr/*; do head -150 \$f; done'" 2>/dev/null
    $adb shell top -b -n 1 -m 12 2>/dev/null
    $adb shell 'cat /proc/meminfo | head -5' 2>/dev/null
  } | sed 's/^/  why: /' >&2 || true
}

# The phone's memory at a point of the walk: what is left, swap in use,
# and what the app's process holds
mem() {
  local m
  m=$($adb shell cat /proc/meminfo 2>/dev/null | awk '/MemAvailable|SwapTotal|SwapFree/ { printf "%s %d MB  ", $1, $2 / 1024 }')
  say "memory $1: $m app $($adb shell dumpsys meminfo -s $pkg 2>/dev/null | awk '/TOTAL PSS/ { print int($3 / 1024) " MB" }')"
}

# Wait until `$@` succeeds, at most $most seconds; never a fixed sleep
most=60
until_ok() {
  local what=$1; shift
  local end=$(( $(date +%s) + most ))
  until "$@" > /dev/null 2>&1; do
    if [ "$(date +%s)" -ge "$end" ]; then say "$what: not within ${most}s"; why; return 1; fi
    sleep 0.5
  done
}

# An Android 13 phone (the test phone's system) at a phone's size
cat > "$ANDROID_AVD_HOME/walk.ini" <<EOF
avd.ini.encoding=UTF-8
path=$ANDROID_AVD_HOME/walk.avd
target=android-33
EOF
cat > "$ANDROID_AVD_HOME/walk.avd/config.ini" <<EOF
image.sysdir.1=system-images/android-33/google_apis/x86_64/
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=2
hw.ramSize=2048
vm.heapSize=256
disk.dataPartition.size=2G
hw.lcd.width=1080
hw.lcd.height=2340
hw.lcd.density=440
hw.keyboard=yes
hw.gpu.enabled=yes
hw.gpu.mode=swiftshader_indirect
hw.audioInput=no
hw.audioOutput=no
hw.camera.back=none
hw.camera.front=none
EOF

"$sdk/emulator/emulator" -avd walk -no-window -no-audio -no-boot-anim -no-snapshot -wipe-data \
  -gpu swiftshader_indirect -no-metrics -port 5554 -memory 2048 -accel on > emulator.log 2>&1 &
emu=$!
trap 'kill $emu 2>/dev/null || true; $adb kill-server 2>/dev/null || true' EXIT
export ANDROID_SERIAL=emulator-5554

booted() { [ "$($adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; }
most=600 until_ok "the emulator booting" booted || { tail -40 emulator.log >&2; exit 1; }
# the package manager answers once boot has really settled
most=120 until_ok "the package manager" $adb shell pm path android
say "booted"

$adb install -r "$apk" >&2
$adb shell pm path $pkg | grep -q base.apk
say "installed"

# What the app's Rust prints (stdout and stderr go to the log under this tag)
$adb logcat -c
log() { $adb logcat -d -v raw -s RustStdoutStderr:I 2>/dev/null; }
seen() { log | grep -qF -- "$1"; }

# Started as a person starts it: the app shows its sign-in screen, from the
# real device's status. The screen's text, through the accessibility tree
$adb shell am start -W -n $pkg/.MainActivity >&2
screen_says() { $adb exec-out uiautomator dump /dev/tty 2>/dev/null | grep -qF -- "$1"; }
most=120 until_ok "the sign-in screen" screen_says "Join with an invite" || {
  log >&2
  $adb exec-out uiautomator dump /dev/tty >&2 || true
  exit 1
}
say "the sign-in screen shows"
mem "at the sign-in screen"
$adb shell am force-stop $pkg

# The walk: asked for by a file only adb can put in a debuggable build's folder
$adb shell run-as $pkg mkdir -p files
if [ "$only" != drive ]; then
$adb shell run-as $pkg touch files/walk
$adb shell run-as $pkg ls files/walk
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
gone() { ! $adb shell pidof $pkg; }
ended() { seen "screens, no errors" || gone; }
most=900 until_ok "the walk" ended || true
log | grep -F "walk:" >&2 || true
if ! seen "screens, no errors"; then
  say "the walk did not pass"
  $adb logcat -d -v brief '*:W' | tail -80 >&2
  exit 1
fi
log | grep -F "screens, no errors"
seen "walk: on the phone"
fi

# The Files drive (docs/design/files-drive.md, Android): the provider over a
# drive on the real storage client with boxes in memory
# (app/tauri/src/drive/android_check.rs), walked as any app reaches it,
# through the system's ContentResolver and proxy file descriptors
# (DriveCheck.kt): the root, a listing that reads no chunk, a range read,
# rw saves on their base and a conflict, create/rename/move/delete, a
# view-only space, locked, offline, and a mass deletion held and put back
$adb shell am force-stop $pkg
$adb shell run-as $pkg touch files/drive-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
drive_done() { seen "drive test: passed" || seen "drive test: FAILED"; }
most=300 until_ok "the drive test" drive_done || true
log | grep -F "drive test:" >&2 || true
if ! seen "drive test: passed"; then
  say "the drive test did not pass"
  $adb logcat -d -v brief | grep -iE "drive|DocumentsProvider|AndroidRuntime|FATAL" | tail -60 >&2
  exit 1
fi
mem "after the drive test"
# The root in the system's Files app, listed by the system calling the provider
docsui=$($adb shell pm list packages | sed -n 's/^package:\(.*documentsui\)\r*$/\1/p' | head -1)
browse() {
  $adb shell am force-stop "$docsui"
  $adb shell am start -W -a android.intent.action.VIEW -t vnd.android.document/root \
    -d content://org.commonty.app.drive/root/root >&2
}
browse
most=60 until_ok "Commonty's Files and Photos in the Files app" screen_says "Photos" || {
  $adb exec-out uiautomator dump /dev/tty >&2 || true
  exit 1
}
screen_says "Files"
# Threat, another app calls the provider: the shell is refused by the system
# (MANAGE_DOCUMENTS), and nothing of the drive comes back
asked=$($adb shell content query --uri content://org.commonty.app.drive/root 2>&1 || true)
if printf '%s' "$asked" | grep -qF "Commonty"; then say "another app read the provider: $asked"; exit 1; fi
printf '%s' "$asked" | grep -qiE "Permission Denial|SecurityException|MANAGE_DOCUMENTS"
asked=$($adb shell content read --uri content://org.commonty.app.drive/document/f%3Adocs%2Freport.txt 2>&1 || true)
if printf '%s' "$asked" | grep -qF "the report"; then say "another app read a file: $asked"; exit 1; fi
# After the app's process ended: the system starts it for the provider
# alone, which holds nothing; the root lists nothing and asks to unlock
$adb shell am force-stop $pkg
browse
unlock_asked() { screen_says "Commonty" && ! screen_says "Photos"; }
most=60 until_ok "nothing listed after the process ended" unlock_asked || {
  $adb exec-out uiautomator dump /dev/tty >&2 || true
  exit 1
}
$adb exec-out uiautomator dump /dev/tty | grep -oE 'text="[^"]+"' | sort -u | head -20 >&2 || true
$adb shell am force-stop "$docsui"
say "the drive: provider walked, the root in the Files app, the shell refused, nothing listed after the process ended"
mem "after the drive section"
if [ "$only" = drive ]; then
  exit 0
fi

# Off the screen while unlocked (app/tauri/src/android.rs, background_test):
# the unlocked service runs and the window is kept out of recents; away from
# the screen new mail is said; the phone locking locks at once, and the idle
# lock (one minute here) locks off the screen
service_runs() { $adb shell dumpsys activity services $pkg | grep -q UnlockedService; }
service_stopped() { ! service_runs; }
secure() { $adb shell dumpsys window windows | grep -A15 "$pkg/$pkg.MainActivity" | grep -q SECURE; }
not_secure() { ! secure; }
note_shows() { $adb shell dumpsys notification --noredact | grep -qF "2 new messages"; }
awake() { $adb shell dumpsys window | grep -q "mDreamingLockscreen=false" && ! $adb shell dumpsys window | grep -q "isKeyguardShowing=true"; }
background() {
  $adb shell am force-stop $pkg
  $adb shell run-as $pkg touch files/background-test
  $adb logcat -c
  $adb shell am start -W -n $pkg/.MainActivity >&2
  most=60 until_ok "unlocked" seen "background test: unlocked"
  most=30 until_ok "the unlocked service" service_runs
  most=30 until_ok "kept out of recents" secure
  $adb shell input keyevent KEYCODE_HOME
  most=30 until_ok "new mail said" seen "background test: away, mail said"
}
$adb shell pm grant $pkg android.permission.POST_NOTIFICATIONS
background
most=30 until_ok "the new mail notification" note_shows
service_runs || { say "the app stopped running off the screen"; exit 1; }
$adb shell input keyevent KEYCODE_SLEEP
most=15 until_ok "locking with the phone" seen "background test: locked (SystemLocked)"
most=30 until_ok "the service stopping" service_stopped
$adb shell input keyevent KEYCODE_WAKEUP
$adb shell wm dismiss-keyguard
most=30 until_ok "the emulator awake" awake
background
most=150 until_ok "the idle lock" seen "background test: locked (Idle)"
most=30 until_ok "the service stopping" service_stopped
$adb shell am start -W -n $pkg/.MainActivity >&2
most=30 until_ok "back in recents once locked" not_secure
say "off the screen: unlocked and out of recents, new mail said, locked with the phone and when idle"

# The notify-only key (docs/design/feed.md, Notify-only key): the app keeps
# its store as it does unlocked, for a made-up device following one album,
# and prints the key and a preview of that album as a member's app seals it
$adb shell am force-stop $pkg
$adb shell run-as $pkg touch files/notify-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
most=60 until_ok "the notify store" seen "notify test: key " || { log | grep -F "notify" >&2; exit 1; }
most=10 until_ok "the album's preview" seen "notify test: note "
notifykey=$(log | sed -n 's/^.*notify test: key //p' | tail -1)
note=$(log | sed -n 's/^.*notify test: note //p' | tail -1)
stranger=$(log | sed -n 's/^.*notify test: stranger //p' | tail -1)
say "the notify store kept"
mem "before the mail"

# "You have mail" with the phone locked and the app not running: the app
# gets an address from the phone's push distributor (a test one, as a real
# one would), the mail Worker as it runs (push.mjs) is told it and the
# phone's notify key as signed by the device and receives a message for the
# member, and what it pushes is handed to the distributor: the phone opens
# the preview sealed to its notify key and says who wrote and the subject
$adb install -r "$distributor" >&2
# a newly installed app gets no broadcasts until something starts it (a
# person opens a real distributor once): started here with a broadcast that
# carries nothing
$adb shell am broadcast -f 32 -n org.commonty.testdistributor/.Forward -a org.commonty.testdistributor.FORWARD >&2
$adb shell am force-stop $pkg
$adb shell run-as $pkg touch files/push-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
most=60 until_ok "a push address" seen "push test: address " || {
  $adb logcat -d -v brief | grep -iE "UnifiedPush|TestDistributor|push|BroadcastQueue" | tail -60 >&2
  exit 1
}
address=$(log | sed -n 's/^.*push test: address //p' | tail -1)
endpoint=$(printf '%s' "$address" | sed -n 's/.*"endpoint":"\([^"]*\)".*/\1/p')
token=${endpoint##*/}
body=$(node "$pushmjs" "$mailworker" "$address" - "$notifykey")
[ -n "$token" ] && [ -n "$body" ]
$adb shell input keyevent KEYCODE_HOME
# the app's process ended, as the phone ends it in the background (am kill
# leaves a process the phone still counts as recent)
$adb shell run-as $pkg kill "$($adb shell pidof $pkg | tr -d '\r')"
gone_now() { ! $adb shell pidof $pkg; }
most=30 until_ok "the app stopped" gone_now
$adb shell input keyevent KEYCODE_SLEEP
$adb shell am broadcast -n org.commonty.testdistributor/.Forward -a org.commonty.testdistributor.FORWARD \
  --es token "$token" --es body "$body" >&2
notes() { $adb shell dumpsys notification --noredact | grep -A30 "pkg=$pkg"; }
new_mail() { notes | grep -qF "New mail from shop@example.net"; }
most=60 until_ok "New mail from shop@example.net, with the phone locked" new_mail || { $adb logcat -d -v brief | grep -iE "notify|push|Commonty" | tail -40 >&2; exit 1; }
notes | grep -qF "Your order"
# the body never travels
if notes | grep -qF "It shipped"; then say "the preview carried the mail's body"; exit 1; fi
$adb shell input keyevent KEYCODE_WAKEUP
$adb shell wm dismiss-keyguard
most=30 until_ok "the emulator awake" awake
say "you have mail: New mail from shop@example.net, Your order said with the phone locked and the app not running"

# The live change feed's FCM wake (docs/design/feed.md, Waking up): the
# empty ping, as Fcm.kt takes Google's, reaches a locked app, which says
# only "Something new" and nothing of what changed
$adb shell am force-stop $pkg
$adb shell run-as $pkg touch files/fcm-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
something_new() { notes | grep -qF "Something new"; }
most=60 until_ok "Something new, from an FCM wake while locked" something_new || {
  $adb logcat -d -v brief | grep -iE "fcm|Commonty" | tail -40 >&2
  exit 1
}
say "push: an FCM wake said Something new while the app was locked"

# The same wake carrying an album's preview: sealed by the member's app (the
# app's own code, printed above), sealed again to the phone's notify key by
# the storage Worker's code (feed-note.mjs); the locked app opens both layers
# with its store and says who added what to which album
n=$(node "$notemjs" "$workers" "$notifykey" "$note")
[ -n "$n" ]
$adb shell am force-stop $pkg
$adb shell "run-as $pkg sh -c 'printf %s $n > files/fcm-test'"
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
album_preview() { notes | grep -qF "Ann added 3 photos to Family"; }
most=60 until_ok "Ann added 3 photos to Family, from an FCM wake while locked" album_preview || {
  $adb logcat -d -v brief | grep -iE "fcm|notify|Commonty" | tail -40 >&2
  exit 1
}
say "push: an FCM wake said Ann added 3 photos to Family while the app was locked"

# A note signed by a key the album's record names for nobody: the phone
# names no one, whatever the writer would claim
n=$(node "$notemjs" "$workers" "$notifykey" "$stranger")
$adb shell am force-stop $pkg
$adb shell "run-as $pkg sh -c 'printf %s $n > files/fcm-test'"
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
someone() { notes | grep -qF "Someone added 3 photos to Family"; }
most=60 until_ok "Someone added 3 photos to Family, for a key the album does not name" someone || {
  $adb logcat -d -v brief | grep -iE "fcm|notify|Commonty" | tail -40 >&2
  exit 1
}
say "push: a note by a key the album does not name said Someone"

# The device key's store: a secret kept and read back with the keystore,
# which needs a lock screen and the person to have unlocked the phone
# lately: the emulator gets a PIN and is unlocked with it
$adb shell am force-stop $pkg
$adb shell locksettings set-pin 1111 >&2
$adb shell input keyevent KEYCODE_SLEEP
$adb shell input keyevent KEYCODE_WAKEUP
$adb shell input keyevent KEYCODE_MENU
$adb shell input text 1111
$adb shell input keyevent KEYCODE_ENTER
unlocked_screen() { $adb shell dumpsys window | grep -q "mDreamingLockscreen=false" && ! $adb shell dumpsys window | grep -q "isKeyguardShowing=true"; }
most=30 until_ok "the emulator unlocked" unlocked_screen
$adb shell run-as $pkg touch files/keystore-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
most=60 until_ok "the keystore test" seen "keystore test:"
log | grep -F "keystore"
seen "keystore test: Ok(Some(true))"

# Before what asks again (revoking, a new way in), the phone checks the
# person: the PIN typed into the phone's own prompt passes; backing out does not
presence() {
  $adb shell am force-stop $pkg
  $adb shell run-as $pkg touch files/presence-test
  $adb logcat -c
  $adb shell am start -W -n $pkg/.MainActivity >&2
  asking() { $adb shell dumpsys window | grep -m1 mCurrentFocus | grep -qiE "Biometric|Credential|ConfirmLock"; }
  most=60 until_ok "the phone asking" asking
}
presence
$adb shell input text 1111
$adb shell input keyevent KEYCODE_ENTER
most=60 until_ok "confirmed" seen "presence test: Ok(())"
presence
# back, until the prompt is gone (the first may only close the keyboard)
back_out() { seen "presence test: Err(" || { $adb shell input keyevent KEYCODE_BACK; false; }; }
most=60 until_ok "turned away" back_out
log | grep -F "presence test"
say "the person checked by the phone: confirmed with the PIN, refused when backed out"
