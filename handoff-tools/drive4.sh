S=/tmp/claude-0/s/831631675943/scratchpad
shot(){ import -window root -crop 960x680+0+0 +repage $S/hand-$N-$1.png; }
click(){ xdotool mousemove $1 $2; sleep .3; xdotool click 1; }
sleep 11; click 550 436; sleep 6; click 578 415; sleep 7; xdotool mousemove 500 300; sleep .2; xdotool mousemove 520 320; sleep .5; shot p1; click 788 632; sleep 1.5; shot p2; sleep 25; shot p3
