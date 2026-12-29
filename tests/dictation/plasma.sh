#!/bin/bash
# Dictation in a real KDE Plasma 6.6 (Ubuntu 26.04's window manager and portal), without a screen: KDE's two questions answered, a
# sentence said with the shortcut held or tapped, and the text typed into another program and a terminal while its keys are still
# held. Not in CI: it takes 2 GB, root and a speech model. FOLDER, MODELS, RECORDINGS and what it writes are as for gnome.sh.
#
#   sudo tests/dictation/plasma.sh FOLDER MODELS RECORDINGS
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$1 models=$2 recordings=$3
if [ ! -e "$root/made" ]; then
  # an older debootstrap has no name for it: every Ubuntu is made the same way
  debootstrap --variant=minbase --components=main,universe resolute "$root" http://archive.ubuntu.com/ubuntu gutsy
  # no service is started in it
  printf '#!/bin/sh\nexit 101\n' > "$root/usr/sbin/policy-rc.d"
  chmod +x "$root/usr/sbin/policy-rc.d"
  DEBIAN_FRONTEND=noninteractive chroot "$root" apt-get install -y --no-install-recommends kwin-wayland kwin-common qt6-wayland plasma-integration qml6-module-org-kde-kquickcontrols breeze konsole \
    xdg-desktop-portal xdg-desktop-portal-kde pipewire pipewire-bin pipewire-alsa wireplumber dbus dbus-user-session dconf-gsettings-backend libglib2.0-bin \
    python3-gi gir1.2-gtk-4.0 gir1.2-atspi-2.0 at-spi2-core fonts-dejavu-core libgl1-mesa-dri libgtk-3-0t64
  touch "$root/made"
fi
program=$(cd "$here/../.." && cargo build -p commonty-app --example gnome_session --message-format=json | python3 -c '
import json, sys
print([m["executable"] for m in map(json.loads, sys.stdin) if m.get("target", {}).get("name") == "gnome_session" and m.get("executable")][-1])')
mkdir -p "$root/root/models" "$root/root/sp"
cp "$program" "$root/root/dictation-session"
cp "$here"/{plasma_session.sh,plasma_person.py,person.py,field.py} "$root/root/"
cp -r "$models"/. "$root/root/models/"
cp "$recordings"/05-[0-3].* "$root/root/sp/"
# as the packages install it
install -Dm644 "$here/../../app/tauri/known.desktop" "$root/usr/share/applications/org.commonty.app.desktop"
ln -sf /root/dictation-session "$root/usr/bin/commonty-app"
rm -f "$root/tmp/term" "$root/tmp/field"
for d in proc dev dev/pts; do mountpoint -q "$root/$d" || mount --bind "/$d" "$root/$d"; done
trap 'for d in dev/pts dev proc; do umount -l "$root/$d" || true; done' EXIT
timeout 150 chroot "$root" env LIMIT=130 bash /root/plasma_session.sh 2>&1 | grep -E '^ok|FAILED|panicked|Traceback'
! grep -q panicked "$root/tmp/out/dictation.log"
