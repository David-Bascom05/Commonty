#!/usr/bin/env python3
"""The probe's input from FLEURS sentences: <folder>/en-zh.jsonl and
zh-en.jsonl (their "id" and "source"), the first 12 of each, released in pieces
every 480 ms as the translator would: one and two words in turn, or two
characters.

    python3 make_in.py <folder> > in.tsv
"""
import json, sys
S = sys.argv[1]
def pieces(text, lang):
    if lang == "en":
        w = text.split(" "); out = []; i = 0; n = 1
        while i < len(w):
            out.append(("" if i == 0 else " ") + " ".join(w[i:i+n])); i += n; n = 3 - n
        return out
    return [text[i:i+2] for i in range(0, len(text), 2)]
for lang, data in (("en", "en-zh"), ("zh", "zh-en")):
    for line in list(open(f"{S}/{data}.jsonl"))[:12]:
        x = json.loads(line)
        print("\t".join([x["id"], lang] + [f"{i*480}|{p}" for i, p in enumerate(pieces(x["source"], lang))]))
