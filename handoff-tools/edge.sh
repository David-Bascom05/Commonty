S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty; export WALK_RTT_MS=${RTT:-150}
MOST=${T:-170} LOCK=$2 $S/tools/jumps.sh $1 $2 $3 --edge --jumps ${N:-24} --jobs 1 --limit 150 --black 5000; echo "== $2"; head -${H:-5} $S/$2.txt | cut -c1-230
