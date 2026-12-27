# force.sh <bin> <name> <film>: 60 jumps over a slow link; decode failures the player's log holds
S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty; export WALK_RTT_MS=${RTT:-300} JUMPS_GST=",webkitmediaplayer:3,videodecoder:3,libav:2,av1dec:3"
MOST=330 LOCK=$2 $S/tools/jumps.sh $1 $2 $3 --hand --jumps ${N:-60} --jobs 1 --limit 300 --black 3000
head -1 $S/$2.txt | cut -c1-230; for g in $S/$2/*gst*.log; do [ -s $g ] && echo "$3: decode failures $(grep -ac 'Failed to decode frame' $g), in $(grep -a 'Failed to decode frame' $g | cut -c1-9 | sort -u | wc -l) moments"; done
