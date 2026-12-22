#!/usr/bin/env python3
"""Times the voice and asks Qwen3-ASR what it said, over the FLEURS sentences
fetch.py brought (docs/design/translator-voice.md, Measured). The human
recordings of the same sentences are scored too, as the best to hope for.

    python3 tests/translate/measure_tts.py <folder> --asr http://127.0.0.1:8082 \\
        --out <results> -- <out>/tts <talker.gguf> <mmproj.gguf> [options]

The ASR is llama-server with Qwen3-ASR on this computer. Error rates are word
errors for English and character errors for Mandarin, punctuation and case
left out. Numbers written as digits count as errors on both sides alike.
"""

import argparse
import base64
import json
import re
import statistics
import subprocess
import sys
import urllib.parse
import urllib.request
from pathlib import Path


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


def peak_mb(pid):
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith("VmHWM:"):
            return int(line.split()[1]) / 1024


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("folder", type=Path)
    p.add_argument("--asr", required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--limit", type=int, default=12)
    p.add_argument("voice", nargs="+")
    args = p.parse_args()
    if urllib.parse.urlparse(args.asr).hostname not in ("127.0.0.1", "localhost", "::1"):
        sys.exit("the recogniser must be on this computer")
    report = {}
    for lang, data in (("en", "en-zh"), ("zh", "zh-en")):
        items = [json.loads(line) for line in open(args.folder / f"{data}.jsonl", encoding="utf-8")][:args.limit]
        wavs = args.out / lang
        wavs.mkdir(parents=True, exist_ok=True)
        voice = subprocess.Popen(args.voice + ["--wav-dir", str(wavs)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        if json.loads(voice.stdout.readline() or "{}") != {"ready": True}:
            sys.exit("the voice did not start")
        rows = []
        for n, item in enumerate(items):
            voice.stdin.write(json.dumps({"lang": lang, "text": item["source"]}) + "\n")
            voice.stdin.flush()
            answer = json.loads(voice.stdout.readline())
            if "error" in answer:
                sys.exit(f"{item['id']}: {answer['error']}")
            ref = units(item["source"], lang)
            made, human = hear(args.asr, wavs / f"{n:04d}.wav"), hear(args.asr, args.folder / item["audio"])
            rows.append({**answer, "id": item["id"], "units": len(ref), "heard": made,
                         "errors": errors(ref, units(made, lang)), "human_errors": errors(ref, units(human, lang))})
            print(f"{item['id']}: first {answer['first_ms']:.0f} ms, {rows[-1]['errors']}/{len(ref)} errors: {made}", file=sys.stderr)
        memory = peak_mb(voice.pid)
        voice.stdin.close()
        voice.wait()
        total = sum(r["units"] for r in rows)
        report[lang] = {
            "sentences": len(rows),
            "median_first_ms": round(statistics.median(r["first_ms"] for r in rows)),
            "worst_first_ms": round(max(r["first_ms"] for r in rows)),
            "real_time_factor": round(sum(r["total_ms"] for r in rows) / sum(r["audio_ms"] for r in rows), 2),
            "median_stall_ms": round(statistics.median(r["stall_ms"] for r in rows)),
            "audio_s": round(sum(r["audio_ms"] for r in rows) / 1000, 1),
            "cut": sum(r["cut"] for r in rows),
            "error_rate": round(100 * sum(r["errors"] for r in rows) / total, 1),
            "human_error_rate": round(100 * sum(r["human_errors"] for r in rows) / total, 1),
            "peak_memory_mb": round(memory),
        }
        (args.out / f"{lang}.json").write_text(json.dumps(rows, ensure_ascii=False, indent=1))
    print(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
