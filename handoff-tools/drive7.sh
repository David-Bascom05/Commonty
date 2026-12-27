S=/tmp/claude-0/s/831631675943/scratchpad
shot(){ import -window root -crop 960x680+0+0 +repage $S/hand-$N-$1.png; }
click(){ xdotool mousemove $1 $2; sleep .3; xdotool click 1; }
sleep 11; click 550 436; sleep 5; shot lib; click $CARD 640; sleep 2.5; shot title; click 130 556; sleep 6; shot play; sleep 6; shot play2; xdotool mousemove 500 300; sleep .2; xdotool key space; sleep 1.2; shot paused
