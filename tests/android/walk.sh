# The app on an Android emulator (headless, KVM): installed from its APK,
# started as a person starts it (the sign-in screen, from the real device),
# then walked through signing in and the phone's screens with the made-up
# account (app/tauri/src/walk.rs), every step waiting on what it should show.
#   walk.sh <apk> <sdk>   (tests/default.nix, android-vm)
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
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
