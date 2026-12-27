S=/tmp/claude-0/s/831631675943/scratchpad
w() { grep -E "screens, no errors$|did not show|^exit" $S/ui-$1.txt; grep -E "did not hold:" $S/ui-$1.txt | cut -c1-500 | sort -u; grep -A1 -E "(JumpTimes|CaptionsShow|CaptionsCome) \(" $S/ui-$1.txt | cut -c1-260; }
echo "== jumps head $(git -C /home/user/Commonty rev-parse HEAD)"; (cd /tmp; APP=$S/binB/commonty-app RUNS=f7 bash $S/tools/ui.sh); w f7
cd $S/finwt; echo "== joined $(git rev-parse HEAD)"; touch app/tauri/src/*.rs app/tauri/build.rs app/movies/src/*.rs core/movies/*/src/*.rs
$S/tools/in.sh "cd $S/finwt && cargo build --profile test -p commonty-app --bin commonty-app 2>&1 | grep -E '^error|-->|Finished'"; mkdir -p $S/binfin; cp -r $S/binB/. $S/binfin/; cp $S/target/debug/commonty-app $S/binfin/
rm -rf $S/ui-l3*; $S/tools/in.sh "cd $S/finwt/app && WALK_SECTIONS=movies UI_AGENT=0 timeout 900 bash ./check-native-ui.sh $S/binfin/commonty-app $S/ui-l3" > $S/ui-l3.txt 2>&1; echo "exit $?" >> $S/ui-l3.txt; w l3
