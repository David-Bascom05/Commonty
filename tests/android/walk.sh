# The app on an Android emulator (headless, KVM): installed from its APK,
# started as a person starts it (the sign-in screen, from the real device),
# then walked through signing in and the phone's screens with the made-up
# account (app/tauri/src/walk.rs), every step waiting on what it should show.
#   walk.sh <apk> <sdk> <distributor apk> <workers/mail> <push.mjs>
#   (tests/default.nix, android-vm)
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
distributor=$3 mailworker=$4 pushmjs=$5
export HOME=$TMPDIR/home ANDROID_SDK_ROOT=$sdk ANDROID_HOME=$sdk
export ANDROID_USER_HOME=$HOME/.android ANDROID_AVD_HOME=$HOME/.android/avd ANDROID_EMULATOR_HOME=$HOME/.android
mkdir -p "$ANDROID_AVD_HOME/walk.avd"
adb=$sdk/platform-tools/adb
pkg=org.commonty.app

say() { echo "android: $*" >&2; }

# Wait until `$@` succeeds, at most $most seconds; never a fixed sleep
most=60
until_ok() {
  local what=$1; shift
  local end=$(( $(date +%s) + most ))
  until "$@" > /dev/null 2>&1; do
    if [ "$(date +%s)" -ge "$end" ]; then say "$what: not within ${most}s"; return 1; fi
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
$adb shell am force-stop $pkg

# The walk: asked for by a file only adb can put in a debuggable build's folder
$adb shell run-as $pkg mkdir -p files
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

# "You have mail" with the phone locked and the app not running: the app
# gets an address from the phone's push distributor (a test one, as a real
# one would), the mail Worker as it runs (push.mjs) is told it as signed by
# the device and receives a message for the member, and what it pushes is
# handed to the distributor: the phone says "New mail", and nothing else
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
body=$(node "$pushmjs" "$mailworker" "$address")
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
new_mail() { $adb shell dumpsys notification --noredact | grep -A30 "pkg=$pkg" | grep -qF "New mail"; }
most=60 until_ok "New mail, with the phone locked" new_mail
# the words are all it says
if $adb shell dumpsys notification --noredact | grep -A30 "pkg=$pkg" | grep -qF "Your order"; then say "the notice said what the mail was"; exit 1; fi
$adb shell input keyevent KEYCODE_WAKEUP
$adb shell wm dismiss-keyguard
most=30 until_ok "the emulator awake" awake
say "you have mail: New mail said with the phone locked and the app not running"

# The live change feed's FCM wake (docs/design/feed.md, Waking up): the
# empty ping, as Fcm.kt takes Google's, reaches a locked app, which says
# only "Something new" and nothing of what changed
$adb shell am force-stop $pkg
$adb shell run-as $pkg touch files/fcm-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
something_new() { $adb shell dumpsys notification --noredact | grep -A30 "pkg=$pkg" | grep -qF "Something new"; }
most=60 until_ok "Something new, from an FCM wake while locked" something_new || {
  $adb logcat -d -v brief | grep -iE "fcm|Commonty" | tail -40 >&2
  exit 1
}
say "push: an FCM wake said Something new while the app was locked"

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
