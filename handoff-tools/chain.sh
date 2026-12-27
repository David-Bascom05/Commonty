S=/tmp/claude-0/s/831631675943/scratchpad
J=8 bash $S/tools/build1.sh; rm -rf $S/ui-l2*; cd /tmp
APP=$S/binboth/commonty-app RUNS=l2 bash $S/tools/ui.sh
grep -E "screens, no errors$|did not show|^exit" $S/ui-l2.txt; grep -E "did not hold:" $S/ui-l2.txt | cut -c1-400 | sort -u; grep -A1 "JumpTimes (" $S/ui-l2.txt | cut -c1-260
