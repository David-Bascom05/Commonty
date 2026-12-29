#!/bin/bash
# Inside the GNOME folder (gnome.sh): a GNOME Shell without a screen, its keyboard settings, its portals, a microphone that hears
# what is played to it, and the person (person.py).
export HOME=/root/home XDG_RUNTIME_DIR=/tmp/run LC_ALL=C.UTF-8 XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=GNOME LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=0
if [ -z "$IN_SESSION" ]; then
  # the bus and what it starts get the same folders
  exec env IN_SESSION=1 dbus-run-session -- bash "$0"
fi
rm -rf "$HOME" "$XDG_RUNTIME_DIR" /tmp/out; mkdir -p "$HOME/.config/pipewire/pipewire.conf.d" "$XDG_RUNTIME_DIR" /tmp/out /run/dbus; rm -rf /run/systemd; chmod 700 "$XDG_RUNTIME_DIR"
rm -f /run/dbus/pid; dbus-daemon --system --fork
trap 'kill $(jobs -p) $(cat /run/dbus/pid) 2>/dev/null' EXIT
cat > "$HOME/.config/pipewire/pipewire.conf.d/mic.conf" <<'C'
context.objects = [ { factory = adapter args = { factory.name = support.null-audio-sink node.name = "speaker" media.class = "Audio/Sink" audio.position = [ MONO ] object.linger = true } } ]
context.modules = [ { name = libpipewire-module-loopback args = { audio.position = [ MONO ]
  capture.props = { node.name = "ear" target.object = "speaker" stream.capture.sink = true }
  playback.props = { node.name = "mic" media.class = "Audio/Source" } } } ]
C
gsettings set org.gnome.desktop.input-sources sources "${SOURCES:-[('xkb', 'us')]}"
# the last used is the one in use
gsettings set org.gnome.desktop.input-sources mru-sources "${IN_USE:-[]}"
# with its X server, as a person's has: the selected text is read there
mkdir -p /tmp/.X11-unix; chmod 1777 /tmp/.X11-unix; rm -f /tmp/.X11-unix/* /tmp/.X*-lock
gnome-shell --headless --wayland --unsafe-mode --virtual-monitor 1280x800 > /tmp/out/shell.log 2>&1 &
for _ in $(seq 60); do [ -S "$XDG_RUNTIME_DIR/wayland-0" ] && gdbus call --session -d org.gnome.Mutter.RemoteDesktop -o / -m org.freedesktop.DBus.Peer.Ping > /dev/null 2>&1 && break; sleep 0.25; done
sleep 2
export WAYLAND_DISPLAY=wayland-0
DISPLAY=$(sed -nE 's/.*public X11 display (:[0-9]+).*/\1/p' /tmp/out/shell.log | head -1) XAUTHORITY=$(ls "$XDG_RUNTIME_DIR"/.mutter-Xwaylandauth.* | head -1); export DISPLAY XAUTHORITY; echo "X: $DISPLAY"
dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE XDG_RUNTIME_DIR HOME
# WirePlumber stops without this folder, and GNOME takes it for a logind
mkdir -p /run/systemd/{seats,sessions,users,machines}
pipewire > /tmp/out/sound.log 2>&1 &
sleep 0.5
wireplumber >> /tmp/out/sound.log 2>&1 &
/usr/libexec/gsd-media-keys > /tmp/out/keys.log 2>&1 &
sleep 1
for _ in $(seq 20); do wpctl status | grep -q "\*.*mic" && break; sleep 0.25; done
timeout "${LIMIT:-80}" python3 /root/person.py
