# repro.sh <bin> <film> <n> <jumps> [args]: short runs one after another; how many had the decoder stop
S=/tmp/claude-0/s/831631675943/scratchpad; b=$1 f=$2 n=$3 j=$4; shift 4; mkdir -p $S/repro
for k in $(seq $n); do
 JUMPS_GST=",avdec*:4,libav:4,h264parse:4,videodecoder:4,qtdemux:4,webkit*:3" MOST=100 LOCK=repro $S/tools/jumps.sh $b repro-$f-$k $f --jumps $j --jobs 1 --limit 90 --black 1500 "$@"
 st=$(grep -ahoE "stopped: .*" $S/repro-$f-$k/$f.log | head -1); echo "$k ${st:-no stop} $(grep -E '^ok|^BAD' $S/repro-$f-$k.txt | cut -c1-70)"
 if [ -z "$st" ]; then rm -rf $S/repro-$f-$k $S/repro-$f-$k.txt; fi
done
