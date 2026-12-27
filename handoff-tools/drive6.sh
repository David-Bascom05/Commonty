S=/tmp/claude-0/s/831631675943/scratchpad
shot(){ import -window root -crop 960x680+0+0 +repage $S/hand-$N-$1.png; }
click(){ xdotool mousemove $1 $2; sleep .3; xdotool click 1; }
sleep 11; click 550 436; sleep 5; click $CARD 640; sleep 2.5; shot k0; click 130 556; sleep 5; xdotool mousemove 500 300; sleep .2; click 788 632; sleep .7; shot k1; click 728 452; sleep .8; shot k2; sleep 1.2; shot k3
