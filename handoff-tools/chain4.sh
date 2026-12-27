S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty; echo "head $(git rev-parse HEAD)"
$S/tools/in.sh "cargo build --profile test -p commonty-app --bin commonty-app 2>&1 | grep -E '^error|-->|Finished'"; cp $S/target/debug/commonty-app $S/bin20/ || exit 1
rm -rf $S/ui-f5*; (cd /tmp; APP=$S/bin20/commonty-app RUNS=f5 bash $S/tools/ui.sh)
grep -E "screens, no errors$|did not show|^exit" $S/ui-f5.txt; grep -E "did not hold:" $S/ui-f5.txt | cut -c1-400 | sort -u; grep -A1 -E "(JumpTimes|JumpStuck|BeginsAgain|CaptionStyle|GoesLock) \(" $S/ui-f5.txt | cut -c1-260
$S/tools/in.sh "cargo test -p commonty-app every_action_the_pages_send_has_a_call 2>&1 | grep -E '^test .*call|^error'"
$S/tools/in.sh "J=8 bash $S/tools/clippy3.sh android,windows,linux"; cat $S/clippy.txt
