#!/usr/bin/env python3
"""SigLIP 2's two networks, written as the engine reads them (docs/design/photos.md, Search by what is in a photo).

  convert.py <folder> <out>   <folder>: model.safetensors and tokenizer.model as Google published them
                              (the commit is in core/looks/src/models.rs); writes <out>/pictures.gguf and <out>/words.gguf

The same files give the same bytes, so a release's files can be made again by anyone and compared by hash. Needs numpy and
nothing else. The files are GGUF, which holds numbers and texts and no code.
"""
import json
import struct
import sys
from pathlib import Path

import numpy as np

F32, Q8, I8 = 0, 8, 24
ALIGN = 32


def safetensors(path):
    with open(path, "rb") as f:
        head = json.loads(f.read(struct.unpack("<Q", f.read(8))[0]))
        start = f.tell()
    raw = np.memmap(path, np.uint8, "r", start)
    kinds = {"F32": np.float32, "F16": np.float16}
    return {n: raw[slice(*t["data_offsets"])].view(kinds[t["dtype"]]).reshape(t["shape"]) for n, t in head.items() if n != "__metadata__"}


def eight(x):
    """Eight bits a weight: each 32 with the scale they share (ggml's Q8_0)"""
    rows = np.asarray(x, np.float32).reshape(-1, 32)
    scale = np.abs(rows).max(axis=1, keepdims=True) / 127
    inverse = np.divide(1, scale, out=np.zeros_like(scale), where=scale > 0)
    whole = rows * inverse
    # as C's roundf: a half away from zero
    whole = np.trunc(whole + np.copysign(0.5, whole)).astype(np.int8)
    return np.concatenate([scale.astype("<f2").view(np.uint8).reshape(-1, 2), whole.view(np.uint8)], axis=1).tobytes()


def text(s):
    b = s.encode()
    return struct.pack("<Q", len(b)) + b


def write(path, said, tensors):
    """GGUF 3: what is said of the model, each tensor's name, shape, kind and place, then the numbers"""
    out = [b"GGUF" + struct.pack("<IQQ", 3, len(tensors), len(said))]
    for k, v in said.items():
        out.append(text(k) + (struct.pack("<I", 8) + text(v) if isinstance(v, str) else struct.pack("<II", 4, v)))
    at, bodies = 0, []
    for name, (shape, kind, body) in tensors.items():
        out.append(text(name) + struct.pack(f"<I{len(shape)}QIQ", len(shape), *reversed(shape), kind, at))
        body += bytes(-len(body) % ALIGN)
        bodies.append(body)
        at += len(body)
    head = b"".join(out)
    Path(path).write_bytes(head + bytes(-len(head) % ALIGN) + b"".join(bodies))


def plain(x):
    x = np.asarray(x, np.float32)
    return x.shape, F32, x.tobytes()


def small(x):
    return x.shape, Q8, eight(x)


def layers(t, side, to):
    """The encoder both networks have; the numbers of layers"""
    n = 0
    while f"{side}.encoder.layers.{n}.layer_norm1.weight" in t:
        was, now = f"{side}.encoder.layers.{n}.", f"{n}."
        for a, b in {"layer_norm1": "norm1", "layer_norm2": "norm2"}.items():
            for k in ("weight", "bias"):
                to[now + b + "." + k] = plain(t[was + a + "." + k])
        for a, b in {"self_attn.q_proj": "q", "self_attn.k_proj": "k", "self_attn.v_proj": "v", "self_attn.out_proj": "out", "mlp.fc1": "up", "mlp.fc2": "down"}.items():
            to[now + b + ".weight"] = small(t[was + a + ".weight"])
            to[now + b + ".bias"] = plain(t[was + a + ".bias"])
        n += 1
    return n


