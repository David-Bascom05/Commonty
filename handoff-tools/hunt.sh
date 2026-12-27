# hunt.sh <bin> <tag> <sessions> <jumps>: short sessions of the converted film, one window at a time; only a green one's logs are kept
S=/tmp/claude-0/s/831631675943/scratchpad; echo $$ > $S/hunt.pid; mkdir -p $S/hunt; cd /home/user/Commonty
for k in $(seq $3); do n=hunt/$2-$k
  JUMPS_GST=",glbasetexture:6,glbasememory:5,glbasebuffer:6" MOST=70 $S/tools/jumps.sh $1 $n h264.converted --jumps $4 --jobs 1 --limit 55
  g=$(grep -h "^RAW" $S/$n/*readings.txt 2>/dev/null | grep -oE '[0-9]+:[0-9]+g' | wc -l); r=$(grep -h "^RAW" $S/$n/*readings.txt 2>/dev/null | wc -l)
  echo "$k jumps $r green $g $(grep -oE '^(ok|BAD).{0,60}' $S/$n.txt | head -1)" >> $S/hunt/$2.sum; [ "$g" = 0 ] && rm -rf $S/$n
done; echo done >> $S/hunt/$2.sum
