#!/usr/bin/env python3
# Scratch profiling: per-derivation wall time, concurrency, CPU use and the
# stretches where one build held everything up, from stamp.py's log and cpu.sh's samples.
import json, re, sys, collections
log, cpu = sys.argv[1], sys.argv[2]
start, stop, kind, name = {}, {}, {}, {}
t0 = None
for line in open(log, errors="replace"):
    ts, _, rest = line.partition("\t")
    if not rest.startswith("@nix "):
        continue
    try:
        e = json.loads(rest[5:])
    except ValueError:
        continue
    t = float(ts); t0 = t0 or t
    if e.get("action") == "start" and e.get("type") in (105, 108, 100):
        start[e["id"]] = t; kind[e["id"]] = e["type"]
        f = e.get("fields") or []
        name[e["id"]] = re.sub(r"^/nix/store/[a-z0-9]{32}-", "", str(f[0])) if f else e.get("text", "")
    elif e.get("action") == "stop" and e["id"] in start:
        stop[e["id"]] = t
end = max(stop.values()) if stop else t0
builds = [(stop[i] - start[i], name[i], start[i] - t0, stop[i] - t0) for i in start if kind[i] == 105 and i in stop]
subs = [stop[i] - start[i] for i in start if kind[i] in (108, 100) and i in stop]
print(f"wall {(end - t0)/60:.1f} min; {len(builds)} builds, {sum(b[0] for b in builds)/60:.1f} build-min; {len(subs)} fetches")
print("top builds (min, start..end min):")
for d, n, s, e in sorted(builds, reverse=True)[:40]:
    print(f"  {d/60:6.2f}  {s/60:6.1f}..{e/60:6.1f}  {n}")
groups = collections.defaultdict(lambda: [0, 0.0])
for d, n, *_ in builds:
    g = "rust crates" if n.startswith("rust_") else n.split("-")[0]
    groups[g][0] += 1; groups[g][1] += d
print("by group (count, build-min):")
for g, (c, d) in sorted(groups.items(), key=lambda x: -x[1][1])[:25]:
    print(f"  {d/60:7.1f}  {c:5d}  {g}")
samples = [l.split() for l in open(cpu)]
samples = [(float(a), float(b), int(c)) for a, b, c in samples if float(a) >= t0]
print("per minute: running builds (max), busy CPUs (mean), the builds running alone")
minute = collections.defaultdict(list)
for a, b, m in samples:
    minute[int((a - t0) // 60)].append((b, m))
for m in sorted(minute):
    lo, hi = t0 + m * 60, t0 + m * 60 + 60
    running = [n for d, n, s, e in builds if s + t0 < hi and e + t0 > lo]
    busy = sum(x[0] for x in minute[m]) / len(minute[m])
    mem = min(x[1] for x in minute[m])
    alone = running[0] if len(running) == 1 else ""
    print(f"  {m:4d}  builds {len(running):3d}  cpu {busy:4.1f}  memfree {mem:6d}M  {alone[:60]}")
