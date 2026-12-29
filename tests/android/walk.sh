# The app on an Android emulator (headless, KVM): installed from its APK,
# started as a person starts it (the sign-in screen, from the real device),
# then walked through signing in and the phone's screens with the made-up
# account (app/tauri/src/walk.rs), every step waiting on what it should show.
#   walk.sh <apk> <sdk> <distributor apk> <workers> <push.mjs> <feed-note.mjs> <signin.sh> <after.sh> <commonty-users-local> <emulator.sh> <phone.sh>
#   (tests/default.nix, android-vm)
set -euo pipefail
apk=$1
sdk=$2/libexec/android-sdk
distributor=$3 workers=$4 pushmjs=$5 notemjs=$6
mailworker=$workers/mail
# shellcheck disable=SC1090
. "${10}"
# shellcheck disable=SC1090
. "${11}" # phone.sh: the emulator started, the app installed

# Started as a person starts it: the app shows its sign-in screen, from the
# real device's status. The screen's text, through the accessibility tree
$adb shell am start -W -n $pkg/.MainActivity >&2
# with no screen lock yet, the device can make no key, and says so
most=120 until_ok "the sign-in screen" screen_says "Set a screen lock on this phone first" || {
  log >&2
  $adb exec-out uiautomator dump /dev/tty >&2 || true
  exit 1
}
say "the sign-in screen asks for a screen lock"
mem "at the sign-in screen"
# each way in, tapped in the real window against the real device (signin.sh)
# shellcheck disable=SC1090
. "$7"
# then signed up for real, and what comes after (after.sh)
userslocal=$9 # after.sh runs it
# shellcheck disable=SC2034
export userslocal
# shellcheck disable=SC1090
. "$8"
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
seen "walk: on the phone" || { say "the walk did not say that it ran on the phone"; exit 1; }

# Off the screen while unlocked (app/tauri/src/android.rs, background_test):
# the unlocked service runs and the window is kept out of recents; away from
# the screen new mail is said; the phone locking locks at once, and the idle
# lock (one minute here) locks off the screen
service_runs() { dumped UnlockedService activity services $pkg; }
service_stopped() { not_dumped UnlockedService activity services $pkg; }
app_window() { $adb shell dumpsys window windows | grep -A15 "$pkg/$pkg.MainActivity"; }
secure() { local d; d=$(app_window) && grep -q SECURE <<<"$d"; }
not_secure() { local d; d=$(app_window) && ! grep -q SECURE <<<"$d"; }
note_shows() { dumped "2 new messages" notification --noredact; }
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

# The translator's microphone service (app/translate/src/selftest.rs): the
# real service with the engine's scripted words. It runs as the microphone's
# foreground service with its notification, Stop there stops it, the phone
# locking ends it and leaves no word, and nothing heard is on disk
mic_says() { $adb shell dumpsys activity services $pkg | grep -A20 TranslateService; }
mic_service() { local d; d=$(mic_says) && grep -q "isForeground=true" <<<"$d"; }
mic_stopped() { not_dumped "ServiceRecord.*TranslateService" activity services $pkg; }
translating() { dumped "android.title=String \(Translating\)" notification --noredact; }
$adb shell am force-stop $pkg
$adb shell pm grant $pkg android.permission.RECORD_AUDIO
$adb shell run-as $pkg touch files/translate-test files/translate-run
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
most=90 until_ok "words from the microphone's sound" seen "translate test: heard" || { log >&2; exit 1; }
most=15 until_ok "the microphone service" mic_service
most=15 until_ok "the notification" translating
# off the screen the phone lets an app hear through a service of the
# microphone's type alone: the M of what its process may do, once the L, which
# only the screen gives, is gone. Android 13 says no service's type itself
hears_away() { dumped "curCapability=-.M" activity processes $pkg; }
$adb shell input keyevent KEYCODE_HOME
most=30 until_ok "off the screen" home
most=15 until_ok "the microphone off the screen" hears_away || {
  { mic_says; $adb shell dumpsys activity processes $pkg | grep -E "curCapability|curProcState"; } >&2
  exit 1
}
$adb shell am start -W -n $pkg/.MainActivity >&2
$adb shell su 0 am startservice -n $pkg/.TranslateService -a org.commonty.app.STOP_TRANSLATING >&2
most=60 until_ok "words again, started after Stop" seen "translate test: heard again" || { log >&2; mic_says >&2; exit 1; }
most=15 until_ok "the microphone service again" mic_service
$adb shell input keyevent KEYCODE_SLEEP
most=30 until_ok "the lock ending it" seen "translate test: locked, running false words false" || { log >&2; exit 1; }
most=30 until_ok "the service stopping" mic_stopped
# the scripted words' own, anywhere the app keeps things
written=$($adb shell "run-as $pkg grep -rlE 'subway station|地铁站' ." || true)
if [ -n "$written" ]; then
  say "heard words were written to the phone: $written"
  exit 1
