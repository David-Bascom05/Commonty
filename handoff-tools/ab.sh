S=/tmp/claude-0/s/831631675943/scratchpad
for r in 1 2; do for b in $BINS; do $S/tools/jumps.sh $b ab-$b-$r $FILMS --jumps ${N:-48} --jobs 1 --limit 200; done; done
echo all > $S/ab.done
