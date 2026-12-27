S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty; echo "head $(git rev-parse HEAD)"
rm -rf $S/ui-f6*; (cd /tmp; APP=$S/binB/commonty-app RUNS=f6 bash $S/tools/ui.sh)
grep -E "screens, no errors$|did not show|^exit" $S/ui-f6.txt; grep -E "did not hold:" $S/ui-f6.txt | cut -c1-400 | sort -u; grep -A1 -E "JumpTimes \(" $S/ui-f6.txt | cut -c1-260
one() { $S/tools/in.sh "UNTIL=PlayerPreparedGoesLock LIMIT=150 bash $S/tools/again2.sh binB busy-$1 'PlayerOpen|PlayerSubtitles|PlayerSubtitlesPlay|PlayerCaptionStyle|PlayerPreparedReopen|PlayerJumpStuck|PlayerBeginsAgain|PlayerPreparedGoesLock'" > /dev/null; echo "$1 $(grep -c '^walk: Player' $S/busy-$1.log) steps, $(grep -c 'did not hold' $S/busy-$1.log) red, $(tail -1 $S/busy-$1.log)"; }
for r in $(seq 1 10); do for k in a b c; do one $r$k & done; wait; done
$S/tools/in.sh "J=8 bash $S/tools/clippy3.sh android,windows,linux"; cat $S/clippy.txt
