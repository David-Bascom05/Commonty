# shellcheck shell=bash disable=SC2154,SC2034 # adb, pkg, sdk, apk: whoever sources this has them
# The Android emulator (headless, KVM) with the app installed, and how a test
# reads and taps its screen. Sourced by walk.sh and lost.sh

say() { echo "android: $*" >&2; }

# What the phone was doing when a step did not come: what answers slowly
# (ANRs and their main threads), the busiest processes, the memory left
why() {
  { $adb shell dumpsys window | grep -E "mCurrentFocus|isKeyguardShowing" | head -2
    $adb shell dumpsys power | grep "mWakefulness="
    $adb shell dumpsys activity processes 2>/dev/null | grep -iE "notResponding|crashing" | head -10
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

# Wait until `$@` succeeds, at most $most seconds; never a fixed sleep. Without
# KVM (ACCEL=off) an emulator is some ten times slower: SLOW=10
most=60
until_ok() {
  local what=$1; shift
  local end=$(( $(date +%s) + most * ${SLOW:-1} ))
  until "$@" > /dev/null 2>&1; do
    if [ "$(date +%s)" -ge "$end" ]; then say "$what: not within ${most}s"; why; return 1; fi
    sleep 0.5
  done
}

# An Android 13 phone (the test phone's system) at a phone's size, with a
# phone's memory and cores: at 2 GB and 2 cores the Google image swapped
# from boot and its system threads starved (a 20 s ANR in System UI's start)
cat > "$ANDROID_AVD_HOME/walk.ini" <<EOF
avd.ini.encoding=UTF-8
path=$ANDROID_AVD_HOME/walk.avd
target=android-33
EOF
cat > "$ANDROID_AVD_HOME/walk.avd/config.ini" <<EOF
image.sysdir.1=system-images/android-33/google_apis/x86_64/
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=4
hw.ramSize=4096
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
  -gpu swiftshader_indirect -no-metrics -port 5554 -memory 4096 -accel "${ACCEL:-on}" > emulator.log 2>&1 &
emu=$!
trap 'kill $emu 2>/dev/null || true; $adb kill-server 2>/dev/null || true' EXIT
export ANDROID_SERIAL=emulator-5554

booted() { [ "$($adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; }
most=600 until_ok "the emulator booting" booted || { tail -40 emulator.log >&2; exit 1; }
# the package manager answers once boot has really settled
most=120 until_ok "the package manager" $adb shell pm path android
# and the system's own start is over once the home screen has the focus
home() { $adb shell dumpsys window | grep mCurrentFocus | grep -q Launcher; }
most=120 until_ok "the home screen" home
say "booted on $(nproc) host cores, $(sed -n 's/^model name\s*: //p' /proc/cpuinfo | head -1)"

$adb install -r "$apk" >&2
$adb shell pm path $pkg | grep -q base.apk
say "installed"
# a test run, for every start below: the app is given no pinned address
$adb shell run-as $pkg mkdir -p files
$adb shell run-as $pkg touch files/test-run

# What the app's Rust prints (stdout and stderr go to the log under this tag)
$adb logcat -c
log() { $adb logcat -d -v raw -s RustStdoutStderr:I 2>/dev/null; }
seen() { log | grep -qF -- "$1"; }

# A PIN as the screen lock, and the phone unlocked with it: what the device
# key needs. Each key once the screen it is for is up: a key sent while the
# phone is still waking is lost, and the PIN then goes nowhere
awake_power() { $adb shell dumpsys power | grep -q "mWakefulness=Awake"; }
awake() { awake_power && $adb shell dumpsys window | grep -q "mDreamingLockscreen=false" && ! $adb shell dumpsys window | grep -q "isKeyguardShowing=true"; }
set_pin() {
  $adb shell locksettings set-pin 1111 >&2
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

# read whole first: under pipefail a `grep -q` that stops early fails the pipe
screen_says() { local d; d=$($adb exec-out uiautomator dump /dev/tty 2>/dev/null); grep -qF -- "$1" <<<"$d"; }

dump() { $adb exec-out uiautomator dump /dev/tty 2>/dev/null | tr '>' '\n'; }
# the middle of the nth (`$3`) thing on screen of the kind `$1` whose line holds `$2`
middle() {
  dump | grep -F -- "class=\"android.widget.$1\"" | grep -F -- "$2" | sed -n "${3:-1}p" |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' |
    awk '$3 > $1 && $4 > $2 { print int(($1 + $3) / 2), int(($2 + $4) / 2) }'
}
# one slide up within the app's page as it stands now: an open keyboard makes
# it shorter, and a slide over the keyboard types a word and scrolls nothing
scroll_down() {
  local box
  box=$(dump | grep -F 'class="android.webkit.WebView"' | tail -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' |
    awk '$3 > $1 && $4 > $2 { x = int(($1 + $3) / 2); h = $4 - $2; print x, int($2 + h * 0.8), x, int($2 + h * 0.3) }') || true
  # slowly, so that it does not run on past what is looked for
  # shellcheck disable=SC2086
  if [ -n "$box" ]; then $adb shell input swipe $box 600; fi
}
# tapped once it is on screen, scrolled to if it is further down; not
# scrolled before the page is there, where a swipe can land as a tap
touch_at() {
  local end at
  end=$(( $(date +%s) + 60 * ${SLOW:-1} ))
  until at=$(middle "$1" "$2" "${3:-1}") && [ -n "$at" ]; do
    if [ "$(date +%s)" -ge "$end" ]; then say "sign-in: nothing to tap: $1 $2"; dump >&2; return 1; fi
    if [ -n "$(middle Button '')" ]; then scroll_down; fi
    sleep 0.5
  done
  # shellcheck disable=SC2086
  $adb shell input tap $at
}
# read whole first: under walk.sh's pipefail a `grep -q` that stops early
# fails the pipe that feeds it, and a screen that says it reads as not
says() { local d; d=$(dump); grep -qF -- "$1" <<<"$d"; }
# within `$3` seconds (90): an app answering by itself takes one, a way to a
# service that never answers 15 (accounts.md, No answer) and the screen's read
expect() {
  most=${3:-90} until_ok "the sign-in saying: $1" says "$1" || { dump >&2; log >&2; return 1; }
  say "sign-in: $2: $1"
}
# a button or a link by its words; the nth field
button() { touch_at Button "\"$1\""; }
field() { touch_at EditText '' "$1"; }
