# shellcheck shell=bash
# An Android emulator without a window, and what the tests on one share.
# Sourced by walk.sh and lost.sh (a phone) and tv.sh (a TV), with `sdk` set
export HOME=$TMPDIR/home ANDROID_SDK_ROOT=$sdk ANDROID_HOME=$sdk
export ANDROID_USER_HOME=$HOME/.android ANDROID_AVD_HOME=$HOME/.android/avd ANDROID_EMULATOR_HOME=$HOME/.android
adb=$sdk/platform-tools/adb
pkg=org.commonty.app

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
    # the screens started and closed lately, by whom, and what the app's page said
    $adb logcat -d -v time -s ActivityTaskManager:I ActivityManager:W chromium:I Tauri/Console:E Console:I 2>/dev/null | tail -40
    $adb shell dumpsys activity activities 2>/dev/null | grep -E "topResumedActivity|Hist  #" | head -8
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

# The machine `$1` (android-<number>/<kind>/<processor>) at `$2` x `$3`, density
# `$4`: started, and its package manager answering
emulator() {
  local image=$1 width=$2 height=$3 density=$4
  mkdir -p "$ANDROID_AVD_HOME/walk.avd"
  cat > "$ANDROID_AVD_HOME/walk.ini" <<EOF
avd.ini.encoding=UTF-8
path=$ANDROID_AVD_HOME/walk.avd
target=${image%%/*}
EOF
  cat > "$ANDROID_AVD_HOME/walk.avd/config.ini" <<EOF
image.sysdir.1=system-images/$image/
abi.type=${image##*/}
hw.cpu.arch=${image##*/}
hw.cpu.ncore=4
hw.ramSize=4096
vm.heapSize=256
disk.dataPartition.size=2G
hw.lcd.width=$width
hw.lcd.height=$height
hw.lcd.density=$density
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
  most=600 until_ok "the emulator booting" booted || { tail -40 emulator.log >&2; exit 1; }
  # the package manager answers once boot has really settled
  most=120 until_ok "the package manager" $adb shell pm path android
}

# The package `$1` installed. Copied there first, then installed by the
# system's own command: adb's streamed install prints an empty reason when the
# system closes the connection before adb has sent it all
install() {
  if $adb push "$1" /data/local/tmp/install.apk >&2 && $adb shell pm install -r /data/local/tmp/install.apk >&2; then
    $adb shell rm /data/local/tmp/install.apk
    return
  fi
  say "not installed: $(basename "$1"), $(stat -c %s "$1") bytes; system_server $($adb shell pidof system_server), started $($adb shell getprop sys.system_server.start_count) times"
  $adb shell df -h /data >&2 || true
  $adb logcat -d -v time -b main,system,crash | grep -E "PackageManager|PackageInstaller|AndroidRuntime|DEBUG|lowmemorykiller|Watchdog|FATAL" | tail -80 >&2 || true
  return 1
}
booted() { [ "$($adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; }
