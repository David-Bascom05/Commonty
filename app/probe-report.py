# MEASUREMENT ONLY: the web process's samples around the click, by thread
import collections, re, sys
samples, click = sys.argv[1], int(sys.argv[2])
offset = float(sys.argv[3])  # wall seconds minus monotonic seconds
start, end = click / 1000 - offset, click / 1000 - offset + 0.22
head = re.compile(r"^(.*?)\s+(\d+)/(\d+)\s+([\d.]+):\s")
cur, stacks = None, []
for line in open(samples, errors="replace"):
    m = head.match(line)
    if m:
        cur = None
        comm, pid, tid, t = m[1].strip(), m[2], m[3], float(m[4])
        if comm.startswith("WebKitWebProc") and pid == tid and start <= t <= end:
            cur = [int((t - start) * 1000), []]
            stacks.append(cur)
    elif cur is not None and line.strip():
        cur[1].append(line.split(None, 1)[1].strip() if len(line.split()) > 1 else line.strip())
print(f"main thread of the web process, samples in the 220 ms after the click: {len(stacks)} (each 0.5 ms of CPU)")
def top(name, keys):
    print(f"-- {name}")
    for k, n in collections.Counter(keys).most_common(25):
        print(f"{n:5d}  {k}"[:260])
top("by library of the innermost frame", [s[1][0].rsplit(" ", 1)[-1] for s in stacks if s[1]])
top("by innermost function", [s[1][0] for s in stacks if s[1]])
top("by any function on the stack", [f for s in stacks for f in set(s[1])])
top("by 10 ms and library", [f"{s[0] // 10 * 10:3d} ms {s[1][0].rsplit(' ', 1)[-1]}" for s in stacks if s[1]])
