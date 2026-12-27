S=/tmp/claude-0/s/831631675943/scratchpad; cd /home/user/Commonty; H=$(git rev-parse HEAD); echo "head $H"
rm -rf $S/ui-f3*; (cd /tmp; APP=$S/bin19/commonty-app RUNS=f3 bash $S/tools/ui.sh)
grep -E "screens, no errors$|did not show|^exit" $S/ui-f3.txt; grep -E "did not hold:" $S/ui-f3.txt | cut -c1-400 | sort -u; grep -A1 "JumpTimes (" $S/ui-f3.txt | cut -c1-260
MOST=1000 LOCK=hand5 $S/tools/jumps.sh bin19 hand5 av1-10.mkv --hand --jumps 200 --jobs 1 --limit 900 --black 1500; cut -c1-240 $S/hand5.txt; grep -aoE "again from here [^|]*" $S/hand5/*.log | sort | uniq -c | head
rm -rf $S/vt; mkdir $S/vt; cp -r app/web $S/vt/web; (cd $S/vt; timeout 500 bash /home/user/Commonty/tests/photos/video-test.sh /home/user/Commonty/tests/photos $S/vt/web /opt/pw-browsers/chromium /usr/local/bin/ffmpeg > $S/vt/log 2>&1; echo "photos video exit $?"; tail -5 $S/vt/log | cut -c1-400)
$S/tools/in.sh "J=8 bash $S/tools/clippy3.sh android,windows,linux"; cat $S/clippy.txt
