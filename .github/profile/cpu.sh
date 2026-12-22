#!/usr/bin/env bash
# Scratch profiling: busy CPUs every 2 s from /proc/stat, and memory
read -r _ u n s i w q sq st _ < /proc/stat; pb=$((u+n+s+q+sq+st)); pt=$((pb+i+w))
while sleep 2; do
  read -r _ u n s i w q sq st _ < /proc/stat; b=$((u+n+s+q+sq+st)); t=$((b+i+w))
  io=$w
  echo "$(date +%s) $(awk -v db=$((b-pb)) -v dt=$((t-pt)) -v c=$(nproc) 'BEGIN{printf "%.2f", dt? db/dt*c : 0}') $(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)"
  pb=$b; pt=$t
done
