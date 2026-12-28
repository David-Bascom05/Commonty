# The app on an Android TV emulator (headless, KVM): installed from its APK and
# started, up to its first screen on a TV's screen and system.
#   tv.sh <apk> <sdk> <emulator.sh>   (tests/default.nix, android-tv-vm)
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
# shellcheck disable=SC1090
. "$3"

emulator android-36/android-tv/x86_64 1920 1080 320
# This system turns adb's setting on only once it has booted, and restarts
# adbd for it: whatever adb carries then is cut off. So: its own home screen
# in front, the setting on, and since then the same adbd for `quiet` seconds
quiet=10 same=0 daemon=
settled() {
  local now
  now=$($adb shell 'dumpsys window | grep "mFocusedApp=.*tvlauncher" >/dev/null && [ "$(settings get global adb_enabled)" = 1 ] && pidof adbd') || now=
  if [ -z "$now" ] || [ "$now" != "$daemon" ]; then daemon=$now same=$(date +%s); fi
  [ -n "$now" ] && [ $(( $(date +%s) - same )) -ge "$quiet" ]
}
most=${settle:-180} until_ok "the system settling" settled || { $adb logcat -d -v time -s AdbService adbd >&2; exit 1; }
say "booted on $(nproc) host cores"
features=$($adb shell pm list features)
grep -qF android.software.leanback <<<"$features" || { say "this system is no TV's"; exit 1; }
# Google Play is on this system, and would ask its servers about the package
$adb shell settings put global verifier_verify_adb_installs 0
install "$apk"
# shellcheck disable=SC2154 # pkg: emulator.sh's
$adb shell run-as "$pkg" mkdir -p files
$adb shell run-as "$pkg" touch files/test-run
$adb shell am start -W -n "$pkg/.MainActivity" >&2
# read whole first: under pipefail a `grep -q` that stops early fails the pipe
screen_says() { local d; d=$($adb exec-out uiautomator dump /dev/tty 2>/dev/null); grep -qF -- "$1" <<<"$d"; }
# a TV's own page, not the phone's sign-in: a test run knows no service, so
# no code comes, and it says what it waits for
most=120 until_ok "the first screen" screen_says "Waiting for a connection" || {
  # what the app itself said and how it ended, then the system around it
  say "the app now: $($adb shell pidof "$pkg" || echo not running)"
  $adb logcat -d -v time -b main,system,crash | grep -E "RustStdoutStderr|AndroidRuntime|DEBUG|libc +:|$pkg|chromium" | tail -120 | cut -c1-400 >&2 || true
  $adb logcat -d -v brief '*:W' | grep -v IPCThreadState | tail -60 >&2
  $adb exec-out uiautomator dump /dev/tty >&2 || true
  exit 1
}
mem "at the first screen"
say "the app's first screen, on a TV"
