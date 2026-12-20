#!/bin/sh
# Run the key store's tests against a software TPM and a private keyring,
# never the machine's own: wrong PINs would count against the real TPM's
# lockout, and test items would land in the person's keyring.
# Needs swtpm, dbus-daemon, dbus-send and gnome-keyring-daemon on PATH.
# Usage: test-session.sh <test command...>
#
# Exactly one keyring daemon answers, the one started here, from the first
# call to the last:
# - the private bus can never start another: it reads the system's service
#   files but every one that starts gnome-keyring-daemon (secrets,
#   org.gnome.keyring, the Secret portal), so a call that finds the name
#   unowned fails instead of racing a second daemon for it
# - the daemon runs in the foreground, so its PID is the one that must own
#   the name; the tests start once it owns it and answers a call
# - if it leaves during the tests the session fails and says how it left,
#   what it printed and what the bus saw. That is how the CI disconnects of
#   2026-12-14 to 20 were found to be the daemon aborting on a call that
#   came before its caller's record (fixed in src/secret.rs, connect)
set -eu
work=$(mktemp -d)
swtpm socket --tpm2 --tpmstate dir="$work" --flags not-need-init,startup-clear \
    --server type=tcp,port=2321 --ctrl type=tcp,port=2322 &
tpm=$!
bus=
keyring=
watch=
cleanup() {
    kill $watch $keyring $bus $tpm 2>/dev/null || true
}
trap cleanup EXIT
# a signal ends the session through its EXIT trap too: a swtpm left behind
# holds the port, and the next session's tests talk to it
trap 'exit 1' HUP INT TERM PIPE
export COMMONTY_TEST_TCTI=swtpm:host=127.0.0.1,port=2321
export COMMONTY_TEST_SECRET_SERVICE=1
export XDG_DATA_HOME="$work/data" XDG_RUNTIME_DIR="$work"

# every session service the system has, but the keyring's
mkdir -p "$work/services" "$work/data"
share="$(dirname "$(dirname "$(command -v dbus-daemon)")")/share"
for dir in "$share/dbus-1/services" $(echo "${XDG_DATA_DIRS:-/usr/local/share:/usr/share}" | tr : '\n' | sed 's|$|/dbus-1/services|'); do
    [ -d "$dir" ] || continue
    for f in "$dir"/*.service; do
        [ -e "$f" ] || continue
        if grep -Eq '^Exec=.*gnome-keyring-daemon|^Name=(org\.freedesktop\.secrets|org\.gnome\.keyring)$' "$f"; then continue; fi
        [ -e "$work/services/$(basename "$f")" ] || ln -s "$f" "$work/services/"
    done
done
cat > "$work/bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <keep_umask/>
  <listen>unix:path=$work/bus</listen>
  <auth>EXTERNAL</auth>
  <servicedir>$work/services</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
dbus-daemon --config-file="$work/bus.conf" --nofork --nopidfile 2> "$work/bus.log" &
bus=$!
export DBUS_SESSION_BUS_ADDRESS="unix:path=$work/bus"
i=0
until [ -S "$work/bus" ]; do
    i=$((i + 1))
    if [ "$i" -ge 200 ]; then echo "the private bus never started" >&2; cat "$work/bus.log" >&2; exit 1; fi
    sleep 0.05
done

# what the bus sees, for a failure to say: every name's owner coming and
# going, and every error a call got
dbus-monitor --session "type=signal,member=NameOwnerChanged" "type=error" > "$work/bus-watch.log" 2>&1 &
watch=$!
printf test | gnome-keyring-daemon --foreground --unlock --components=secrets > "$work/keyring.log" 2>&1 &
keyring=$!
call() {
    dbus-send --session --print-reply --dest="$1" "$2" "$3" "$4" 2>/dev/null
}
owner_pid() {
    owner=$(call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetNameOwner \
        string:org.freedesktop.secrets | sed -n 's/^ *string "\(.*\)"$/\1/p')
    [ -n "$owner" ] || return 1
    call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetConnectionUnixProcessID \
        "string:$owner" | sed -n 's/^ *uint32 //p'
}
i=0
until [ "$(owner_pid || true)" = "$keyring" ] &&
    call org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service.ReadAlias \
        string:default | grep -q 'object path "/org/freedesktop/secrets/collection/'; do
    i=$((i + 1))
    if [ "$i" -ge 400 ] || ! kill -0 "$keyring" 2>/dev/null; then
        echo "the keyring never answered on its bus name" >&2
        cat "$work/keyring.log" >&2
        exit 1
    fi
    sleep 0.05
done

status=0
"$@" || status=$?
left=
if ! kill -0 "$keyring" 2>/dev/null; then
    gone=0
    wait "$keyring" || gone=$?
    left="exited with status $gone"
    keyring=
elif [ "$(owner_pid || true)" != "$keyring" ]; then
    left="running, but no longer the name's owner"
fi
if [ -n "$left" ]; then
    echo "the keyring daemon left the bus during the tests: $left" >&2
    [ "$status" != 0 ] || status=1
fi
if [ "$status" != 0 ]; then
    echo "the keyring daemon said:" >&2
    tail -n 100 "$work/keyring.log" >&2
    echo "the bus said:" >&2
    cat "$work/bus.log" >&2
    echo "the bus saw (names' owners, errors):" >&2
    sleep 0.2
    awk '/member=NameOwnerChanged/ { t = $2; n = 0; e = 0; next }
        /^error/ { print "  " $0; e = 1; next }
        /^ *string/ { v = $2; gsub(/"/, "", v)
            if (e) { print "    " substr($0, index($0, $2)); e = 0; next }
            a[n++] = v
            if (n == 3) { if (a[0] !~ /^:/) print "  " t, a[0] ":", (a[1] == "" ? "-" : a[1]), "->", (a[2] == "" ? "-" : a[2]); n = 0 } }' \
        "$work/bus-watch.log" >&2 || true
    echo "processes of this session:" >&2
    for p in /proc/[0-9]*; do
        if { tr '\0' '\n' < "$p/environ"; } 2>/dev/null | grep -qx "DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS"; then
            echo "  ${p#/proc/} $(tr '\0' ' ' < "$p/cmdline")" >&2
        fi
    done
fi
exit "$status"
