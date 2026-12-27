S=/tmp/claude-0/s/831631675943/scratchpad
shot(){ import -window root -crop 960x680+0+0 +repage $S/hand-$N-$1.png; }
click(){ xdotool mousemove $1 $2; sleep .3; xdotool click 1; }

sleep 11; click 550 436; sleep 6; click 578 415; sleep 6; xdotool mousemove 500 300; sleep .2; click 788 632; sleep 1; shot q1; click 728 420; sleep 1.2; shot q2; sleep 3; shot q3; xdotool key Escape; sleep 2; shot q4; click 578 415; sleep 6;  xdotool mousemove 500 300; sleep .2; click 788 632; sleep 1; shot q5
