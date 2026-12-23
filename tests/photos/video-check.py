# What Photos' player does before a video's first picture, held to exact
# limits that do not depend on the machine (a runner's speed moves a time,
# never a count of requests or bytes). video-test.js records every request,
# response and append; this reads them.
#   video-check.py <results.json> <samples folder> [--expect-slow]
# With --expect-slow the player is a deliberately slower copy and the check
# must find fault with it: the limits are shown to bite.
import json, os, sys

CHUNK = 1 << 20            # the player's range (video.js)

results, folder = json.load(open(sys.argv[1])), sys.argv[2]
expect_slow = "--expect-slow" in sys.argv

def faults(name, x):
    """What this sample's start does that a fast start does not."""
    size = os.path.getsize(os.path.join(folder, name))
    log, bad = x["log"], []
    at = next((i for i, e in enumerate(log) if e["what"] == "playing"), len(log))
    before = log[:at]
    reqs = [e for e in before if e["what"] == "request"]
    resp = [e for e in before if e["what"] == "response"]
    if not reqs: return ["no request before the first picture"]
    # no step waits for another needlessly: the first request does not wait for the MediaSource to open
    opened = next((i for i, e in enumerate(before) if e["what"] == "sourceopen"), len(before))
    if before.index(reqs[0]) > opened: bad.append("the first request waited for the MediaSource to open")
    # the opening range is the opening range, not more
    first = reqs[0]
    if first.get("to") is None or first["to"] - first["from"] + 1 > CHUNK: bad.append(f"the first request asked for more than {CHUNK} bytes")
    # nothing is asked for twice
    spans = sorted((r["from"], min(r["to"] if r.get("to") is not None else size - 1, size - 1)) for r in reqs)
    for (a, b), (c, d) in zip(spans, spans[1:]):
        if c <= b: bad.append(f"bytes {c}-{min(b, d)} asked for twice"); break
    # nothing is read that the file does not hold, and not more requests than it takes
    got = sum(r["bytes"] for r in resp)
    if got > size: bad.append(f"{got} bytes read before the first picture, of a file of {size}")
    most = -(-size // CHUNK) + 1
    if len(reqs) > most: bad.append(f"{len(reqs)} requests before the first picture, at most {most}")
    # the first media is appended before the file is read through: the opening range, the index, and at
    # most two more ranges are asked for by then (reading ahead is not waiting for the parse)
    tracks = sum(1 for e in before if e["what"] == "track")
    appends = [i for i, e in enumerate(before) if e["what"] == "append"]
    if tracks and len(appends) > tracks:
        asked = [e for e in before[:appends[tracks]] if e["what"] == "request"]
        if len(asked) > 4: bad.append(f"{len(asked)} requests before the first media was appended, at most 4 (the opening range, the index, two read ahead)")
    elif x.get("cannot") is None: bad.append("no media was appended before the first picture")
    return bad

problems, report = [], []
for name, x in results.items():
    if x.get("cannot") is not None or x.get("timeout"): continue
    bad = faults(name, x)
    log = x["log"]
    at = next((i for i, e in enumerate(log) if e["what"] == "playing"), len(log))
    reqs = [e for e in log[:at] if e["what"] == "request"]
    got = sum(e["bytes"] for e in log[:at] if e["what"] == "response")
    # printed: the time, and the same file in a bare video element in the same page and run
    report.append(f"{name}: {len(reqs)} requests, {got} bytes read, started in {x['started']} ms (a bare video element: {x.get('bare')} ms)")
    if x.get("bare") is not None and x["bare"] >= 0 and x["started"] > 20 * x["bare"] + 500:
        bad.append(f"started in {x['started']} ms, against {x['bare']} ms for a bare video element in the same run")
    problems += [f"{name}: {b}" for b in bad]
print("\n".join(report))
if expect_slow:
    if not problems: print("the slower player was not found slower", file=sys.stderr); sys.exit(1)
    print("found slower, as it should be: " + "; ".join(problems))
    sys.exit(0)
for b in problems: print(b, file=sys.stderr)
sys.exit(1 if problems else 0)
