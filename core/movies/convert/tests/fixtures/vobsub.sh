#!/usr/bin/env bash
# How vobsub.mkv was made (2026-12-10): a DVD picture subtitle, a white box
# shown from 0.4 s to 1.6 s over two seconds of black 720x480 MPEG-2. The
# subtitle is encoded by dvdauthor's spumux, taken out of the program stream
# by mencoder and muxed by mkvmerge, so no ffmpeg ever writes it and the
# test is not ffmpeg reading its own output; ffmpeg makes only the black
# picture. Everything in it is made here from nothing: no one else's work,
# so no licence but the repository's (the tools' GPL covers the tools, not
# what they make).
#   nix shell nixpkgs#dvdauthor nixpkgs#mplayer nixpkgs#mkvtoolnix-cli nixpkgs#imagemagick nixpkgs#ffmpeg-headless -c ./vobsub.sh
set -euo pipefail
cd "$(mktemp -d)"
magick -size 720x480 xc:none -fill white -draw "rectangle 240,360 480,420" PNG8:sub.png
printf '<subpictures>\n  <stream>\n    <spu start="00:00:00.40" end="00:00:01.60" image="sub.png" force="yes"/>\n  </stream>\n</subpictures>\n' > sub.xml
ffmpeg -hide_banner -loglevel error -y -f lavfi -i color=c=black:s=720x480:r=25:d=2 -c:v mpeg2video -qscale:v 31 -g 25 -bf 0 -f dvd v.mpg
spumux sub.xml < v.mpg > vs.mpg
mencoder vs.mpg -nosound -ovc copy -o /dev/null -vobsubout s -vobsuboutindex 0 -sid 0
mkvmerge -q -o vobsub.mkv --language 0:und v.mpg --language 0:eng s.idx
echo "$PWD/vobsub.mkv"
