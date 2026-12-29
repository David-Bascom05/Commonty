#!/bin/bash
# Dictation in a real GNOME 46 (Ubuntu 24.04's), without a screen: its shortcut set up, GNOME's own question answered, a sentence
# said and the text typed into another program and a terminal. Not in CI: it takes 2 GB, root and a speech model.
#
#   sudo tests/dictation/gnome.sh FOLDER MODELS RECORDINGS
#
# FOLDER: made once with debootstrap and used again. MODELS: Whisper small and the voice detector, by their hash, as in an
# account's dictation-models. RECORDINGS: 05-0 to 05-3, each a .wav and what is said in it as a .txt, and scratch.wav, "Scratch that."
# It writes ok or FAILED for each step, and pictures of the screen into FOLDER/tmp/out.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$1 models=$2 recordings=$3
if [ ! -e "$root/made" ]; then
  debootstrap --variant=minbase --components=main,universe noble "$root" http://archive.ubuntu.com/ubuntu
  # no service is started in it
  printf '#!/bin/sh\nexit 101\n' > "$root/usr/sbin/policy-rc.d"
  chmod +x "$root/usr/sbin/policy-rc.d"
  DEBIAN_FRONTEND=noninteractive chroot "$root" apt-get install -y --no-install-recommends gnome-shell gnome-settings-daemon gnome-terminal \
    xdg-desktop-portal xdg-desktop-portal-gnome xdg-desktop-portal-gtk pipewire pipewire-bin pipewire-alsa wireplumber dbus dbus-user-session \
    dconf-gsettings-backend dconf-service dconf-cli rtkit gjs python3-gi gir1.2-gtk-4.0 at-spi2-core ibus fonts-dejavu-core libgl1-mesa-dri libgtk-3-0t64
  touch "$root/made"
fi
program=$(cd "$here/../.." && cargo build -p commonty-app --example gnome_session --message-format=json | python3 -c '
import json, sys
print([m["executable"] for m in map(json.loads, sys.stdin) if m.get("target", {}).get("name") == "gnome_session" and m.get("executable")][-1])')
mkdir -p "$root/root/models" "$root/root/sp"
cp "$program" "$root/root/dictation-session"
cp "$here"/{session.sh,person.py,field.py} "$root/root/"
cp -r "$models"/. "$root/root/models/"
cp "$recordings"/{05-[0-3].*,scratch.wav} "$root/root/sp/"
chroot "$root" sh -c 'command -v espeak-ng || apt-get install -y --no-install-recommends espeak-ng' > /dev/null
chroot "$root" espeak-ng -w /root/sp/shorter.wav "Make it shorter."
# no desktop file: an AppImage installs none, and GNOME 46 asks for none
rm -f "$root/usr/share/applications/org.commonty.app.desktop"
cp "$here/../../app/tauri/icons/128x128.png" "$root/usr/share/pixmaps/org.commonty.app.png"
for d in proc dev dev/pts; do mountpoint -q "$root/$d" || mount --bind "/$d" "$root/$d"; done
trap 'for d in dev/pts dev proc; do umount -l "$root/$d" || true; done' EXIT
scene() {
  rm -f "$root/tmp/term" "$root/tmp/field" "$root/tmp/mail-did" "$root/tmp/secret"
  timeout 230 chroot "$root" env LIMIT=200 "$@" bash /root/session.sh 2>&1 | grep -E '^ok|FAILED|panicked|Traceback'
  ! grep -q panicked "$root/tmp/out/dictation.log"
}
scene
echo "with German as the second layout, and in use:"
scene SOURCES="[('xkb', 'us'), ('xkb', 'de')]" IN_USE="[('xkb', 'de')]"
