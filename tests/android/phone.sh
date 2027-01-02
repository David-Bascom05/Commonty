# shellcheck shell=bash disable=SC2154,SC2034 # adb, pkg: emulator.sh's; apk: whoever sources this has it
# A phone on the emulator with the app installed, and how a test reads and
# taps its screen. Sourced by walk.sh and lost.sh, after emulator.sh

# An Android 13 phone (the test phone's system) at a phone's size, with a
# phone's memory and cores: at 2 GB and 2 cores the Google image swapped
# from boot and its system threads starved (a 20 s ANR in System UI's start)
emulator "${PHONE_IMAGE:-android-33/google_apis/x86_64}" 1080 2340 440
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
# The phone put to sleep by its key, which locks it at once. Awake first: one
# whose screen went off by itself takes no such key, and locks 5 s later only
sleep_now() {
  $adb shell input keyevent KEYCODE_WAKEUP
  most=30 until_ok "the emulator awake" awake_power
  $adb shell input keyevent KEYCODE_SLEEP
  asleep() { not_dumped "mWakefulness=Awake" power; }
  most=30 until_ok "the emulator asleep" asleep
}
set_pin() {
  $adb shell locksettings set-pin 1111 >&2
  sleep_now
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
# `$2` typed into the nth field, until the field holds just that: what is typed
# while the page or the keyboard still comes up is lost, all of it or a part
fill() {
  local end
  end=$(( $(date +%s) + 60 * ${SLOW:-1} ))
  field "$1" || return 1
  $adb shell input text "$2"
  # shellcheck disable=SC2310 # asked until it does
  until holds "$1" "$2"; do
    if [ "$(date +%s)" -ge "$end" ]; then say "sign-in: field $1 never held it: ${#held} of ${#2} characters"; dump >&2; return 1; fi
    field "$1" || return 1
    # said each time: a page that loses what a person types shows here
    say "sign-in: typed again: field $1 held ${#held} of ${#2} characters"
    # all of it, as Ctrl and A select it
    $adb shell input keycombination 113 29
    $adb shell input keyevent KEYCODE_DEL
    $adb shell input text "$2"
  done
}
# within some five seconds; `held`: what it has
holds() {
  for _ in 1 2 3 4 5; do
    held=$(dump | grep -F 'class="android.widget.EditText"' | sed -n "$1p" | sed -n 's/.* text="\([^"]*\)".*/\1/p') || held=
    if [ "$held" = "$2" ]; then return 0; fi
    sleep 1
  done
  return 1
}
# what is on screen under exactly these words, whatever it is
place_of() {
  dump | grep -F -e "text=\"$1" -e "content-desc=\"$1" | head -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p' |
    awk '$3 > $1 && $4 > $2 { print int(($1 + $3) / 2), int(($2 + $4) / 2) }'
}
on_screen() { spot=$(place_of "$1") && [ -n "$spot" ]; }
# taps `${@:2}` until the screen it leads to says `$1`: a tap on a page that
# is still coming up is lost. Whoever uses it has `failed`, to stop with
onto() {
  local next=$1 end; shift
  end=$(( $(date +%s) + 120 * ${SLOW:-1} ))
  "$@" || failed
  # shellcheck disable=SC2310 # asked until it is there
  until came "$next"; do
    if [ "$(date +%s)" -ge "$end" ]; then say "sign-in: not on screen after $*: $next"; why; failed; fi
    # gone from the screen: it did lead on, and what comes is on its way
    # shellcheck disable=SC2310
    if on_screen "${@: -1}"; then say "sign-in: tapped again: $*"; "$@" || failed; fi
  done
}
# within some ten seconds
came() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if says "$1"; then return 0; fi
    sleep 1
  done
  return 1
}

# the app's window and whatever is in front of it
focus() { local d; d=$($adb shell dumpsys window); grep -m1 mCurrentFocus <<<"$d" | tr -d '\r'; }
# the phone locked and unlocked with its PIN: the app locks with it
unlock_phone() {
  sleep_now
  $adb shell input keyevent KEYCODE_WAKEUP
  lock_screen() { awake_power && dumped "isKeyguardShowing=true" window; }
  most=30 until_ok "the lock screen" lock_screen
  most=30 until_ok "the PIN pad" pin_pad
  $adb shell input text 1111
  $adb shell input keyevent KEYCODE_ENTER
  most=30 until_ok "the emulator unlocked" awake
}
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
in_gallery() { local g; g=$($adb shell content query --uri content://media/external/images/media --projection relative_path:_display_name | tr -d '\r'); [ "$(grep -c "_display_name=$1" <<<"$g")" -ge 1 ]; }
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
# a WebView of before 2024 calls a switch a toggle button
switch() { local kind=Switch; [ -z "$(middle ToggleButton "\"$1\"")" ] || kind=ToggleButton; touch_at $kind "\"$1\""; }
