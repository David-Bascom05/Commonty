# after the hand run: the converted film again alone with the mended check, then the full walk
S=/tmp/claude-0/s/831631675943/scratchpad
while kill -0 7593 2>/dev/null; do sleep 5; done
sleep 20
MOST=1500 bash $S/tools/jumps.sh bin17 hand3 h264.converted --hand --jumps 200 --jobs 1 --limit 1400 --black 1500
cp $S/bin17/commonty-app $S/target/debug/commonty-app
RUNS="f1" bash $S/tools/ui.sh
grep -E "^ok|^BAD|wrong" $S/hand3.txt | cut -c1-300; tail -15 $S/ui-f1.txt | cut -c1-400
