#!/bin/bash
# ssh-keyscan for the build: SSH cannot be replayed (its key exchange is
# fresh every time), so the host keys GitHub's scripts ask for were taken
# once, when the lock was recorded (known_hosts), and are given from there.
# Only during a stage: run.sh puts it first in PATH and takes it away.
types=rsa,ecdsa,ed25519
hosts=()
while [ $# -gt 0 ]; do
  case $1 in
    -t) types=$2; shift 2 ;;
    -*) shift ;;
    *) hosts+=("$1"); shift ;;
  esac
done
status=1
for h in "${hosts[@]}"; do
  for t in ${types//,/ }; do
    case $t in rsa) k=ssh-rsa ;; ecdsa) k=ecdsa-sha2-nistp256 ;; ed25519) k=ssh-ed25519 ;; *) k=$t ;; esac
    if grep "^$h $k " /run/commonty-payload/known_hosts; then status=0; fi
  done
done
exit $status
