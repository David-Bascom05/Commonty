#!/usr/bin/env python3
"""Fetches what the translator benchmark needs (docs/design/translator.md,
Benchmark): the EN<->ZH test set and the candidate models, each at a fixed
Hugging Face commit, into a folder outside the repository.

Test set: Google FLEURS (CC-BY-4.0), dev split, en_us and cmn_hans_cn. The
two share sentence ids, so each pair is a source recording with a human
reference in the other language. Nothing from it is committed.

    python3 tests/translate/fetch.py <folder> [--sentences 40] [--models mt,asr,tts,tts-own]
"""

import argparse
import array
import csv
import hashlib
import io
import json
import struct
import sys
import tarfile
import urllib.request
import wave
from pathlib import Path

HF = "https://huggingface.co"
FLEURS = ("datasets/google/fleurs", "70bb2e84b976b7e960aa89f1c648e09c59f894dd")
LANGS = {"en": "en_us", "zh": "cmn_hans_cn"}
# The voices' weights, converted to GGUF by tests/translate/convert_tts.sh
TTS_FILES = ["config.json", "generation_config.json", "merges.txt", "model.safetensors", "preprocessor_config.json",
             "tokenizer_config.json", "vocab.json", "speech_tokenizer/config.json",
             "speech_tokenizer/model.safetensors", "speech_tokenizer/preprocessor_config.json"]
# group: (repository, commit, files). Licences: all Apache-2.0.
MODELS = {
    "mt": ("tencent/Hy-MT2-1.8B-GGUF", "6c541cd9ceb0f6ae60efb2c29fb597a498203db1",
           ["Hy-MT2-1.8B-Q4_K_M.gguf"]),
    "asr": ("ggml-org/Qwen3-ASR-0.6B-GGUF", "b98bf4381df3b400b929dcaff0dc83b6dafe221b",
            ["Qwen3-ASR-0.6B-Q8_0.gguf", "mmproj-Qwen3-ASR-0.6B-Q8_0.gguf"]),
    # the stock voices
    "tts": ("Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice", "85e237c12c027371202489a0ec509ded67b5e4b5", TTS_FILES),
    # the member's own voice, only if they turn it on
    "tts-own": ("Qwen/Qwen3-TTS-12Hz-0.6B-Base", "5d83992436eae1d760afd27aff78a71d676296fc", TTS_FILES),
}


def get(url):
    # a generic client name: nothing about who runs this
    return urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "translate-bench"}), timeout=120)


def lfs_hashes(repo, commit, folder=""):
    tree = f"{repo if repo.startswith('datasets/') else 'models/' + repo}/tree/{commit}/{folder}"
    with get(f"{HF}/api/{tree}?recursive=true") as r:
        return {e["path"]: e["lfs"]["oid"] for e in json.load(r) if "lfs" in e}


def download(url, path, sha256):
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        part = path.with_name(path.name + ".part")
        with get(url) as r, open(part, "wb") as out:
            while block := r.read(1 << 20):
                out.write(block)
        part.rename(path)
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        while block := f.read(1 << 20):
            digest.update(block)
    if sha256 and digest.hexdigest() != sha256:
        path.unlink()
        sys.exit(f"{path.name}: hash does not match the repository's record; removed")


def pcm16(data):
    """16-bit mono PCM and its rate from a WAV of 16-bit or 32-bit float samples."""
    if data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise ValueError("not a WAV file")
    at, fmt = 12, None
    while at + 8 <= len(data):
        kind, size = data[at:at + 4], struct.unpack_from("<I", data, at + 4)[0]
        body = data[at + 8:at + 8 + size]
        if kind == b"fmt ":
            tag, channels, rate = struct.unpack_from("<HHI", body)
            fmt = (tag, channels, rate, struct.unpack_from("<H", body, 14)[0])
        elif kind == b"data":
            tag, channels, rate, bits = fmt
            if channels != 1:
                raise ValueError("not mono")
            if (tag, bits) == (1, 16):
                return body, rate
            if (tag, bits) == (3, 32):
                floats = array.array("f", body)
                return array.array("h", (max(-32768, min(32767, round(x * 32767))) for x in floats)).tobytes(), rate
            raise ValueError(f"unsupported sample format {tag}/{bits}")
        at += 8 + size + (size & 1)
    raise ValueError("no samples")


def fleurs(folder, count):
    repo, commit = FLEURS
    rows, tars = {}, {}
    for lang, name in LANGS.items():
        tsv = folder / "fleurs" / f"{name}.dev.tsv"
        download(f"{HF}/{repo}/resolve/{commit}/data/{name}/dev.tsv", tsv, None)
        tar = folder / "fleurs" / f"{name}.dev.tar.gz"
        download(f"{HF}/{repo}/resolve/{commit}/data/{name}/audio/dev.tar.gz", tar,
                 lfs_hashes(repo, commit, f"data/{name}/audio").get(f"data/{name}/audio/dev.tar.gz"))
        tars[lang] = tar
        with open(tsv, encoding="utf-8") as f:
            by_id = {}
            for row in csv.reader(f, delimiter="\t", quoting=csv.QUOTE_NONE):
                by_id.setdefault(int(row[0]), (row[1], row[2]))  # first speaker of each sentence
            rows[lang] = by_id
    ids = sorted(set(rows["en"]) & set(rows["zh"]))[:count]
    wanted = {lang: {rows[lang][i][0]: i for i in ids} for lang in LANGS}
    audio = folder / "fleurs" / "wav"
    audio.mkdir(parents=True, exist_ok=True)
    for lang, tar in tars.items():
        with tarfile.open(tar) as t:
            for member in t:
                name = Path(member.name).name  # never a path from the archive
                if not member.isfile() or name not in wanted[lang]:
                    continue
                pcm, rate = pcm16(t.extractfile(member).read())
                with wave.open(str(audio / f"{lang}-{wanted[lang][name]}.wav"), "wb") as out:
                    out.setnchannels(1)
                    out.setsampwidth(2)
                    out.setframerate(rate)
                    out.writeframes(pcm)
    for src, tgt in (("en", "zh"), ("zh", "en")):
        with open(folder / f"{src}-{tgt}.jsonl", "w", encoding="utf-8") as out:
            for i in ids:
                record = {"id": f"{src}-{i}", "from": src, "to": tgt, "audio": f"fleurs/wav/{src}-{i}.wav",
                          "source": rows[src][i][1], "reference": rows[tgt][i][1]}
                out.write(json.dumps(record, ensure_ascii=False) + "\n")
    print(f"{len(ids)} sentence pairs in {folder}")


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("folder", type=Path)
    p.add_argument("--sentences", type=int, default=40)
    p.add_argument("--models", default="mt,asr", help="comma list of mt, asr, tts, tts-own; empty for none")
    args = p.parse_args()
    args.folder.mkdir(parents=True, exist_ok=True)
    fleurs(args.folder, args.sentences)
    for group in filter(None, args.models.split(",")):
        repo, commit, files = MODELS[group]
        hashes = lfs_hashes(repo, commit)
        # the voices share file names, so each has its own folder
        into = args.folder / "models" / (repo.split("/")[1] if files is TTS_FILES else "")
        for name in files:
            # small files have no recorded hash; the commit pins them
            download(f"{HF}/{repo}/resolve/{commit}/{name}", into / name, hashes.get(name))
            print(name)


if __name__ == "__main__":
    main()
