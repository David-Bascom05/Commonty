#!/bin/sh
# Dictation's speech recognition on this computer's graphics card: one command.
#
#   sh tests/dictation-gpu.sh
#
# It builds the engine with the Vulkan backend (needs Nix only for glslc and Vulkan's headers: nothing is installed),
# downloads Qwen3-ASR (1.0 GB, once, checked against its hash) into target/tmp, and prints
#   - the devices the engine found and the one it uses (the strongest by memory of its own, never just the first),
#   - the 11 s recording recognised on the card: the load (the card's programs are made then), the first answer, the second,
#   - the same on the processor, for the comparison,
# and fails if the card's words are not the processor's. No GitHub, no network but the one download.
set -e
cd "$(dirname "$0")/.."
paths=$(nix build --no-link --print-out-paths nixpkgs#vulkan-headers nixpkgs#vulkan-loader.dev nixpkgs#spirv-headers nixpkgs#shaderc.bin nixpkgs#cmake)
prefix=""; bin=""
for p in $paths; do prefix="$prefix:$p"; bin="$bin:$p/bin"; done
export CMAKE_PREFIX_PATH="${prefix#:}"
export PATH="${bin#:}:$PATH"
export COMMONTY_TEST_GPU=1
# the system's Vulkan loader and card drivers where there are some; Nix's loader otherwise
if ! ldconfig -p 2>/dev/null | grep -q 'libvulkan.so.1'; then
  export LD_LIBRARY_PATH="$(nix build --no-link --print-out-paths nixpkgs#vulkan-loader | head -1)/lib:${LD_LIBRARY_PATH:-}"
fi
echo "== devices"
cargo test -p commonty-ai-engine --test asr -- --ignored --nocapture gpu_report 2>&1 | grep -v '^running\|^test \|^$\|Finished\|Compiling\|Running'
echo "== on the card, then on the processor"
cargo test -p commonty-ai-engine --test asr -- --ignored --nocapture --test-threads=1 on_the_graphics_device the_11_second 2>&1 | grep -E 'loaded|the 11 s|^Vulkan|used\]|test |panicked'
