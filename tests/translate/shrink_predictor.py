#!/usr/bin/env python3
"""The sound decoder's file with the code predictor's layers in Q4_K, the rest
as it was. llama.cpp's Q4_K keeps the more sensitive matrices in 6 bits and the
others in 4. On a CPU the predictor is bound by memory, so this is faster. Q4_0
is not offered: it was misheard far more in Mandarin.

    python3 tests/translate/shrink_predictor.py <mmproj-f16.gguf> <mmproj-Q8_0.gguf> <out.gguf> \\
        --quantize <llama-quantize>

llama-quantize changes every matrix or none, so the f16 file is quantized
whole and only the predictor's matrices are taken from it. Needs the gguf
package from llama.cpp's gguf-py (PYTHONPATH).
"""

import argparse
import re
import subprocess
import tempfile
from pathlib import Path

import gguf

PREDICTOR = re.compile(r"a\.gen\.code\.blk\..*\.(attn|ffn)_.*\.weight")
WHOLE = ("F32", "F16", "BF16", "I32")


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("f16", type=Path)
    p.add_argument("q8", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--quantize", required=True)
    args = p.parse_args()
    with tempfile.TemporaryDirectory(dir=args.out.resolve().parent) as folder:
        donor = Path(folder) / "q4.gguf"
        subprocess.run([args.quantize, str(args.f16), str(donor), "q4_k"], check=True, capture_output=True)
        base, small = gguf.GGUFReader(args.q8), gguf.GGUFReader(donor)
        take = {t.name: t for t in small.tensors if PREDICTOR.fullmatch(t.name) and len(t.shape) == 2}
        if not take or any(s.tensor_type.name not in ("Q4_K", "Q6_K") for s in take.values()):
            raise SystemExit("no predictor matrices in Q4_K: is this a Qwen3-TTS mmproj?")
        out = gguf.GGUFWriter(args.out, base.fields["general.architecture"].contents())
        for field in base.fields.values():
            if field.name.startswith("GGUF.") or field.name == "general.architecture":
                continue
            kind = field.types[0]
            item = [field.types[-1]] if kind == gguf.GGUFValueType.ARRAY else []
            out.add_key_value(field.name, field.contents(), kind, *item)
        for t in base.tensors:
            s = take.get(t.name, t)
            packed = s.tensor_type.name not in WHOLE
            out.add_tensor(t.name, s.data, raw_shape=s.data.shape if packed else None, raw_dtype=s.tensor_type)
        out.write_header_to_file()
        out.write_kv_data_to_file()
        out.write_tensors_to_file()
        out.close()
        del base, small, take
    print(f"{args.out}: the predictor's matrices in Q4_K")


if __name__ == "__main__":
    main()
