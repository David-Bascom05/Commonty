#!/usr/bin/env python3
# By hand: a GPU and a teacher model
"""Ask a large teacher model (a llama-server on 127.0.0.1) for phrasings of
what members say, one batch per registry entry, and write them as cases for
`monty-gen from-cases`. The teacher is shown only the entry's id, title and
description, never a member's data. Labels that do not resolve against the
registry are dropped by from-cases. A person reads the sample before training.
"""
import argparse
import json
import random
import sys
import urllib.request

PROMPT = """You write short messages a person might type to their assistant in an app.
The assistant can do one thing: {what}.
Write {n} different messages that ask for exactly that, as real people write: some with typos, some fragments,
some polite, some in German, French or Spanish. One message per line, nothing else.
Thing: {title}
Description: {description}
"""


def complete(url, prompt, n_predict=400):
    if not (url.startswith("http://127.0.0.1") or url.startswith("http://localhost")):
        sys.exit("the teacher must run on this machine (127.0.0.1)")
    body = json.dumps({"prompt": prompt, "temperature": 0.9, "n_predict": n_predict, "stream": False}).encode()
    req = urllib.request.Request(url.rstrip("/") + "/completion", data=body, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=600) as r:
        return json.loads(r.read())["content"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--teacher", required=True)
    ap.add_argument("--registry", default="fixtures/files+git+settings@v3.json")
    ap.add_argument("--per-entry", type=int, default=12)
    ap.add_argument("--out", required=True)
    ap.add_argument("--sample", type=int, default=100, help="lines to write to check.txt for a person to read")
    ap.add_argument("--seed", type=int, default=1)
    a = ap.parse_args()
    random.seed(a.seed)
    reg = json.load(open(a.registry))
    name = "fixture:" + reg["name"]
    cases = []
    jobs = []
    for p in reg["places"]:
        if not any(x["type"] == "item" for x in p.get("params", [])):
            jobs.append(("go to the screen " + p["title"], p, {"k": "go", "p": p["id"]}, "navigation"))
    for r in reg["routines"]:
        jobs.append(("walk the person through " + r["title"], r, {"k": "run", "r": r["id"]}, "routine"))
    for title, entry, expect, tag in jobs:
        text = complete(a.teacher, PROMPT.format(what=title, n=a.per_entry, title=entry["title"], description=entry["description"]))
        for line in [l.strip(" -*\t0123456789.") for l in text.splitlines()]:
            if 3 <= len(line) <= 160:
                cases.append(
                    {
                        "id": "teacher-%06d" % (len(cases) + 1),
                        "registry": name,
                        "state": "screen:home",
                        "message": line,
                        "expect": expect,
                        "tags": [tag, "teacher"],
                    }
                )
    with open(a.out, "w") as f:
        for c in cases:
            f.write(json.dumps(c, ensure_ascii=False) + "\n")
    with open("check.txt", "w") as f:
        for c in random.sample(cases, min(a.sample, len(cases))):
            f.write(f"{c['message']}\t-> {json.dumps(c['expect'])}\n")
    print(f"{len(cases)} labelled phrasings in {a.out}; read check.txt before training on them")


if __name__ == "__main__":
    main()
