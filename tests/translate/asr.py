#!/usr/bin/env python3
"""Holds the incremental recogniser (core/translate/native/asr.cpp) to a full
re-run: every step of every segment of the test set must give the same words
and language. Prints both sides' median step time and the error rates.

    python3 tests/translate/fetch.py <folder> --models asr
    python3 tests/translate/asr.py <folder> <asr binary> [--sentences 12]
        [--step-ms 500] [--server http://127.0.0.1:PORT] [--check]
        [--flags="--window 4 --left 4"]

A segment is at most 10 s, as the session cuts it (src/session.rs). --server
also asks llama-server for every step, the recogniser used until now. --check
reports how far the kept encoder rows are from llama.cpp's own. --flags are
given to the kept side only, to measure an approximation against the re-run.

Ends with 1 if any step's words differ.
"""

import argparse
import base64
import io
import json
import statistics
import subprocess
import sys
import time
import unicodedata
import urllib.request
import wave
from pathlib import Path

RATE = 16000
MOST = 10 * RATE


class Engine:
    def __init__(self, binary, models, *flags):
        args = [binary, models / "Qwen3-ASR-0.6B-Q8_0.gguf", models / "mmproj-Qwen3-ASR-0.6B-Q8_0.gguf", *flags]
        self.p = subprocess.Popen([str(a) for a in args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.times = []
        if json.loads(self.p.stdout.readline() or "{}").get("ready") is not True:
            sys.exit("the engine did not say it was ready")

    def ask(self, request):
        started = time.monotonic()
        self.p.stdin.write(json.dumps(request) + "\n")
        self.p.stdin.flush()
        line = self.p.stdout.readline()
        self.times.append((time.monotonic() - started) * 1000)
        if not line:
            sys.exit("the engine stopped")
        return json.loads(line)


def server(base, pcm):
    out = io.BytesIO()
    with wave.open(out, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(pcm)
    body = {"messages": [{"role": "user", "content": [{"type": "input_audio", "input_audio": {
        "data": base64.b64encode(out.getvalue()).decode(), "format": "wav"}}]}],
        "temperature": 0, "max_tokens": 32 + len(pcm) // 2 // 1600}
    request = urllib.request.Request(base + "/v1/chat/completions", json.dumps(body).encode(),
                                     {"content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=300) as r:
        answer = json.load(r)["choices"][0]["message"]["content"]
    head, mark, text = answer.partition("<asr_text>")
    if not mark:
        head, text = "", answer
    lang = {"language Chinese": "zh", "language English": "en"}.get(head.strip())
    return text.strip(), lang


def refusals(binary, models, threads):
    """A broken or hostile request gets an error, and the engine goes on."""
    e = Engine(binary, models, *threads)
    second = base64.b64encode(bytes(2 * RATE)).decode()
    ok = {"segment": 1, "from": 0, "pcm": second}
    bad = {
        "not JSON": "{",
        "no segment": {"from": 0, "pcm": ""},
        "a negative segment": {**ok, "segment": -1},
        "from past what is held": {**ok, "segment": 2, "from": 1},
        "from that is not a count": {**ok, "from": 1.5},
        "not base64": {**ok, "pcm": "!!!!"},
        "half a sample": {**ok, "pcm": "AAAA"},
        "more than a segment holds": {**ok, "pcm": base64.b64encode(bytes(2 * 31 * RATE)).decode()},
        "a line too long": "x" * (5 << 20),
    }
    for what, request in bad.items():
        e.p.stdin.write((request if isinstance(request, str) else json.dumps(request)) + "\n")
        e.p.stdin.flush()
        line = e.p.stdout.readline()
        if not line or "error" not in json.loads(line):
            sys.exit(f"not refused: {what}")
    if "text" not in e.ask(ok):
        sys.exit("the engine did not go on")
    # the last segment's audio is gone once the next one starts
    if "error" not in e.ask({"segment": 3, "from": RATE, "pcm": ""}):
        sys.exit("the last segment's audio was still held")
    e.p.stdin.close()
    if e.p.wait() != 0:
        sys.exit("the engine did not end cleanly")
    # audio replaced by less: nothing frozen from the old may be kept
    e = Engine(binary, models, "--ahead", "1", *threads)
    for start, seconds in ((0, 4), (0, 1)):
        answer = e.ask({"segment": 1, "from": start, "pcm": base64.b64encode(bytes(2 * seconds * RATE)).decode()})
        if "error" in answer:
            sys.exit(answer["error"])
    if answer["audio"] > 20:
        sys.exit("rows of replaced audio were still held")
    e.p.stdin.close()
    if e.p.wait() != 0:
        sys.exit("the engine did not end cleanly")


def units(text, lang):
    """Words for English, characters for Chinese; no punctuation or case."""
    kept = "".join(c for c in unicodedata.normalize("NFKC", text).lower()
                   if not unicodedata.category(c).startswith("P") or c == "'")
    return kept.split() if lang == "en" else [c for c in kept if not c.isspace()]


def errors(said, truth):
    row = list(range(len(truth) + 1))
    for i, a in enumerate(said, 1):
        diagonal, row[0] = row[0], i
        for j, b in enumerate(truth, 1):
            diagonal, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, diagonal + (a != b))
    return row[-1]


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("folder", type=Path)
    p.add_argument("binary", type=Path)
    p.add_argument("--sentences", type=int, default=12)
    p.add_argument("--step-ms", type=int, default=500)
    p.add_argument("--threads", type=int, default=4)
    p.add_argument("--server")
    p.add_argument("--check", action="store_true")
    p.add_argument("--flags", default="")
    p.add_argument("--out", type=Path)
    args = p.parse_args()
    step = args.step_ms * RATE // 1000
    threads = ["--threads", str(args.threads)]
    refusals(args.binary, args.folder / "models", threads)
    report, differ, segment = {}, [], 0
    for lang, pair in (("en", "en-zh"), ("zh", "zh-en")):
        # fresh engines for each language, each warmed by nothing but itself
        full = Engine(args.binary, args.folder / "models", "--plain", *threads)
        kept = Engine(args.binary, args.folder / "models", *(["--check"] if args.check else []), *args.flags.split(), *threads)
        asked = []  # the server's time for each step
        lines = (args.folder / f"{pair}.jsonl").read_text(encoding="utf-8").splitlines()[:args.sentences]
        wrong = {"full": 0, "kept": 0}
        total, drift, counts = 0, 0.0, {"checked": 0, "made": 0}
        for item in map(json.loads, lines):
            with wave.open(str(args.folder / item["audio"])) as w:
                pcm = w.readframes(w.getnframes())
            heard = {"full": "", "kept": ""}
            for start in range(0, len(pcm) // 2, MOST):
                part = pcm[2 * start:2 * (start + MOST)]
                segment += 1
                sent = 0
                while sent < len(part) // 2:
                    end = min(sent + step, len(part) // 2)
                    new = {"segment": segment, "from": sent, "pcm": base64.b64encode(part[2 * sent:2 * end]).decode()}
                    a, b = full.ask(new), kept.ask(new)
                    for answer in (a, b):
                        if "error" in answer:
                            sys.exit(answer["error"])
                    same = [(a["text"], a["lang"]) == (b["text"], b["lang"])]
                    if args.server:
                        began = time.monotonic()
                        text, spoken = server(args.server, part[:2 * end])
                        asked.append((time.monotonic() - began) * 1000)
                        # llama-server takes "language X" off what it answers
                        same.append(text == a["text"])
                    if not all(same):
                        differ.append({"id": item["id"], "samples": start + end, "full": a["text"], "kept": b["text"],
                                       "server_differs": bool(args.server) and not same[-1]})
                    drift = max(drift, b.get("drift", 0.0))
                    for k in counts:
                        counts[k] += b[k]
                    sent = end
                heard["full"] += " " + a["text"]
                heard["kept"] += " " + b["text"]
            truth = units(item["source"], lang)
            total += len(truth)
            for k in wrong:
                wrong[k] += errors(units(heard[k], lang), truth)
        report[lang] = {
            "sentences": len(lines), "steps": len(full.times),
            "full_median_ms": round(statistics.median(full.times)),
            "kept_median_ms": None if args.check else round(statistics.median(kept.times)),
            "kept_worst_ms": None if args.check else round(max(kept.times)),
            "full_error_percent": round(100 * wrong["full"] / total, 2),
            "kept_error_percent": round(100 * wrong["kept"] / total, 2),
            **({"server_median_ms": round(statistics.median(asked))} if asked else {}),
            **counts, **({"drift": drift} if args.check else {}),
        }
        for e in (full, kept):
            e.p.stdin.close()
            e.p.wait()
    report["steps_that_differ"] = differ
    text = json.dumps(report, ensure_ascii=False, indent=1)
    print(text)
    if args.out:
        args.out.write_text(text, encoding="utf-8")
    sys.exit(1 if differ else 0)


if __name__ == "__main__":
    main()
