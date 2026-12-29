#!/usr/bin/env bash
# Dictation's speed on this computer, on the processor alone: from the last spoken word to the text, for 5, 15 and 30 s of
# speech. No microphone and no graphics card are used; the sound is LibriSpeech's (CC BY 4.0), fetched, never kept here.
#   core/voice/run/tests/speed.sh           from anywhere in the repository; needs Nix
#   COMMONTY_SPEED_MODEL=small              the first, small speech model instead of the large one
#   COMMONTY_SOUND=clean,quiet,fan,voices   how it sounds (speed.rs, `Sound`); each takes the time again
# The first run builds the engine and fetches 1 GB of models into ~/.cache/commonty-speed; the measuring itself ends after five
# minutes at the latest (COMMONTY_SPEED_SECONDS), whatever it has by then.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
if [ -z "${COMMONTY_SPEED_TOOLS:-}" ]; then
  COMMONTY_SPEED_TOOLS=1 exec nix --extra-experimental-features "nix-command flakes" develop --impure --expr '
    let pkgs = (builtins.getFlake (toString ./.)).inputs.nixpkgs.legacyPackages.${builtins.currentSystem};
    in pkgs.mkShell { packages = with pkgs; [ cargo rustc cmake pkg-config alsa-lib curl (python3.withPackages (p: [ p.pyarrow p.soundfile ])) ]; }
  ' -c "$PWD/core/voice/run/tests/speed.sh"
fi
dir="${XDG_CACHE_HOME:-$HOME/.cache}/commonty-speed"
mkdir -p "$dir/models" "$dir/speech"
fetch() { # <address> <sha256> <file>
  [ -f "$3" ] && return
  curl -fsSL --retry 3 -C - -o "$3.part" "$1"
  echo "$2  $3.part" | sha256sum -c --quiet
  mv "$3.part" "$3"
}
hub=https://huggingface.co
model=$hub/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b
ears=05c9e10cecb37f6fc0cac0e786195dba82f12c15021f0b8a09473dbf3b6f090d
audio=3b5e371a03e7d14bc1b5a66f38ff3c5eec3a99b3f96deb72b3814da9adafb16d
if [ "${COMMONTY_SPEED_MODEL:-}" = small ]; then
  models="$dir/small"
  small=ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb
  mkdir -p "$models"
  fetch "$hub/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin" $small "$models/$small"
  voice=29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf
  fetch "$hub/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v5.1.2.bin" $voice "$models/$voice"
else
  models="$dir/models"
  fetch "$model/Qwen3-ASR-0.6B-Q8_0.gguf" $ears "$models/$ears"
  fetch "$model/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf" $audio "$models/$audio"
fi
fetch "$hub/datasets/hf-internal-testing/librispeech_asr_dummy/resolve/5be91486e11a2d616f4ec5db8d3fd248585ac07a/clean/validation-00000-of-00001.parquet" 4e69a06fa5edc90921e5e7e39a7084881f8b3ed9c805c574f4f39c6fde27c603 "$dir/speech.parquet"
python3 core/voice/run/tests/speed_speech.py "$dir/speech.parquet" "$dir/speech"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$dir/target}"
cargo test --locked -p commonty-voice-run --test speed --no-run

echo
grep -m1 "model name" /proc/cpuinfo || true
echo "threads: $(nproc), load before: $(cut -d' ' -f1-3 /proc/loadavg)"
for p in /sys/class/power_supply/*/online; do [ -f "$p" ] && echo "plugged in ($(basename "$(dirname "$p")")): $(cat "$p")"; done
cat /sys/firmware/acpi/platform_profile 2>/dev/null | sed 's/^/power profile: /' || true
code=0
COMMONTY_ENGINE_CPU=1 COMMONTY_FIRST_USE_DIR="$models" COMMONTY_WAV_DIR="$dir/speech" \
  timeout -k 5 "${COMMONTY_SPEED_SECONDS:-300}" cargo test --locked -q -p commonty-voice-run --test speed -- --ignored --nocapture 2>/dev/null \
  | tee "$dir/last.txt" | grep -E "^(LOADED|RESULT|SUMMARY)" || code=$?
[ "$code" = 0 ] || echo "stopped before its end ($code): what is above is what was measured; all of it is in $dir/last.txt"
exit "$code"
