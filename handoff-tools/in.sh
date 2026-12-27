#!/usr/bin/env bash
# run a command in the one private mount namespace whose / is an overlay with its writes in scratch
S=/tmp/claude-0/s/831631675943/scratchpad; export S; R=$S/ov/root
p=$(cat $S/ov/pid 2>/dev/null)
if ! [ -n "$p" ] || ! kill -0 "$p" 2>/dev/null; then
  setsid unshare -m --propagation private bash -c '
    set -e; R=$S/ov/root
    mount -t overlay overlay -o lowerdir=/,upperdir=$S/ov/up,workdir=$S/ov/work $R
    for m in /proc /sys /dev; do mount --rbind $m $R$m; done
    mkdir -p $R$S $R/home/user/Commonty
    mount --bind $S $R$S; mount --bind /home/user/Commonty $R/home/user/Commonty
    echo $$ > $S/ov/pid; touch $S/ov/ready; exec sleep infinity' > /dev/null 2>&1 < /dev/null &
  rm -f $S/ov/ready; for i in $(seq 50); do [ -e $S/ov/ready ] && break; sleep 0.1; done; p=$(cat $S/ov/pid)
fi
exec nsenter -m -t "$p" chroot $R /usr/bin/env S=$S bash -c "cd /home/user/Commonty && . $S/tools/env.sh && $1"
