#!/usr/bin/env bash
# A film for the jumps check beside this: two minutes, 24 pictures a second,
# each with its own number drawn across it as twelve bars (white is 1),
# and no green anywhere, so a picture decoded without the ones it is made
# from cannot pass for a whole one. Made at test time, no media file here.
#   jump-film.sh <ffmpeg> <kind> <out.mkv or out.mp4> [WIDTHxHEIGHT]
# 640x360 when no size is named; its colours are said to be BT.709, as films say.
# kinds: h264, h264-far (a full picture every ten seconds, as many downloads
# have; else every two), h264-open, hevc, hevc10, hevc10-open, av1, av1-10. "open": the pictures
# shown just before a key picture are made from ones before it too, as on
# discs: they cannot be decoded after a jump to that key picture.
set -euo pipefail
ff=$1 kind=$2 out=$3 size=${4:-640x360}
bars=""
for k in $(seq 0 11); do
  bars+=",drawbox=x=$((k * 52 + 8)):y=90:w=44:h=50:t=fill:color=white:enable='mod(floor(n/$((1 << k))),2)'"
done
case $kind in
  h264) v=(-c:v libx264 -preset veryfast -g 48 -bf 3 -sc_threshold 0 -pix_fmt yuv420p) ;;
  h264-far) v=(-c:v libx264 -preset veryfast -g 240 -keyint_min 240 -bf 3 -sc_threshold 0 -pix_fmt yuv420p) ;;
  h264-open) v=(-c:v libx264 -preset veryfast -x264-params open-gop=1:b-adapt=0:scenecut=0:keyint=48:min-keyint=48:bframes=3:b-pyramid=2:ref=4 -pix_fmt yuv420p) ;;
  hevc) v=(-c:v libx265 -preset superfast -x265-params log-level=error:keyint=48:min-keyint=48:scenecut=0:open-gop=0:bframes=4 -pix_fmt yuv420p -tag:v hvc1) ;;
  hevc10) v=(-c:v libx265 -preset superfast -x265-params log-level=error:keyint=48:min-keyint=48:scenecut=0:open-gop=0:bframes=4 -pix_fmt yuv420p10le -tag:v hvc1) ;;
  av1) v=(-c:v libsvtav1 -preset 10 -g 48 -pix_fmt yuv420p) ;;
  hevc10-open) v=(-c:v libx265 -preset superfast -x265-params log-level=error:keyint=48:min-keyint=48:open-gop=1:bframes=4:b-adapt=0:scenecut=0 -pix_fmt yuv420p10le -tag:v hvc1) ;;
  av1-10) v=(-c:v libsvtav1 -preset 10 -g 48 -pix_fmt yuv420p10le) ;;
  *) echo "no such kind: $kind" >&2; exit 2 ;;
esac
[[ $out == *.mp4 ]] && v+=(-movflags +faststart) || v+=(-tag:v 0)
SVT_LOG=1 "$ff" -hide_banner -loglevel error -y \
  -f lavfi -i "gradients=s=640x360:r=24:d=120:c0=red:c1=blue:c2=orange:c3=purple:n=4:speed=0.02:seed=7" \
  -f lavfi -i "sine=r=48000:f=220:d=120" \
  -vf "drawbox=x=0:y=80:w=640:h=70:t=fill:color=black$bars,scale=${size/x/:}:out_color_matrix=bt709:out_range=tv,setsar=1" "${v[@]}" -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv -c:a aac "$out"
