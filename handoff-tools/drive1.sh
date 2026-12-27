S=/tmp/claude-0/s/831631675943/scratchpad
shot(){ import -window root $S/hand-$1.png 2>/dev/null || xwd -root -silent | convert xwd:- $S/hand-$1.png; }
sleep 14; shot ${N:-a}-1
