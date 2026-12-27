S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty; echo "head $(git rev-parse HEAD)"
rm -rf $S/ui-f4*; (cd /tmp; APP=$S/bin19/commonty-app RUNS=f4 bash $S/tools/ui.sh)
grep -E "screens, no errors$|did not show|^exit" $S/ui-f4.txt; grep -E "did not hold:" $S/ui-f4.txt | cut -c1-400 | sort -u; grep -A1 -E "(JumpTimes|JumpStuck|BeginsAgain|CaptionStyle|GoesLock) \(" $S/ui-f4.txt | cut -c1-260
$S/tools/in.sh "J=8 bash $S/tools/clippy3.sh android,windows,linux"; cat $S/clippy.txt
