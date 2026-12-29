# shellcheck shell=bash disable=SC2154,SC2034 # adb, pkg: emulator.sh's; apk: whoever sources this has it
# A phone on the emulator with the app installed, and how a test reads and
# taps its screen. Sourced by walk.sh and lost.sh, after emulator.sh

# An Android 13 phone (the test phone's system) at a phone's size, with a
# phone's memory and cores: at 2 GB and 2 cores the Google image swapped
# from boot and its system threads starved (a 20 s ANR in System UI's start)
emulator android-33/google_apis/x86_64 1080 2340 440
# the system's own start is over once the home screen has the focus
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
# Whether a text is there or not, always of the whole of it, read first: under
# walk.sh's pipefail a `grep -q` that stops early fails the pipe that feeds it,
# and what is there reads as not there
seen() { local d; d=$(log); grep -qF -- "$1" <<<"$d"; }
# `$1`, a pattern, in what `dumpsys` says of the rest, or not in it; neither
# where nothing was said
dumped() { local what=$1 d; shift; d=$($adb shell dumpsys "$@" 2>/dev/null) && [ -n "$d" ] && grep -qE -- "$what" <<<"$d"; }
not_dumped() { local what=$1 d; shift; d=$($adb shell dumpsys "$@" 2>/dev/null) && [ -n "$d" ] && ! grep -qE -- "$what" <<<"$d"; }

# A PIN as the screen lock, and the phone unlocked with it: what the device
# key needs. Each key once the screen it is for is up: a key sent while the
# phone is still waking is lost, and the PIN then goes nowhere
awake_power() { dumped "mWakefulness=Awake" power; }
awake() { awake_power && dumped "mDreamingLockscreen=false" window && not_dumped "isKeyguardShowing=true" window; }
# The PIN pad up. MENU brings it, and is sent again while neither it nor the
# unlocked screen is there: the keyguard shows before a waking phone takes keys.
# Not sent where the screen could not be read
pin_pad() {
  local d
  d=$($adb exec-out uiautomator dump /dev/tty 2>/dev/null)
  if grep -qF "com.android.systemui:id/pinEntry" <<<"$d"; then return 0; fi
  if grep -qF "<hierarchy" <<<"$d" && ! awake; then $adb shell input keyevent KEYCODE_MENU; fi
  return 1
}
set_pin() {
  $adb shell locksettings set-pin 1111 >&2
  $adb shell input keyevent KEYCODE_SLEEP
  asleep() { not_dumped "mWakefulness=Awake" power; }
  most=30 until_ok "the emulator asleep" asleep
  $adb shell input keyevent KEYCODE_WAKEUP
  lock_screen() { awake_power && dumped "isKeyguardShowing=true" window; }
  most=30 until_ok "the lock screen" lock_screen
  most=30 until_ok "the PIN pad" pin_pad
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
