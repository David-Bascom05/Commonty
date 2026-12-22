#!/usr/bin/env python3
# Scratch profiling (never merged): stamps each line of nix's internal-json log with the time.
import sys, time
out = open(sys.argv[1], "w", buffering=1)
for line in sys.stdin:
    out.write(f"{time.time():.3f}\t{line}")
