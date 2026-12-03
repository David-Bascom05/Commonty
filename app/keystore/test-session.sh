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
dbus-run-session --config-file="$conf" -- sh -c '
    printf test | gnome-keyring-daemon --unlock --components=secrets >/dev/null
    exec "$@"
' sh "$@"
