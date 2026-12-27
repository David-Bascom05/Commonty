S=/tmp/claude-0/s/831631675943/scratchpad
shot(){ import -window root -crop 960x680+0+0 +repage $S/hand-$N-$1.png; }
click(){ xdotool mousemove $1 $2; sleep .3; xdotool click 1; }
sleep 11; click 550 436; sleep 7; shot m1; sleep 6; shot m2
