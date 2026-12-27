S=/tmp/claude-0/s/831631675943/scratchpad; cd $S/finwt; echo "head $(git rev-parse HEAD)"
rm -rf $S/ui-s1*; $S/tools/in.sh "cd $S/finwt/app && WALK_SECTIONS=movies UI_AGENT=0 timeout 900 bash ./check-native-ui.sh $S/binsnd/commonty-app $S/ui-s1" > $S/ui-s1.txt 2>&1; echo "exit $?" >> $S/ui-s1.txt
grep -E "screens, no errors$|did not show|^exit" $S/ui-s1.txt; grep -E "did not hold:" $S/ui-s1.txt | cut -c1-700 | sort -u; grep -A1 -E "(JumpTimes|Soundtrack) \(" $S/ui-s1.txt | cut -c1-420
$S/tools/in.sh "J=4 bash $S/tools/clippy3fin.sh android,windows,linux"; cat $S/clippy-fin.txt
$S/tools/in.sh "cd $S/finwt && cargo test -p commonty-app every_action_the_pages_send_has_a_call 2>&1 | grep -E '^test .*call|^error'"
timeout 250 python3 -W ignore -m unittest discover -s .github/tests > $S/gh-fin.txt 2>&1; tail -1 $S/gh-fin.txt; grep -E "^(FAIL|ERROR):|AssertionError" $S/gh-fin.txt | cut -c1-400
