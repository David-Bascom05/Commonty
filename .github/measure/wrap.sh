#!/bin/bash
# times each rustc; the arguments go through as they are
a=$(date +%s%N); "$@"; r=$?; b=$(date +%s%N)
n=$(printf '%s\n' "$@" | grep -A1 -x -- --crate-name | tail -1); t=lib; printf '%s\n' "$@" | grep -qx -- --test && t=test
echo "$(( (b-a)/1000000 )) $t $n" >> /tmp/claude-0/s/347666315134/scratchpad/q/rustc-times; exit $r
