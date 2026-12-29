#!/bin/bash
# Inside the Plasma folder (plasma.sh): KDE's window manager without a screen, its portals, a microphone that hears what is played
# to it, and the person (plasma_person.py), whose keyboard needs no question.
export HOME=/root/home XDG_RUNTIME_DIR=/tmp/run LC_ALL=C.UTF-8 XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=KDE KDE_SESSION_VERSION=6 KDE_FULL_SESSION=true LIBGL_ALWAYS_SOFTWARE=1 QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 QT_QPA_PLATFORM=wayland KWIN_WAYLAND_NO_PERMISSION_CHECKS=1
if [ -z "$IN_SESSION" ]; then exec env IN_SESSION=1 dbus-run-session -- bash "$0"; fi
rm -rf "$HOME" "$XDG_RUNTIME_DIR" /tmp/out; mkdir -p /tmp/.X11-unix "$HOME/.config/pipewire/pipewire.conf.d" "$XDG_RUNTIME_DIR" /tmp/out; chmod 700 "$XDG_RUNTIME_DIR"
trap 'kill $(jobs -p) 2>/dev/null' EXIT
cat > "$HOME/.config/pipewire/pipewire.conf.d/mic.conf" <<'C'
context.objects = [ { factory = adapter args = { factory.name = support.null-audio-sink node.name = "speaker" media.class = "Audio/Sink" audio.position = [ MONO ] object.linger = true } } ]
context.modules = [ { name = libpipewire-module-loopback args = { audio.position = [ MONO ]
  capture.props = { node.name = "ear" target.object = "speaker" stream.capture.sink = true }
  playback.props = { node.name = "mic" media.class = "Audio/Source" } } } ]
C
printf '[Layout]\nUse=true\nLayoutList=%s\n' "${LAYOUTS:-us,de,ru}" > "$HOME/.config/kxkbrc"
kwin_wayland --virtual --width 1280 --height 800 --no-lockscreen --xwayland --socket wayland-0 > /tmp/out/shell.log 2>&1 &
for _ in $(seq 60); do [ -S "$XDG_RUNTIME_DIR/wayland-0" ] && break; sleep 0.25; done
sleep 1
export WAYLAND_DISPLAY=wayland-0
dbus-update-activation-environment --all
pipewire > /tmp/out/sound.log 2>&1 & sleep 0.5
wireplumber >> /tmp/out/sound.log 2>&1 &
for _ in $(seq 20); do wpctl status | grep -q "\*.*mic" && break; sleep 0.25; done
gdbus call --session -d org.freedesktop.impl.portal.PermissionStore -o /org/freedesktop/impl/portal/PermissionStore -m org.freedesktop.impl.portal.PermissionStore.Set kde-authorized true remote-desktop "{'': ['yes']}" "<byte 0x00>"
timeout "${LIMIT:-60}" python3 /root/plasma_person.py
