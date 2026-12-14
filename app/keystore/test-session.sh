#!/bin/sh
# Run the key store's tests against a software TPM and a private keyring,
# never the machine's own: wrong PINs would count against the real TPM's
# lockout, and test items would land in the person's keyring.
# Needs swtpm, dbus-run-session and gnome-keyring-daemon on PATH.
# Usage: test-session.sh <test command...>
set -eu
work=$(mktemp -d)
swtpm socket --tpm2 --tpmstate dir="$work" --flags not-need-init,startup-clear \
    --server type=tcp,port=2321 --ctrl type=tcp,port=2322 &
tpm=$!
trap 'kill $tpm 2>/dev/null || true' EXIT
export COMMONTY_TEST_TCTI=swtpm:host=127.0.0.1,port=2321
export COMMONTY_TEST_SECRET_SERVICE=1
export XDG_DATA_HOME="$work/data" XDG_RUNTIME_DIR="$work"
conf="$(dirname "$(dirname "$(command -v dbus-daemon)")")/share/dbus-1/session.conf"
# `gnome-keyring-daemon --unlock` returns before its child owns
# org.freedesktop.secrets on the bus. A test that calls in that window makes
# D-Bus start a second daemon (the system's service file), and the two race for
# the name: one exits and takes the calls in flight with it ("Message recipient
# disconnected"). So the tests start only once the name is owned.
dbus-run-session --config-file="$conf" -- sh -c '
    printf test | gnome-keyring-daemon --unlock --components=secrets >/dev/null
    i=0
    until dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
        org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets | grep -q "boolean true"; do
        i=$((i + 1))
        if [ "$i" -ge 200 ]; then echo "the keyring never took its bus name" >&2; exit 1; fi
        sleep 0.05
    done
    exec "$@"
' sh "$@"
