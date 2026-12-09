# Phone-like videos for the video checks, made at test time (no media file
# in the repository): a Pixel's (H.264, AAC, variable frame rate, turned a
# quarter in its matrix, index after the media), an iPhone's (HEVC tagged
# hvc1 in a MOV, B-frames so an edit list, AAC) and a stream with no picture.
#   samples.sh <ffmpeg> <folder>
set -eu
ff=$1 out=$2
mkdir -p "$out"
work=$(mktemp -d)
q="-hide_banner -loglevel error -y"
"$ff" $q -f lavfi -i testsrc2=size=1280x720:rate=30:duration=8 -f lavfi -i sine=frequency=440:duration=8 \
  -vf "setpts='if(mod(N,5),N/30,N/30+0.013)/TB'" -fps_mode vfr -c:v libx264 -profile:v high -bf 2 -g 30 -pix_fmt yuv420p \
  -c:a aac -b:a 96k "$work/upright.mp4"
# turned a quarter in the file's own matrix, as a phone held upright writes it
"$ff" $q -display_rotation:v:0 90 -i "$work/upright.mp4" -c copy "$out/pixel-h264.mp4"
"$ff" $q -f lavfi -i testsrc2=size=1280x720:rate=30:duration=8 -f lavfi -i sine=frequency=330:duration=8 \
  -c:v libx265 -tag:v hvc1 -x265-params log-level=error:bframes=3:keyint=30 -pix_fmt yuv420p \
  -c:a aac -b:a 96k "$out/iphone-hevc.mov"
"$ff" $q -f lavfi -i sine=frequency=220:duration=4 -c:a aac "$out/sound-only.m4a"
