S=/tmp/claude-0/s/831631675943/scratchpad
for k in $RUNS; do $S/tools/in.sh "cd app && WALK_SECTIONS=movies UI_AGENT=0 timeout 900 bash ./check-native-ui.sh ${APP:-$S/bin17/commonty-app} $S/ui-$k" > $S/ui-$k.txt 2>&1; echo "exit $?" >> $S/ui-$k.txt; done; echo > $S/ui.done
