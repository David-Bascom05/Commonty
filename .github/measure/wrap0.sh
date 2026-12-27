#!/bin/bash
# measuring only: a test program of tests/*.rs is built at opt-level 0, all else as asked
a=("$@"); t=; f=; for x in "$@"; do [ "$x" = --test ] && t=1; case $x in */tests/*.rs|tests/*.rs) f=1;; esac; done
if [ -n "$t$NO0" ] && [ -n "$t" ] && [ -n "$f" ] && [ -z "$NO0" ]; then for i in "${!a[@]}"; do [ "${a[i]}" = opt-level=1 ] && a[i]=opt-level=0; done; echo x >> /tmp/claude-0/s/347666315134/scratchpad/q/zeroed; fi
exec "${a[@]}"
