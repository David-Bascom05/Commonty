S=/tmp/claude-0/s/831631675943/scratchpad # many.sh <bin> <film> <prefix> <sessions a lane> <lanes> <jumps>
for l in $(seq $5); do ( for k in $(seq $4); do LOCK=$3$l MOST=100 $S/tools/jumps.sh $1 $3-$l-$k $2 --jumps $6 --jobs 1 --limit 80 $7; done ) & done; wait; echo > $S/$3.done
