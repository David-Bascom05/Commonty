S=/tmp/claude-0/s/831631675943/scratchpad; rm -f $S/tb.done
MOST=3000 $S/tools/jumps.sh bin5 tb --jumps 40 --jobs 1 --limit 200; touch $S/tb.done
