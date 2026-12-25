#!/usr/bin/env python3
"""Asks Qwen3-ASR what the probe's sound files say and compares that with what
they were given, beside in.tsv: word errors (English) and character errors
(Mandarin), and where the silences are. llama-server with Qwen3-ASR is to
listen on this computer's port 8082.

    python3 score.py <probe's OUT_DIR> ...
"""

import array
import base64
import json
import re
import sys
import urllib.request
import wave
from pathlib import Path

ASR = "http://127.0.0.1:8082"


def units(text, lang):
    text = text.lower()
    if lang == "zh":
        return [c for c in text if c.isalnum()]
    return re.findall(r"[a-z0-9]+(?:'[a-z0-9]+)*", text)


def errors(ref, hyp):
    row = list(range(len(hyp) + 1))
    for i, r in enumerate(ref, 1):
        last, row[0] = row[0], i
        for j, h in enumerate(hyp, 1):
            last, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, last + (r != h))
    return row[-1]


def hear(url, wav):
    body = {"temperature": 0, "max_tokens": 400, "messages": [{"role": "user", "content": [
        {"type": "input_audio", "input_audio": {"data": base64.b64encode(wav.read_bytes()).decode(), "format": "wav"}}]}]}
    request = urllib.request.Request(url + "/v1/chat/completions", json.dumps(body).encode(), {"content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=600) as r:
        answer = json.load(r)["choices"][0]["message"]["content"]
    return answer.split("<asr_text>")[-1].strip()


rows = {l.split("\t")[0]: l.rstrip("\n").split("\t") for l in open("in.tsv")}
for d in sys.argv[1:]:
    info = {j["id"]: j for j in map(json.loads, open(d + ".jsonl"))}
    tot = {}
    for i, r in rows.items():
        if i not in info: continue
        lang = r[1]; src = "".join(p.split("|", 1)[1] for p in r[2:])
        p = Path(d) / (i + ".wav")
        heard = hear(ASR, p)
        w = wave.open(str(p)); a = array.array("h", w.readframes(w.getnframes())); w.close()
        loud = [k for k in range(0, len(a) - 480, 480) if max(map(abs, a[k:k+480])) > 600]
        first = loud[0] / 24000 if loud else 0
        # longest silence inside the speech
        gap = max([(y - x) / 24000 - 0.02 for x, y in zip(loud, loud[1:])] or [0])
        ref = units(src, lang); t = tot.setdefault(lang, [0, 0, [], [], [], []])
        t[0] += min(errors(ref, units(heard, lang)), len(ref)); t[1] += len(ref)
        t[2].append(first); t[3].append(len(a) / 24000 - int(r[-1].split("|")[0]) / 1000); t[4].append(gap); t[5].append(len(a) / 24000)
    for lang, (e, n, f, end, gap, dur) in sorted(tot.items()):
        med = lambda v: sorted(v)[len(v) // 2]
        print(f"{d:12} {lang} n={len(f)} err={100*e/n:5.1f}% first={med(f):.2f}s after_last_word={med(end):.1f}s worst_gap_med={med(gap):.2f}s dur={sum(dur):.0f}s early={sum(info[i]['ended_early'] for i,r in rows.items() if r[1]==lang and i in info)} cut={sum(info[i]['cut'] for i,r in rows.items() if r[1]==lang and i in info)}")
