# hand1.sh <bin> <lib> <drive> [files]: inside the namespace, no network but its own loopback
S=/tmp/claude-0/s/831631675943/scratchpad; exec $S/tools/in.sh "unshare -n bash -c 'python3 $S/tools/lo.py; N=$N bash $S/tools/handapp.sh $1 $2 $3 $4'"
