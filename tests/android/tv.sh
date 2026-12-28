# The app on an Android TV emulator (headless, KVM): installed from its APK and
# started, up to its first screen on a TV's screen and system.
#   tv.sh <apk> <sdk> <emulator.sh>   (tests/default.nix, android-tv-vm)
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
# shellcheck disable=SC1090
. "$3"

emulator android-36/android-tv/x86_64 1920 1080 320
say "booted on $(nproc) host cores"
features=$($adb shell pm list features)
grep -qF android.software.leanback <<<"$features" || { say "this system is no TV's"; exit 1; }
$adb install -r "$apk" >&2
# shellcheck disable=SC2154 # pkg: emulator.sh's
$adb shell run-as "$pkg" mkdir -p files
$adb shell run-as "$pkg" touch files/test-run
$adb shell am start -W -n "$pkg/.MainActivity" >&2
# read whole first: under pipefail a `grep -q` that stops early fails the pipe
screen_says() { local d; d=$($adb exec-out uiautomator dump /dev/tty 2>/dev/null); grep -qF -- "$1" <<<"$d"; }
# a TV's own page, not the phone's sign-in: a test run knows no service, so
# no code comes, and it says what it waits for
most=120 until_ok "the first screen" screen_says "Waiting for a connection" || {
  $adb logcat -d -v brief '*:W' | tail -80 >&2
  $adb exec-out uiautomator dump /dev/tty >&2 || true
  exit 1
}
mem "at the first screen"
say "the app's first screen, on a TV"
