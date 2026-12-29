#!/bin/bash
# Dictation's two shortcuts on a real X server with a window manager, without a screen: a command said of the text selected in another
# program, the answer written over it, and Undo. Not in CI: it takes 2 GB, root and a speech model.
#
#   sudo tests/dictation/x11.sh FOLDER MODELS RECORDINGS
#
# FOLDER: the one gnome.sh makes. MODELS and RECORDINGS: as there. The command is said by espeak-ng.
# It writes ok or FAILED for each step.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$1 models=$2 recordings=$3
[ -e "$root/made" ] || { echo "run gnome.sh once first: it makes $root"; exit 1; }
[ -e "$root/usr/bin/openbox" ] || DEBIAN_FRONTEND=noninteractive chroot "$root" apt-get install -y --no-install-recommends xvfb openbox xterm xdotool gir1.2-gtk-3.0 libxtst6 libxi6 espeak-ng
program=$(cd "$here/../.." && cargo build -p commonty-app --example gnome_session --message-format=json | python3 -c '
import json, sys
print([m["executable"] for m in map(json.loads, sys.stdin) if m.get("target", {}).get("name") == "gnome_session" and m.get("executable")][-1])')
mkdir -p "$root/root/models" "$root/root/sp"
cp "$program" "$root/root/dictation-session"
cp "$here"/x11_{session.sh,person.py,field.py} "$root/root/"
cp -r "$models"/. "$root/root/models/"
cp "$recordings"/{05-0.*,scratch.wav} "$root/root/sp/"
for d in proc dev dev/pts; do mountpoint -q "$root/$d" || mount --bind "/$d" "$root/$d"; done
trap 'for d in dev/pts dev proc; do umount -l "$root/$d" || true; done' EXIT
chroot "$root" espeak-ng -s 130 -w /root/sp/command.wav "Make it shorter."
chroot "$root" espeak-ng -s 130 -w /root/sp/learn.wav "Learn this."
timeout 220 chroot "$root" env LIMIT=190 bash /root/x11_session.sh 2>&1 | grep -E '^ok|^   |FAILED|panicked|Traceback|Error'
! grep -q panicked "$root/tmp/out/dictation.log"
