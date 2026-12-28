#!/usr/bin/env bash
# By hand: a tuned adapter's acceptance on the laptop (tests/monty/tuning)
# Merge a LoRA adapter into its base and make the GGUFs.
#   merge_convert.sh BASE ADAPTER_DIR OUT_DIR LLAMA_CPP_DIR
set -euo pipefail
base=${1:?base model}
adapter=${2:?adapter dir}
out=${3:?output dir}
llama=${4:?llama.cpp checkout}
mkdir -p "$out"
python3 - "$base" "$adapter" "$out/merged" <<'PY'
import sys
import torch
from peft import PeftModel
from transformers import AutoModelForCausalLM, AutoTokenizer
base, adapter, out = sys.argv[1:4]
m = AutoModelForCausalLM.from_pretrained(base, torch_dtype=torch.bfloat16)
m = PeftModel.from_pretrained(m, adapter).merge_and_unload()
m.save_pretrained(out)
AutoTokenizer.from_pretrained(base).save_pretrained(out)
PY
python3 "$llama/convert_hf_to_gguf.py" "$out/merged" --outfile "$out/model-f16.gguf" --outtype f16
for q in Q4_K_M Q8_0; do
  "$llama/build/bin/llama-quantize" "$out/model-f16.gguf" "$out/model-$q.gguf" "$q"
done
sha256sum "$out"/model-*.gguf | tee "$out/SHA256SUMS"
