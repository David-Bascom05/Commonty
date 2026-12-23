#!/usr/bin/env bash
# The voices' GGUF files, from the weights fetch.py brought:
#
#   python3 tests/translate/fetch.py <folder> --models tts,tts-own
#   tests/translate/convert_tts.sh <out>/llama-src <folder>
#
# <out>/llama-src is llama.cpp with our patches, as cmake leaves it
# (core/translate/native/CMakeLists.txt). Needs Python with llama.cpp's
# requirements/requirements-convert_hf_to_gguf.txt; PYTHON names it. With
# LLAMA_QUANTIZE naming that llama.cpp's llama-quantize, also the file to speak
# with: mmproj-<name>-Q4pred.gguf (shrink_predictor.py).
set -eu
llama=$1
models=$2/models
python=${PYTHON:-python3}
export HF_HUB_OFFLINE=1
for kind in CustomVoice Base; do
    name=Qwen3-TTS-12Hz-0.6B-$kind
    [ -d "$models/$name" ] || continue
    "$python" "$llama/convert_hf_to_gguf.py" "$models/$name" --outtype q8_0 --outfile "$models/$name-Q8_0.gguf"
    # the sound decoder in 8 bits to speak with; in 16 for decoder_check
    for bits in q8_0:Q8_0 f16:f16; do
        "$python" "$llama/convert_hf_to_gguf.py" "$models/$name" --mmproj --outtype "${bits%:*}" --outfile "$models/mmproj-$name-${bits#*:}.gguf"
    done
    if [ -n "${LLAMA_QUANTIZE:-}" ]; then
        PYTHONPATH="$llama/gguf-py" "$python" "$(dirname "$0")/shrink_predictor.py" "$models/mmproj-$name-f16.gguf" \
            "$models/mmproj-$name-Q8_0.gguf" "$models/mmproj-$name-Q4pred.gguf" --quantize "$LLAMA_QUANTIZE"
    fi
done
