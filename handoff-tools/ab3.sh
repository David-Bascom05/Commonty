# ab2.sh <prefix> <film> <jumps> <bins...>: by turns, one window at a time
echo $$ > /tmp/claude-0/s/831631675943/scratchpad/ab2.pid
S=/tmp/claude-0/s/831631675943/scratchpad; p=$1 f=$2 n=$3; shift 3
for r in ${ROUNDS:-1 2}; do for b in $*; do MOST=130 $S/tools/jumps.sh $b $p-$b-$r $f --jumps $n --jobs 1 --limit 110; done; done; touch $S/$p.done
