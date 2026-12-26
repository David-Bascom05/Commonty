# kinds.sh <binary> : near back per kind of file, one after the other
S=${S:?a scratch folder}; cd $S; mkdir -p kinds
mk() { [ -f "kinds/$1" ] || ffmpeg -hide_banner -loglevel error -y -f lavfi -i "gradients=size=$2:rate=24:duration=180:c0=0x0d1b3a:c1=0x7a2a5e:c2=0xe2725b:c3=0x1f6f6a:nb_colors=4:speed=0.01:seed=7" -f lavfi -i "sine=r=48000:f=220:d=180" -c:v $3 -preset $4 -g $5 -keyint_min $5 -pix_fmt yuv420p $6 -c:a aac kinds/$1; }
X="-x265-params log-level=error:scenecut=0:keyint"
mk h264-2s.mp4 1280x720 libx264 veryfast 48 "-sc_threshold 0 -movflags +faststart" & mk h264-10s.mp4 1280x720 libx264 veryfast 240 "-sc_threshold 0 -movflags +faststart" & wait
mk h264-10s-1080.mp4 1920x1080 libx264 veryfast 240 "-sc_threshold 0 -movflags +faststart" & mk hevc-2s.mp4 1280x720 libx265 ultrafast 48 "$X=48 -tag:v hvc1 -movflags +faststart" & wait
mk hevc-10s.mp4 1280x720 libx265 ultrafast 240 "$X=240 -tag:v hvc1 -movflags +faststart"
for f in h264-2s h264-10s h264-10s-1080 hevc-2s hevc-10s; do [ -f kinds/$f.mkv ] || ffmpeg -loglevel error -y -i kinds/$f.mp4 -c copy -tag:v 0 kinds/$f.mkv; done
for f in ${KINDS:-h264-2s.mp4 h264-10s.mp4 h264-10s-1080.mp4 hevc-2s.mp4 hevc-10s.mp4 h264-2s.mkv h264-10s.mkv hevc-10s.mkv}; do
sed "s#WALK_MOVIE=\$S/samples/walk-film.mkv#WALK_MOVIE=$S/kinds/$f#" walk-only.sh > walk-kind.sh
WALK_SKIP=Docs WALK_UNTIL=PlayerJumpTimes timeout 200 bash walk-kind.sh k-$f $1 movies; echo "$f: $(grep -ao 'near forward [0-9].*far back [0-9]* ms ([0-9 ]*)\|near forward: [^|]*' pl-k-$f.log | head -1 | cut -c1-260)"; done
