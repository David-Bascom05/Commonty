# Handoff: the translator's voice (2026-12-25)

**For:** speaking Live Translate's translation while it is still being made, instead of waiting for the end of a sentence. Goal: a translated word heard 1 to 2 s after it was spoken (the text takes about 1.4 s). English and Mandarin.

**David's wishes:** stream the audio as the text comes out. Version 1 ships with the phone's own offline voice; ours comes after. No new weights, libraries or training data without him. The member's own voice: off by default, made only from a recording made in the app, never leaving their devices, deleted with one button.

## Branches and pull requests
| PR | Branch | Head | Base | State |
| --- | --- | --- | --- | --- |
| #817 | `translate-voice` | `8dc28d95f` | `translate-app` (#606) | draft: a prototype, nothing in the app uses it |
| #412, #442, #463 | `claude/commonty-translator-voice-*-p1z1v7` | `a2bd8df30`, `27f8ee0dc`, `3582acc15` | | closed; their commits are in `translator-phone` |

#817 lands only after #606 (which carries the engine it uses; #606 is not mine and conflicted with `main` when last checked), and only if David wants it.

## Done and tested
- `docs/design/translator-voice-live.md` (on `translate-voice`): the measurements and the answer. Read it first.
- Qwen3-TTS-0.6B fed word by word (llama.cpp patch), a `Voice` trait and `Mouth` (`core/translate/src/voice.rs`), `native/voice/speak.cpp`, `examples/speak_live.rs`.
- At `8dc28d95f`: `cargo test -p commonty-translate --features stand-in` (40 pass), clippy `-D warnings`, `.github/api.py --check`, `tests/translate/voice/check.py` with the real model, gitleaks. `decoder_check` passed before the rebase; its sources did not change.
- Six samples were sent to David in the old session. They are not in the repository; `speak_live` writes them again.
- **Not tested:** nothing on a phone, no Nix checks, no security review, nobody is known to have listened.

## The answer so far
It works, but cannot run on a Pixel 9: 2.2 to 2.7 times real time on four cores of a cloud computer (1.2 on an earlier one), 2.7 GB of memory where about 1 GB is free. Keep the phone's voice.

## Unfinished
Nothing is half done. A shipped voice would need a library instead of a program, and the own-voice code (`core/translate/native/tts.cpp`, design `docs/design/translator-voice.md`, both on `translator-phone`).

## Traps and what did not work
- While waiting for a word: feeding the model's "no text" token gives noise (96% errors); stopping until the word comes gives a stop every few frames. What works: speak to an end, then rewind the talker and replay when more text comes.
- Text that is all there should use the whole-phrase mode: the open mode speaks longer.
- Mandarin cut off without a mark makes the model babble to its length limit; `Mouth` adds one.
- Small 4-bit formats: Q4_0 for the code predictor triples Mandarin errors; Q4_K is fine.
- Speeds differ by twice between cloud computers: compare only runs made side by side.

## Build and test
llama.cpp is the copy inside llama-cpp-python 0.3.38's source package. Models: `tests/translate/fetch.py`, `convert_tts.sh`, `shrink_predictor.py` on `translator-phone`.

    cmake -S core/translate/native/voice -B OUT -DLLAMA=LLAMA_CPP -DCMAKE_BUILD_TYPE=Release && make -C OUT -j4
    OUT/decoder_check TALKER.gguf MMPROJ-f16.gguf
    python3 tests/translate/voice/check.py OUT/speak TALKER.gguf MMPROJ.gguf
    cargo run --release -p commonty-translate --example speak_live -- SAMPLES OUT/speak TALKER.gguf MMPROJ.gguf

## Waiting for David
1. Keep the word-by-word prototype (#817), or close it.
2. Whether a smaller voice may be fetched and measured. First choice: Kokoro-82M v1.1-zh (Apache-2.0, 127 MB in 8 bits), with a text-to-sounds step (misaki, MIT; not espeak-ng, GPL-3). It speaks phrases, not one running utterance. Unmeasured.
