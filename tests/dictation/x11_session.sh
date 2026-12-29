#!/bin/bash
# Inside the folder x11.sh made: an X server without a screen, a window manager, a microphone that hears what is played to it, and the
# person (x11_person.py).
export HOME=/root/home XDG_RUNTIME_DIR=/tmp/run LC_ALL=C.UTF-8 XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=openbox DISPLAY=:77 GDK_BACKEND=x11 NO_AT_BRIDGE=1
if [ -z "$IN_SESSION" ]; then
  exec env IN_SESSION=1 dbus-run-session -- bash "$0"
fi
unset WAYLAND_DISPLAY
rm -rf "$HOME" "$XDG_RUNTIME_DIR" /tmp/out /tmp/Mail.did; mkdir -p "$HOME/.config/pipewire/pipewire.conf.d" "$XDG_RUNTIME_DIR" /tmp/out /tmp/.X11-unix; chmod 700 "$XDG_RUNTIME_DIR"
trap 'kill $(jobs -p) 2>/dev/null' EXIT
cat > "$HOME/.config/pipewire/pipewire.conf.d/mic.conf" <<'C'
context.objects = [ { factory = adapter args = { factory.name = support.null-audio-sink node.name = "speaker" media.class = "Audio/Sink" audio.position = [ MONO ] object.linger = true } } ]
context.modules = [ { name = libpipewire-module-loopback args = { audio.position = [ MONO ]
  capture.props = { node.name = "ear" target.object = "speaker" stream.capture.sink = true }
  playback.props = { node.name = "mic" media.class = "Audio/Source" } } } ]
C
Xvfb :77 -screen 0 1200x800x24 -nolisten tcp -noreset > /tmp/out/x.log 2>&1 &
for _ in $(seq 60); do xdotool getdisplaygeometry > /dev/null 2>&1 && break; sleep 0.25; done
openbox > /tmp/out/openbox.log 2>&1 &
pipewire > /tmp/out/sound.log 2>&1 &
sleep 0.5
wireplumber >> /tmp/out/sound.log 2>&1 &
for _ in $(seq 20); do wpctl status | grep -q "\*.*mic" && break; sleep 0.25; done
timeout "${LIMIT:-80}" python3 /root/x11_person.py
