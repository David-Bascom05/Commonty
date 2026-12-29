# A film as films come, for the walk's player (app/tauri/src/walk_movies.rs),
# made at test time (no media file in the repository): three minutes of
# H.264 with B-frames and a keyframe every two seconds, silent 5.1 AC-3 in
# English and in German,
# chapters, and English and German subtitles with a line every two seconds,
# in Matroska.
#   walk-film.sh <ffmpeg> <out.mkv>
set -eu
ff=$1 out=$2
work=$(mktemp -d)
q="-hide_banner -loglevel error -y"
printf ';FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=90000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=90000\nEND=180000\ntitle=Two\n' > "$work/chapters.txt"
for lang in eng ger; do
  : > "$work/$lang.srt"
  for i in $(seq 1 89); do
    s=$((i * 2))
    printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,800\n%s line %d\n\n' "$i" $((s / 60)) $((s % 60)) $((s / 60)) $((s % 60 + 1)) "$lang" "$i" >> "$work/$lang.srt"
  done
done
"$ff" $q -f lavfi -i testsrc2=size=640x360:rate=24:duration=180 -f lavfi -i anullsrc=r=48000:cl=5.1 \
  -i "$work/chapters.txt" -i "$work/eng.srt" -i "$work/ger.srt" \
  -map 0:v -map 1:a -map 1:a -map 3:s -map 4:s -map_chapters 2 -t 180 \
  -c:v libx264 -preset veryfast -profile:v high -bf 2 -g 48 -pix_fmt yuv420p -c:a ac3 -b:a 192k -c:s srt \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=ger -metadata:s:s:0 language=eng -metadata:s:s:1 language=ger "$out"
