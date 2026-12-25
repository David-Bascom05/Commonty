# A member's computer at its busiest, as the box sees its QEMU: all its memory
# taken with bytes that do not compress and read over and over, every core
# running, its disk written and flushed. computer.py <MiB> <cores> <file>;
# no core to run, or no file to write: without that load
import os
import random
import sys

mib, cores, path = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
held = [os.urandom(1 << 20) for _ in range(mib)]
print("holds all of it", flush=True)
for _ in range(cores):
    if not os.fork():
        n = 0
        while True:
            block = held[random.randrange(mib)]
            n += sum(block[i] for i in range(0, 1 << 20, 4096))
if path == "none":
    os.wait()
with open(path, "wb") as f:
    while True:
        f.seek(random.randrange(64) << 22)
        for block in random.sample(held, 4):
            f.write(block)
        f.flush()
        os.fsync(f.fileno())