fi
$adb shell run-as $pkg rm files/translate-test
$adb shell input keyevent KEYCODE_WAKEUP
$adb shell wm dismiss-keyguard
most=30 until_ok "the emulator awake" awake
say "translate: the microphone service ran, stopped from its notification and with the phone's lock, nothing kept"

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
pid=$($adb shell pidof $pkg | tr -d '\r')
$adb shell run-as $pkg kill "$pid"
# ended for the phone once the activity manager has taken the death in: a
# message sent before that goes to the process that is gone, and is lost
died() { local d; d=$($adb logcat -d -v raw -s ActivityManager:I); grep -qF "Process $pkg (pid $pid) has died" <<<"$d"; }
most=30 until_ok "the app stopped" died
$adb shell input keyevent KEYCODE_SLEEP
$adb shell am broadcast -n org.commonty.testdistributor/.Forward -a org.commonty.testdistributor.FORWARD \
  --es token "$token" --es body "$body" >&2
notes() { $adb shell dumpsys notification --noredact | grep -A30 "pkg=$pkg"; }
noted() { local d; d=$(notes) && grep -qF -- "$1" <<<"$d"; }
new_mail() { noted "New mail from shop@example.net"; }
most=60 until_ok "New mail from shop@example.net, with the phone locked" new_mail || { $adb logcat -d -v brief | grep -iE "notify|push|Commonty" | tail -40 >&2; exit 1; }
said=$(notes) || true
grep -qF "Your order" <<<"$said" || { say "the mail's subject was not said"; echo "$said" >&2; exit 1; }
# the body never travels
if grep -qF "It shipped" <<<"$said"; then say "the preview carried the mail's body"; exit 1; fi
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
something_new() { noted "Something new"; }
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
album_preview() { noted "Ann added 3 photos to Family"; }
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
someone() { noted "Someone added 3 photos to Family"; }
most=60 until_ok "Someone added 3 photos to Family, for a key the album does not name" someone || {
  $adb logcat -d -v brief | grep -iE "fcm|notify|Commonty" | tail -40 >&2
  exit 1
}
say "push: a note by a key the album does not name said Someone"

# The device key's store: a secret kept and read back with the keystore,
# which needs a lock screen and the person to have unlocked the phone
# lately: the emulator gets a PIN and is unlocked with it
$adb shell am force-stop $pkg
set_pin
$adb shell run-as $pkg touch files/keystore-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
most=60 until_ok "the keystore test" seen "keystore test:"
log | grep -F "keystore"
seen "keystore test: Ok(Some(true))" || { say "the keystore did not give the secret back"; exit 1; }

# The private network's service (Vpn.kt, NetworkVpn): a process of its own that
# opens the key the app sealed for it, says what else it was not given, and is
# gone by itself
$adb shell am force-stop $pkg
$adb shell run-as $pkg touch files/network-test
$adb logcat -c
$adb shell am start -W -n $pkg/.MainActivity >&2
network_says() { $adb logcat -d -v raw -s Commonty:W 2>/dev/null | grep -F "network: what the app gave"; }
network_gone() { ! $adb shell dumpsys activity services $pkg | grep -q NetworkVpn; }
most=60 until_ok "the private network's service" network_says || {
  log | grep -F "network" >&2
  $adb logcat -d -v brief | grep -E "NetworkVpn|AndroidRuntime|network-service" | tail -40 >&2
  exit 1
}
most=20 until_ok "the private network's service ended" network_gone

# Before what asks again (revoking, a new way in), the phone checks the
# person: the PIN typed into the phone's own prompt passes; backing out does not
presence() {
  $adb shell am force-stop $pkg
  $adb shell run-as $pkg touch files/presence-test
  $adb logcat -c
  $adb shell am start -W -n $pkg/.MainActivity >&2
  asking() { dumped "mCurrentFocus.*([Bb]iometric|[Cc]redential|ConfirmLock)" window; }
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