def pictures(t):
    v = "vision_model"
    to = {}
    n = layers(t, v, to)
    patch = np.asarray(t[f"{v}.embeddings.patch_embedding.weight"], np.float32)
    wide, _, side, _ = patch.shape
    to["patch.weight"] = plain(patch.reshape(wide, -1))
    to["patch.bias"] = plain(t[f"{v}.embeddings.patch_embedding.bias"])
    to["places"] = plain(t[f"{v}.embeddings.position_embedding.weight"])
    for k in ("weight", "bias"):
        to[f"norm.{k}"] = plain(t[f"{v}.post_layernorm.{k}"])
        to[f"head.norm.{k}"] = plain(t[f"{v}.head.layernorm.{k}"])
        # three in one: who asks, what answers, and with what
        for name, part in zip("qkv", np.split(np.asarray(t[f"{v}.head.attention.in_proj_{k}"]), 3)):
            to[f"head.{name}.{k}"] = (small if k == "weight" else plain)(part)
        for a, b in {"attention.out_proj": "out", "mlp.fc1": "up", "mlp.fc2": "down"}.items():
            to[f"head.{b}.{k}"] = (small if k == "weight" else plain)(t[f"{v}.head.{a}.{k}"])
    to["head.probe"] = plain(np.asarray(t[f"{v}.head.probe"]).reshape(1, -1))
    return {"general.architecture": "commonty-looks", "looks.part": "pictures", "looks.layers": n, "looks.heads": wide // 64, "looks.wide": wide, "looks.long": to["places"][0][0], "looks.patch": side}, to


def pieces(path):
    """The word pieces of a sentencepiece file, in their order: a byte of their kind, two of their length, and the piece.
    Only what is used of its format (protobuf) is read: field 1 is a piece; in it 1 is its text, 2 its score and 3 its kind"""
    def fields(b):
        at = 0
        def number():
            nonlocal at
            n = shift = 0
            while True:
                n |= (b[at] & 127) << shift
                shift += 7
                at += 1
                if b[at - 1] < 128:
                    return n
        while at < len(b):
            tag = number()
            if tag & 7 == 0:
                yield tag >> 3, number()
            elif tag & 7 == 2:
                n = number()
                at += n
                yield tag >> 3, b[at - n:at]
            else:
                n = {1: 8, 5: 4}[tag & 7]
                at += n
                yield tag >> 3, b[at - n:at]
    out, before = [], float("inf")
    for field, body in fields(Path(path).read_bytes()):
        if field != 1:
            continue
        p = dict(fields(body))
        kind, score = p.get(3, 1), struct.unpack("<f", p[2])[0] if 2 in p else 0.0
        if kind == 1:
            # the reader takes an earlier piece for the better one
            assert score < before, "the pieces are not in the order of their scores"
            before = score
        out.append(struct.pack("<BH", kind, len(p[1])) + p[1])
    return len(out), b"".join(out)


def words(t, folder):
    v = "text_model"
    to = {}
    n = layers(t, v, to)
    for k in ("weight", "bias"):
        to[f"norm.{k}"] = plain(t[f"{v}.final_layer_norm.{k}"])
        to[f"head.{k}"] = (small if k == "weight" else plain)(t[f"{v}.head.{k}"])
    places = t[f"{v}.embeddings.position_embedding.weight"]
    to["places"] = plain(places)
    count, body = pieces(folder / "tokenizer.model")
    rows = t[f"{v}.embeddings.token_embedding.weight"]
    assert count == rows.shape[0], "as many pieces as the network knows"
    to["pieces"] = ((len(body),), I8, body)
    # last, as it is most of the file and only the rows asked for are read
    to["rows"] = small(rows)
    wide = rows.shape[1]
    return {"general.architecture": "commonty-looks", "looks.part": "words", "looks.layers": n, "looks.heads": wide // 64, "looks.wide": wide, "looks.long": places.shape[0]}, to


def main():
    folder, out = Path(sys.argv[1]), Path(sys.argv[2])
    t = safetensors(folder / "model.safetensors")
    out.mkdir(parents=True, exist_ok=True)
    write(out / "pictures.gguf", *pictures(t))
    write(out / "words.gguf", *words(t, folder))


if __name__ == "__main__":
    main()
