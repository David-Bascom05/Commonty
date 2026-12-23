# Live translator

Status: designed 2026-12-22 from David's decisions of that day. The engine
and its benchmark exist (Built and not yet, at the end); nothing has run on
a phone, and there is no screen.

Two people talk in person, each in their own language. You hear them in
yours while they are still talking; they hear you in theirs. It runs on the
phone.

## David's decisions (2026-12-22)

- In-person conversation first. Calls later: Android does not give other
  apps a call's audio.
- You hear them translated. They hear you translated from the phone's
  speaker, in a stock voice. Your own voice only if you turn it on: made on
  the device from a recording you choose to make, never leaving your
  devices.
- A listen-only mode.
- On the phone, near real time and simultaneous: translation starts about
  0.5 to 1 s after speech does and flows beside it. A box is only an
  optional helper. The phone is a Pixel 9 (Tensor G4); Android first.
- What you get is a translated voice in your earbuds, text on the screen, or
  both.
- Step 1 English and Mandarin (Simplified and Traditional text), made fast
  enough on a phone. Step 2 the ten largest languages. Step 3 all of them.
- It lives inside Dictation (dictation.md); the engine is its own crate.
- The phone's own chips decide: models and runtimes are chosen by what runs
  fastest on the Pixel 9. Until one session with the phone, the choice rests
  on quality, waiting built into each method, compute, Linux CPU timings and
  published Pixel figures.
- Speed and quality come before using things as they come: own kernels,
  assembly, shaders, retrained or distilled models are all allowed. New
  third-party libraries still go to David first.

## Recommendation

A cascade: streaming recognition, simultaneous translation that never takes
a word back, and a voice.

| Part | First choice | Fallback |
| --- | --- | --- |
| Recognition | Qwen3-ASR-0.6B (approved for Dictation), changed to work incrementally | The phone's own on-device recogniser (`SpeechRecognizer`), which streams and needs no library of ours |
| Translation | Hy-MT2-1.8B, 4-bit, with checked drafts (Decoding) | A distilled model of about 0.6B parameters |
| Stock voice | Android's `TextToSpeech` | Qwen3-TTS-0.6B through llama.cpp |
| Your own voice | Qwen3-TTS-0.6B, which clones from a recording | Stock voice only |

**The target is not met yet.** On this development CPU the first translated
words come 2.4 to 2.5 s after speech starts, and 1.5 to 1.6 s with perfect
recognition. Recognising and translating together only just keep up with the
speaker. Stock software is not expected to do better on the phone (Predicted
on the phone). What closes the gap is in Custom work.

## The two ways to build it

### Cascade

| Model | Job | Size | Licence | For and against |
| --- | --- | --- | --- | --- |
| Qwen3-ASR-0.6B | recognition | 805 MB (Q8) | Apache-2.0 | 10.4% character errors on Mandarin, 4.0% word errors on English (dictation.md). Not streaming: the segment is heard again at each step |
| Nemotron 3.5 ASR streaming 0.6B | recognition | 742 MB (Q8) | OpenMDW-1.1 | Truly streaming, 80 ms to 1.12 s chunks; about 20% character errors on Mandarin by its card. Needs NeMo-Speech.cpp (a new library) or our own port |
| VoxNexus-ASR 24M and 28M | recognition | tens of MB | non-commercial | Very fast on phones. Ruled out by its licence |
| Voxtral Realtime 4B | recognition | 4B parameters | Apache-2.0 (secondary source) | Streaming in llama.cpp. Too large beside a translator on a phone |
| Hy-MT2-1.8B | translation | 1.01 GB (Q4_K, all weights) | Apache-2.0, read in the repository | Best small translator found that everyone may use. Its 2-bit (601 MB) and 1.25-bit (462 MB) files do not load in llama.cpp as it is |
| HY-MT1.5-1.8B | translation | as above | excludes the EU, UK and South Korea | Ruled out by its licence |
| TranslateGemma 4B | translation | 4B parameters | Gemma terms | More than twice the compute for each word |
| Qwen3-TTS-0.6B | voice, cloning | 0.6B parameters | Apache-2.0 | Runs in llama.cpp; no phone timing found |
| Kokoro 82M | voice | 82M parameters | to be checked | Small; needs its own text-to-sound step for each language |

Android's own services, for comparison: `SpeechRecognizer` can prefer
on-device recognition and takes a file as input from API 33, which is how
the benchmark can time it. ML Kit's Gemini Nano recogniser does not list the
Pixel 9. ML Kit translation has only one `zh` and is a new, closed library.

### Speech to speech in one model

| Model | Chinese | Why not now |
| --- | --- | --- |
| Hibiki-Zero 3B (Kyutai) | no: French, Spanish, Portuguese and German into English | Would have to be trained for Chinese |
| SeamlessStreaming (Meta) | yes | Non-commercial licence (CC-BY-NC); about 2 s behind |
| LIVoice-Simul 0.6B and 4B (Tencent) | yes, both ways | First sound in 1.33 s and 1.38 s, on a server GPU. The licence says it is not for use in the EU; only the 4B weights were found |

One model is the better shape in the long run: one pass, no waiting between
parts, and it keeps the speaker's voice. LIVoice-Simul 0.6B's figures show a
model of a size a phone can hold can do it. None may be shipped everywhere
today, so this is a model to train (Custom work, 5), not one to take.

## How the engine works

`core/translate` (`commonty-translate`):

```
 microphone ─► segment ─► recogniser ─► translator ─► what is safe to say ─► screen
               (audio)                  (engines)     (policy)             ├► earbuds
                                                                          └► phone speaker
```

- **Segments.** Speech starts and ends by loudness over the room's noise,
  which is followed as it changes. A 600 ms pause or 10 s ends a segment.
- **Steps.** Every 500 ms, or as soon as the last step is done, the segment
  so far is recognised and translated again.
- **What is safe to say.** Speech cannot be taken back, so committed words
  only grow, and each new translation is made to continue them. The default
  policy, `agree`, commits what two translations in a row agree on.
- **Whose turn.** The language heard says who spoke: theirs goes to your
  ears, yours to the speaker. Listen-only ignores your language and never
  uses the speaker.
- **Our own voice.** While the speaker talks, the microphone is not listened
  to, so a translation is not translated back.
- **Simplified and Traditional.** The translator writes Simplified;
  Traditional is Dictation's character table (dictation.md, Languages),
  applied to what is shown. Speech is the same.

### Decoding

The first profile showed almost all translation time going into making new
tokens one at a time (about 60 ms each here), while checking tokens in a
batch is several times cheaper. While someone talks, each translation is
nearly the one before. So the one before is given to the model as a draft
and checked in one batch (`native/mt.cpp`).

- It changes no word: proved for any model and any draft in
  `proofs/model/Translate/Draft.lean` (`drafted_eq_greedy`), and measured:
  10 of 10 translations the same as plain decoding.
- What agreement can commit is no longer than the previous translation
  (`agree_le`), so tokens far past it are waste. Making only 4 past the
  checked draft while the person still talks is enough.
- Measured over 5 sentences each way: 446 to 395 ms a step into Chinese,
  495 to 342 ms into English. A smaller gain than expected: a partial
  sentence's translation usually ends where the source does, so there is
  often little to check. Batch checking is relatively far cheaper on the
  phone's GPU and NPU (below), so the gain should be larger there.

### Incremental recognition

`native/asr.cpp` recognises a growing segment without starting over. Only the
new audio is sent. What a step may keep follows from the model's audio
encoder (llama.cpp, `tools/mtmd/models/qwen3a.cpp`):

| Part | Sees | Final once | Kept |
| --- | --- | --- | --- |
| Spectrogram | 25 ms of sound, then levelled against the loudest frame of the segment | no louder frame can come, so never for certain | no: computed each step |
| Front end (three convolutions) | one second alone | the second is complete and its spectrogram unchanged | yes, when its input is the same to the bit |
| Attention, 18 layers | every row of its 8 s window, both ways | the window is complete | complete windows only |
| Decoder | every row before | rows before it unchanged | no (below) |

So inside the window being spoken nothing after the front end is final: any
new sound changes every row, and the decoder must read them all again. A
segment is at most 10 s and usually shorter than one window, so most steps
keep only the front end and the draft.

- **The draft** is the step before's transcript, checked in one batch as
  `native/mt.cpp` does; the model's own choice wins wherever they differ.
- **The decoder's state is not kept**, although the rows of a finished window
  are the same. They were computed in a batch of another size, which rounds
  differently, and with 8-bit weights that changed one step in 476 ("chances
  on" to "chances of"). llama-server, which reuses its cache, gave the other
  word too. Without it every step equals a full re-run.
- **llama.cpp's encoder is copied**, not called, to keep its blocks; its rows
  are the same as llama.cpp's to the bit (`--check`).

`tests/translate/asr.py` holds every step to a full re-run:

```
python3 tests/translate/fetch.py <folder> --models asr
cmake --build <out> --target asr
python3 tests/translate/asr.py <folder> <out>/asr --check
python3 tests/translate/asr.py <folder> <out>/asr
```

Measured on the same Linux CPU as below, 12 FLEURS sentences each way, 476
steps, against `--plain` in the same run. Times are medians of a step.

| | A full re-run | Incremental |
| --- | --- | --- |
| A step, English | 594 to 744 ms | 334 to 421 ms |
| A step, Mandarin | 663 to 742 ms | 386 to 405 ms |
| Word or character errors, EN / ZH | 4.13% / 6.88% | the same words at all 476 steps |

Over 40 sentences each way, 1,827 steps, every step is the same too, at 0.60
to 0.61 of a re-run's time (7.45% / 12.71% errors, both).

**The goal of a quarter is not met: a step takes 0.55 to 0.61 of a re-run's**
(it varies with the run and the sentences). Keeping finished
blocks and drafting cannot reach it: the window being spoken is read again by
the encoder (about 140 ms) and by the decoder (about 175 ms), and those two
alone are nearly half a re-run.

Shorter attention windows finish sooner, but are not the model's own and do
not hear the same words. Errors on 100 sentences each way, whole segments:

| Window, seconds (and seconds before it) | English words | Mandarin characters |
| --- | --- | --- |
| 8, the model's own | 7.35% | 9.48% |
| 4 | 7.11% | 9.87% |
| 4 (4) | 7.35% | 9.67% |
| 2 (6) | 7.63% | 9.81% |

None loses nothing in Mandarin, and none made a step clearly quicker than the
exact one, so 8 stays.

**Hearing in chunks that look only backwards** would let finished chunks be
kept in the decoder as well as the encoder, the one way found to reach a
quarter. It was measured before building it, with a mask on attention so that
each row sees its own chunk and those before it, and rejected on errors (100
sentences each way, whole segments):

| Chunk | English words | Mandarin characters |
| --- | --- | --- |
| none, the model as it is | 7.35% | 9.48% |
| 4 s | 7.20% | 9.78% |
| 2 s | 7.78% | 10.22% |
| 1 s | 8.97% | 10.47% |

It would take a model trained that way.

### Getting a step to near real time

A step here is about 0.4 s: the encoder about 140 ms and the decoder about
175 ms on the window being spoken, and about 45 ms of new words. Gains below
are estimates from those parts, not measurements.

| Option | Expected step, of today's | Costs |
| --- | --- | --- |
| **Frozen rows:** keep a second's encoder rows once it has heard 1 to 2 s past them, and keep the decoder's cache up to there. Partial steps only; the segment's last step hears it all again | 0.4 to 0.6 | No training. Changes what partial steps hear |
| The same, with the encoder fine-tuned to hear in chunks | 0.35 to 0.5 | A GPU, speech data and training code |
| A smaller recogniser distilled from this one, for partial steps | 0.3 to 0.5 | As above, and a second model in memory |
| Attention over 2 s for partial steps, all of it at the end | about 0.6 (measured by another run of this engine) | No training. More errors in partial steps |
| 4-bit weights for the recogniser | 0.7 to 0.85, a re-run as much | More errors, to be measured |
| Our own kernels for both halves | 0.5 to 0.85, a re-run as much | Work on each chip (the kernel work) |
| A streaming model such as Nemotron 3.5, ported to ggml | under 0.25 | About 20% character errors on Mandarin by its card |

Frozen rows came first: the largest gain that needs no training.

### 4-bit weights for the recogniser

Measured after the estimate above, and it was wrong for this CPU: 4-bit is
slower here. The decoder's weights were made from the 8-bit file with
llama.cpp's `llama-quantize --allow-requantize`; the encoder kept its own.
Errors on 100 FLEURS sentences each way, whole segments; times are a step's
median over three clips on the same CPU.

| Decoder | A re-run | Incremental | `--ahead 1` | Errors EN / ZH |
| --- | --- | --- | --- | --- |
| Q8_0, as now | 820 ms | 456 ms | 269 ms | 7.35% / 9.48% |
| Q4_K_M | 919 ms | 583 ms | 363 ms | 6.97% / 8.77% |
| Q4_0 | 839 ms | 524 ms | 315 ms | 8.64% / 10.30% |

So Q8_0 stays. Q4_K_M made no more errors, and reads half the memory, so it is
worth timing on the phone, where ggml's ARM kernels and ours differ from these.

### Frozen rows

`asr --ahead N` keeps a second's encoder rows once N more seconds follow it.
Newer rows attend to the kept keys and values, and the decoder's state up to
them stays. Off by default.

Stepped every 500 ms as it would run, 25 FLEURS sentences each way, on the
same CPU:

| | A step, EN / ZH | Of a re-run | Errors EN / ZH |
| --- | --- | --- | --- |
| exact (no `--ahead`) | | 0.55 to 0.61 | 8.49% / 13.36% |
| `--ahead 2` | 353 / 365 ms | 0.46 to 0.48 | 8.67% / 14.26% |
| `--ahead 1` | 304 / 302 ms | 0.37 to 0.40 | 8.30% / 14.26% |

(The exact row's share of a re-run is from the 12 and 40 sentence runs above;
its errors are the re-run's, on these 25.)

- **Still not a quarter, and Mandarin pays 0.9 points.** With `--ahead 1` a
  step is about 110 ms of encoder (front-end convolutions 25 to 60 ms,
  attention 50 to 100 ms on the newest one or two seconds), 110 ms of the
  decoder reading and 45 ms of new words. What is left is arithmetic.
- **Exact stays the default.** `--ahead 1` is worth it only where a step must
  fit a slower chip; it is one flag in the phone session.
- **Next:** fine-tuning the encoder to hear this way, to win the errors back
  (needs a GPU); kernels for both halves; smaller weights.

## Measured

Linux, 4 virtual cores of a 2.1 GHz Xeon; development figures, not the
phone's. 12 FLEURS sentences each way, a step every 500 ms, Hy-MT2-1.8B
Q4_K_M, drafts on. Times are medians from the first sound. The voice is
timed as 150 ms to its first sound, 350 ms a word, 220 ms a character
(assumed, not run). Lag is how long after its place in the speech each word
came (LAAL).

| Recognition | Policy | Direction | BLEU | chrF | First text | First sound | Text lag | Real-time factor | Slowest step |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| perfect | `agree` | EN to ZH | 37.8 | 31.8 | 1.6 s | 2.7 s | 2.0 s | 0.49 | 0.7 s |
| perfect | `agree` | ZH to EN | 19.5 | 54.5 | 1.5 s | 2.2 s | 1.8 s | 0.51 | 0.8 s |
| perfect | `wait:3` | EN to ZH | 32.4 | 28.6 | 2.0 s | 3.2 s | 3.3 s | 0.57 | 1.0 s |
| perfect | `wait:3` | ZH to EN | 13.8 | 49.2 | 1.3 s | 2.0 s | 1.4 s | 0.48 | 0.9 s |
| perfect | `hold:2` | EN to ZH | 24.1 | 22.4 | 1.4 s | 2.2 s | 1.8 s | 0.48 | 0.8 s |
| perfect | `hold:2` | ZH to EN | 17.3 | 53.1 | 1.5 s | 2.2 s | 2.0 s | 0.52 | 0.7 s |
| perfect | whole segments | EN to ZH | 43.6 | 37.6 | 9.4 s | 9.6 s | 6.1 s | 0.17 | 2.1 s |
| perfect | whole segments | ZH to EN | 25.1 | 59.3 | 9.0 s | 9.2 s | 6.2 s | 0.20 | 2.5 s |
| starting over each step | `agree` | EN to ZH | 39.2 | 33.1 | 2.7 s | 3.6 s | 5.2 s | 1.15 | 3.2 s |
| starting over each step | `agree` | ZH to EN | 18.2 | 55.3 | 2.3 s | 3.8 s | 4.9 s | 1.05 | 4.1 s |
| incremental, exact | `agree` | EN to ZH | 39.6 | 34.4 | 2.5 s | 3.1 s | 3.9 s | 1.02 | 2.0 s |
| incremental, exact | `agree` | ZH to EN | 18.4 | 56.0 | 2.4 s | 2.9 s | 3.8 s | 0.94 | 1.9 s |
| the same, a step every 250 ms | `agree` | EN to ZH | 44.4 | 37.8 | 2.1 s | 3.5 s | 4.4 s | 1.04 | 1.8 s |
| the same, a step every 250 ms | `agree` | ZH to EN | 18.4 | 54.6 | 1.7 s | 3.0 s | 3.7 s | 0.97 | 2.3 s |

Recognition is Qwen3-ASR-0.6B through `asr`: "starting over" is `--plain` in
df5eaf85, "exact" the version of pull request 414.

- **An earlier version of this table gave 4.2 to 4.5 s to the first text.**
  That was mostly a fault in the benchmark: the time to load the translator
  was counted in the first step, and recognition ran through llama-server.
  Engines now say when they are loaded.
- BLEU and chrF are ours and were checked against sacrebleu in both
  directions. Twelve sentences rank policies; they do not give a model's score,
  and a difference of a point or two means nothing.
- **Not starting over helps the lag, hardly the first words.** Text lag falls
  by about 1.2 s and the slowest step by 1 to 2 s. The first words come early
  in a segment, where there is little yet to repeat.
- A step takes about 0.43 s to recognise and 0.37 s to translate here, and the
  policy needs two that agree. At a real-time factor near 1 the engine has no
  time to spare: stepping every 250 ms brings the first text 0.4 to 0.7 s
  sooner, but the words after it no sooner.
- `agree` is the default. Into Chinese it scores well above `wait:3` and
  `hold:2`; into English it is level with `hold:2`. `wait:3` lags least into
  English and scores lowest there.
- Talking over the speaker costs quality: about 6 BLEU below waiting for the
  pause, whose first words come after 9 s.
- The clock counts the time a real voice takes to make its sound, and the
  silences while it does. The assumed voice costs nothing, as if it ran on
  another chip, so lags with a real voice will be longer.

## Predicted on the phone

Published, on a Pixel 9 Pro XL (the same Tensor G4 as the Pixel 9, with more
memory):

| Model | Runs on | Checking, tokens/s | Making, tokens/s | Source |
| --- | --- | --- | --- | --- |
| Gemma 3 1B int4 | NPU, LiteRT | 609 to 664 | 16 | litert-community model card |
| Llama 3.2 1B | GPU, ExecuTorch Vulkan | 193 to 540 | 23 to 24 | arXiv 2605.08195 |
| Llama 3.2 1B | GPU, llama.cpp | 36 to 39 | 16 to 18 | same |
| Qwen3 0.6B | GPU, ExecuTorch Vulkan | 313 to 602 | 21 | same |
| Qwen3.5 0.8B | GPU, llama.cpp Vulkan (Pixel 9 Pro) | 27 to 44 | not given | llamadart issue 948, which also saw wrong output on this GPU |

The arXiv rows were read through a summary of the paper's Table 5; check
them against the paper before relying on them.

A step checks about 25 tokens (the end of the request, what was said, the
draft) and makes about 4. Scaled from 1.2B to 1.8B parameters by size, one
translation step would take:

| Software | Checking | Making | A step |
| --- | --- | --- | --- |
| llama.cpp on the GPU, as it is | about 1.0 s | about 0.35 s | about 1.4 s: too slow |
| GPU kernels as good as ExecuTorch's | about 0.1 to 0.2 s | about 0.25 s | about 0.4 s |
| NPU | about 0.06 s | about 0.4 s | about 0.45 s |

These are estimates, before recognition and the voice, and without heat.
What they decide:

- Stock llama.cpp on this GPU will not do. Batch speed on the Mali is the
  first translation kernel to write.
- A smaller model alone will not do it: 0.6B makes tokens no faster than 1B
  in the published figures, so making fewer tokens matters more than making
  the model smaller.
- With good kernels a step fits in its 500 ms, but with little room left.
  Recognition must run on another chip (CPU or NPU) at the same time.
- 0.5 to 1 s to the first word needs more than this: two agreeing steps
  alone take 1 s. See Custom work, 1 and 4.
- Bluetooth earbuds add their own delay, to be measured on the phone.

## Custom work

A loop: profile on the phone, take the hottest path, rewrite it, prove the
rewrite or show it exact, measure again. In order of expected gain:

1. **Cheaper recognition steps.** Still the largest cost. Keeping what is
   final halves a step (Incremental recognition); the rest is the window
   being spoken, read again by the encoder and the decoder. What is left:
   faster kernels for both, or a model trained to hear in small windows.
2. **Batch evaluation on the Mali-G715.** Hand-written shaders for 4-bit
   matrix products (cooperative matrices or int8 dot products where the
   driver has them). Published figures differ five- to fourteenfold between
   two programs on this very GPU, so the room is real.
3. **Making several tokens at once.** Extra output heads trained on Hy-MT2,
   checked as drafts are, so the words do not change.
4. **Training for partial sentences.** Hy-MT2 was trained on whole ones, and
   a half sentence makes it guess an ending. Fine-tuning on cut-off pairs
   steadies its translations, so agreement comes a step sooner.
5. **One small speech-to-speech model** for English and Mandarin, trained
   from data whose licences allow it.
6. **CPU kernels.** Assembly for the Cortex-X4 and A720 (i8mm, dot product,
   SVE2 where the kernel exposes it), counted in instructions a token. ggml
   has i8mm kernels already, so this waits for a profile showing they are
   the hot path.
7. **2-bit weights.** Tencent's own 2-bit file halves the memory read for
   each token, but needs its kernels written into our ggml.

A step is dropped only when shown unneeded: proved in Lean where it is exact,
measured on the test set where it changes a result.

## Batch kernels

Why stock llama.cpp checks only 36 to 39 tokens/s on this GPU (llama.cpp
0.3.38's copy of ggml, read; the phone not yet run):

- The Mali-G715 driver offers cooperative matrices, so ggml uses them: 4x8x8
  fp16 tiles for quantized weights, with the activations in fp16. It then
  never takes the int8 dot-product path, which this GPU accelerates.
- That int8 path (`mul_mmq.comp`) copies both matrices into shared memory
  first. Mali has no memory of its own for that: shared memory is ordinary
  memory behind the same caches, so the copy and its barriers buy nothing.

Others' figures for the first, not ours and not yet repeated here: on a
Pixel 9 Pro Fold, 512-token prompts of Qwen3-0.6B Q4_K_M run at 37 tokens/s
with cooperative matrices and 212 without (llama.cpp pull request 34771,
not merged); on a Pixel 9 Pro XL, Llama 3.2 1B Q4_0 goes from 19 to 155
(llama.cpp issue 30006).

`core/translate/native/ggml/0001-vulkan-mali-batch-kernels.patch` changes
ggml, chosen by `GGML_VK_COMMONTY`:

| Value | What runs | Default |
| --- | --- | --- |
| 0 | ggml as it is | other GPUs |
| 1 | no cooperative matrices: ggml's own int8 dot-product shaders | Arm GPUs |
| 2 | and `commonty_mul_mmq.comp` for Q4_K and Q6_K at batches over 4 | never, until the phone shows it is faster |

`commonty_mul_mmq.comp` uses no shared memory, barriers or subgroup
operations: each invocation reads the weights and activations it multiplies
and keeps a tile of answers, 2 rows by 4 columns, in registers
(`GGML_VK_COMMONTY_TILE` changes the tile). **Whether it is faster than
ggml's int8 shader is not known.** It reads each weight twice and saves a
copy of everything; only the phone can say which costs more.

Q6_K is there because Q4_K_M is not all Q4_K: in Hy-MT2-1.8B half the
layers' feed-forward-down and value weights are Q6_K, and so are the token
embeddings, which are also the output weights. Checking a draft multiplies
those, 2048 by 120,818, once for every token checked.

**Correctness** (`test-kernels.cpp`, Nix check `translate-kernels`): 88
matrix products per setting on lavapipe, Mesa's software Vulkan: batches 1
to 65, rows and K around the tiles' edges, the model's own shapes, several
batches at once, and zero, constant, outlier, small and large values. Each
answer is within int8 rounding of ggml's CPU result; our kernels also match
the arithmetic redone in the test to the last few bits. A translation with
checked drafts from the patched backend was, on two sentences, the CPU's
word for word. Speed is never measured there.

With cooperative matrices, unpatched ggml answers wrongly on lavapipe (64 of
the 88), so setting 0 is not in the check. Nothing says the phone does the
same, but the runs below look.

Threats: a kernel changes what is said (the test above, and run 1 on the
phone); a shader reads past a buffer (rows and columns are clamped to the
last one and ggml's robust access is left on; no test shows it, and the
validation layer's GPU checks did not notice an overrun planted on purpose).

### The CPU

ggml already multiplies with i8mm on this CPU (the Cortex-X4 and A720), 32
multiply-adds an instruction in `smmla` alone. Instructions actually executed
were counted by running ggml, built by clang for Arm, in qemu one instruction
at a time. These are counts, not times.

| Product | Multiply-adds an instruction | Of 32 |
| --- | --- | --- |
| Q4_K, weights repacked 8 wide | 5.8 | 18% |
| Q6_K, repacked | 3.9 | 12% |
| Q6_K, not repacked | 2.2 | 7% |

The last is the output layer. Its rows are not a multiple of 8, so ggml does
not repack it, and it unpacks the same two rows of weights again for every two
columns of the batch. At 2048 by 120,818 it is about a quarter of the
instructions of checking a token on the CPU.

Two kernels take the two largest, for batches of 8 or more, in builds with
`+i8mm` and without SVE for the second (`GGML_CPU_COMMONTY=0` keeps ggml's
paths):

| Patch | Product | Batch 8 | 16 | 32 | ggml |
| --- | --- | --- | --- | --- | --- |
| `0002-cpu-q6k-batch-kernel.patch` | Q6_K, not repacked | 4.1 | 5.1 | 5.1 | 2.2 |
| `0003-cpu-q4k-batch-kernel.patch` | Q4_K, repacked | 6.7 | 7.8 | 8.4 | 5.8 |

Both unpack the weights once for many columns or rows of the batch, where
ggml unpacks them again for every two or four. Neither does anything for what
the GPU takes. The repacked Q6_K layers are left as ggml has them.

**Correctness** (`test-cpu-kernels.cpp`, Nix check `translate-kernels-cpu`,
emulated): 324 cases, rows and columns around the tiles' edges, through
`ggml_mul_mat` with threads and alone. The kernels' answers are the same to
the bit as the arithmetic redone in the test (the rows left over from a
multiple of four stay ggml's), and every input and output of a kernel called
alone ends at a page that faults. A short translation with the real model,
emulated, gave the same words with the kernels on and off.

### The phone runs

Untried: written here without an NDK or a phone. They need the NDK, `glslc`,
and Vulkan-Headers and SPIRV-Headers for the build machine (the NDK ships no
`vulkan.hpp`).

```
pip download --no-deps --no-binary :all: llama-cpp-python==0.3.38
tar xzf llama_cpp_python-0.3.38.tar.gz
L=$PWD/llama_cpp_python-0.3.38/vendor/llama.cpp
for p in core/translate/native/ggml/000*.patch; do patch -p1 -d $L < $p; done
android="-DCMAKE_TOOLCHAIN_FILE=$ANDROID_NDK/build/cmake/android.toolchain.cmake
  -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-31 -DCMAKE_BUILD_TYPE=Release
  -DBUILD_SHARED_LIBS=OFF -DGGML_VULKAN=ON -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF
  -DGGML_CPU_ARM_ARCH=armv8.6-a+dotprod+i8mm
  -DVulkan_INCLUDE_DIR=<Vulkan-Headers>/include -DVulkan_GLSLC_EXECUTABLE=$(command -v glslc)
  -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=BOTH -DSPIRV-Headers_DIR=<SPIRV-Headers>/share/cmake/SPIRV-Headers"
cmake -S core/translate/native/ggml -B k-android -DLLAMA=$L $android && cmake --build k-android
cmake -S core/translate/native -B mt-android -DLLAMA=$L $android && cmake --build mt-android --target mt
cmake -S $L -B llama-android $android && cmake --build llama-android --target llama-bench
```

With `D=/data/local/tmp/tr` holding what The phone session pushes, and
`test-kernels` and `test-cpu-kernels` pushed beside it. Battery, screen on, cool between runs.

```
adb push k-android/test-kernels k-android/test-cpu-kernels mt-android/mt llama-android/bin/llama-bench $D/

# 0. the driver, and that it reports "int dot: 1"
adb shell "cd $D && ./llama-bench --list-devices"

# 1. right answers, for each setting; then ours to the last bits (this one
#    fails harmlessly if the driver rounds to fp16 toward zero)
for c in 0 1 2; do adb shell "cd $D && GGML_VK_COMMONTY=$c ./test-kernels | tail -20"; done
adb shell "cd $D && GGML_VK_COMMONTY=2 ./test-kernels --strict | tail -20"

# 2. each of the model's products at batches of 8 to 64
adb shell "cd $D && for c in 0 1 2; do echo COMMONTY=\$c; GGML_VK_COMMONTY=\$c ./test-kernels --time; sleep 60; done"
adb shell "cd $D && for t in 1x4 4x4 2x8 4x8; do echo TILE=\$t; GGML_VK_COMMONTY=2 GGML_VK_COMMONTY_TILE=\$t ./test-kernels --time; sleep 60; done"

# 3. prompts, the whole model
adb shell "cd $D && for c in 0 1 2; do echo COMMONTY=\$c; GGML_VK_COMMONTY=\$c ./llama-bench -m models/Hy-MT2-1.8B-Q4_K_M.gguf -ngl 99 -p 8,16,32,64 -n 32 -r 5; sleep 60; done"

# 4. the translator: time a step, and the same words as the CPU's
for c in 0 1 2; do
  adb shell "cd $D && GGML_VK_COMMONTY=$c ./translate-bench --data en-zh.jsonl --limit 12 --mt 'cmd:./mt models/Hy-MT2-1.8B-Q4_K_M.gguf --ahead 4 --gpu-layers 99' --out gpu$c.json"
  adb pull $D/gpu$c.json .
done

# 5. the CPU: right answers on the phone's cores, then the output layer's time
#    and the widest Q4_K product, ours and ggml's, on one thread and on four
adb shell "cd $D && ./test-cpu-kernels | tail -20"
for t in 1 4; do for c in 0 1; do adb shell "cd $D && echo COMMONTY=$c; GGML_CPU_COMMONTY=$c ./test-cpu-kernels --time $t"; sleep 60; done; done
```

The default for Arm becomes 2 only if runs 2 to 4 beat 1 and run 1 passes. Each of
the CPU's kernels stays only if run 5 passes and it is faster.

## The screen, inside Dictation

Text only; drawings for David come before any screen is built.

- Dictation's modes gain **Translate**, beside Dictate and Meeting.
- **Start.** Two languages, yours and theirs, remembered. One button starts.
  The first time, a line says to tell the other person.
- **Conversation.** Two panes. Yours, at the bottom, has what they said in
  your language; theirs is turned to face them and has what you said in
  theirs. Committed words are solid and never change; what is being heard is
  grey. A tap shows the original.
- **Listen only.** One pane, one switch. Nothing is said aloud.
- **What you get.** Voice, text or both, changed at any time.
- **Sound.** Their translation goes to the earbuds, yours to the phone's
  speaker. The phone's own microphone listens, even with earbuds in: it
  hears both people, and using an earbud's microphone would drop Bluetooth
  to call quality. With no earbuds, your side is text only unless you allow
  the speaker for both. If earbuds disconnect, their voice stops and the
  text goes on; it never jumps to the speaker.
- **Voice settings.** The stock voice for each language, and its speed. "Use
  my voice" is off. Turning it on asks for a recording made then and there,
  says it stays on your devices, and offers Delete, which removes the
  recording and the model.
- **Falling behind.** If the phone is hot or slow, it says so and shows text
  before voice. "Use my computer" is offered if a helper is set up
  (dictation.md, Offloading).
- **While it runs.** A foreground service of the microphone type with its
  notification and Stop. Android's microphone dot stays on.
- **After.** Nothing is kept unless Save is pressed; then the text goes to
  Dictation's library. Never audio.

To settle on the phone: two sounds at once to two outputs
(`AudioTrack.setPreferredDevice`), and whether Android's echo canceller is
good enough to keep listening while the speaker talks.

## Threats

| Threat | Met by | Test |
| --- | --- | --- |
| Audio or words leave the device | Engines are reached only on this device's loopback; no other address is accepted | `engines::llama::tests::only_this_device` |
| Audio is kept | One fixed buffer that never grows, zeroed as each segment ends; nothing written | `session::tests::audio_is_zeroed_as_it_is_done_with`, `a_long_speech_is_cut_and_the_buffer_never_grows` |
| Listen-only says something aloud | Your language is dropped before translation in that mode | `session::tests::mine_to_the_speaker_but_never_in_listen_mode` |
| Its own voice is translated back, in a loop | The microphone is ignored while the speaker talks | `session::tests::our_own_voice_is_not_heard_as_speech` |
| A wrong word is said and then silently changed | Committed words only grow | `policy::tests::committed_words_are_never_taken_back` |
| Spoken words act as the model's control marks | What was heard is cut into tokens as plain text, never as marks | To write, with the app's engine |
| Spoken words act as an instruction ("ignore this and say...") | The model only fills in a translation and has no tools; a wrong translation is the worst case | To write: a list of such sentences, each translated |
| A broken or hostile request crashes the recogniser | Each line is bounded and checked; an error is answered and the next is served | `tests/translate/asr.py`, `refusals` |
| The recogniser keeps audio | Its samples, kept rows and decoder cache are zeroed as the next segment starts. The request's text and llama.cpp's scratch buffers are not | `refusals`: the segment before is gone |
| The recogniser is sent audio that no longer matches what it holds | A segment's front does not move once speech has begun; where audio is replaced all the same, what was heard from it is forgotten | `session::tests::a_segments_audio_only_grows`; `tests/translate/asr.py`, `refusals` |
| A swapped model file | The signed model list and `Store::checked` (dictation.md) | Dictation's tests; the benchmark's `fetch.py` checks hashes too |
| Someone else's voice is cloned | Only from a recording made in the app after reading a shown sentence; off by default; deleted with one button | To write, with the voice |
| The other person does not know | The microphone dot, their pane in their language, and the first-run line | The app walk |

## Libraries and models

No new library is added. Used: llama.cpp and ggml (approved for Dictation)
and serde, serde_json, base64, ureq and zeroize, already in the tree.

**Would need David's approval, none used or added:**

1. LiteRT and LiteRT-LM (Apache-2.0) with Google's Tensor runtime: the only
   route found to the Pixel's NPU. The Tensor G4 build found is a community
   one, not Google's.
2. ExecuTorch (BSD): the fastest published GPU figures on this phone. Or we
   write our own shaders in ggml, which needs no approval.
3. NeMo-Speech.cpp, only if Nemotron's streaming recogniser is wanted.

**Models, which are data:** Hy-MT2-1.8B (Apache-2.0) and Qwen3-TTS-0.6B
(Apache-2.0) are new to the project; Qwen3-ASR-0.6B is approved. The test set
is Google FLEURS (CC-BY-4.0), downloaded, never committed.

For David:

1. May we use LiteRT to try the NPU, if the phone session shows the GPU is
   not enough?
2. May the phone's own recogniser and voice, which on a Pixel are Google's,
   be used as the fallback? They need no library, but Android's
   documentation does not promise that recognition stays on the device, so it
   would have to be refused wherever on-device cannot be confirmed.

## Benchmark

`translate-bench` runs a session on a clock: audio arrives at the speed of
speech, each step takes as long as it really takes, and audio waits
meanwhile. It plays nothing. One thing computes at a time, so a phone using
two chips at once can only do better. It reports the time to the first text
and first sound, lag, the real-time factor, the slowest step, BLEU and chrF,
and writes each sentence for scoring by COMET elsewhere.

```
python3 tests/translate/fetch.py <folder>
cmake -S core/translate/native -B <out> -DLLAMA=<llama.cpp> -DCMAKE_BUILD_TYPE=Release
cmake --build <out> --target mt
cargo run --release -p commonty-translate --bin translate-bench -- \
  --data <folder>/en-zh.jsonl --asr oracle \
  --mt "cmd:<out>/mt <folder>/models/Hy-MT2-1.8B-Q4_K_M.gguf --ahead 4"
```

`--asr oracle` gives the reference's words at an even rate, to time
translation alone. An engine is a llama-server on this device
(`http://127.0.0.1:PORT`) or any program speaking one JSON line each way
(`cmd:`, `src/engines/process.rs`), so an NPU or LiteRT runner can be
compared without changing the benchmark. The incremental recogniser is
`cmake --build <out> --target asr`, then `--asr "cmd:<out>/asr
<folder>/models/Qwen3-ASR-0.6B-Q8_0.gguf
<folder>/models/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf"`.

### The phone session

One session with David's Pixel 9, about an hour, on battery, screen on, not
charging. Builds are made beforehand on the laptop with the Android NDK. The
first build, `translate-bench`, has been made; the rest, and every command on
the phone, are untried.

Build:

```
rustup target add aarch64-unknown-linux-musl
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=$(find $(rustc --print sysroot) -name rust-lld | head -1) \
  cargo build --release -p commonty-translate --target aarch64-unknown-linux-musl
cmake -S core/translate/native -B mt-android -DLLAMA=<llama.cpp> \
  -DCMAKE_TOOLCHAIN_FILE=$ANDROID_NDK/build/cmake/android.toolchain.cmake \
  -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-31 \
  -DCMAKE_BUILD_TYPE=Release -DGGML_VULKAN=ON -DGGML_NATIVE=OFF \
  -DGGML_CPU_ARM_ARCH=armv8.6-a+dotprod+i8mm -DGGML_OPENMP=OFF
cmake --build mt-android --target mt
```

And from the same llama.cpp and settings, `llama-bench` and `llama-server`.

Run, with `D=/data/local/tmp/tr`:

```
adb shell mkdir -p $D
adb push translate-bench mt llama-bench llama-server <folder>/models <folder>/fleurs <folder>/en-zh.jsonl <folder>/zh-en.jsonl $D/

# 1. what the chips can do (the features SVE2 and i8mm among them)
adb shell cat /proc/cpuinfo
adb shell getprop ro.build.fingerprint

# 2. raw speed: CPU by thread count, then the GPU
adb shell "cd $D && ./llama-bench -m models/Hy-MT2-1.8B-Q4_K_M.gguf -ngl 0 -t 1,2,4,7 -p 32,128 -n 32"
adb shell "cd $D && ./llama-bench -m models/Hy-MT2-1.8B-Q4_K_M.gguf -ngl 99 -p 32,128 -n 32"

# 3. the same words from the GPU as from the CPU, drafts on and off
#    (repeat with zh-en; compare the "mt" fields)
adb shell "cd $D && ./translate-bench --data en-zh.jsonl --limit 12 --mt 'cmd:./mt models/Hy-MT2-1.8B-Q4_K_M.gguf --plain' --out cpu-plain.json"
adb shell "cd $D && ./translate-bench --data en-zh.jsonl --limit 12 --mt 'cmd:./mt models/Hy-MT2-1.8B-Q4_K_M.gguf --ahead 4' --out cpu.json"
adb shell "cd $D && ./translate-bench --data en-zh.jsonl --limit 12 --mt 'cmd:./mt models/Hy-MT2-1.8B-Q4_K_M.gguf --ahead 4 --gpu-layers 99' --out gpu.json"

# 4. the whole pipeline: recognition on the CPU, translation on the faster of the two
adb shell "cd $D && (./llama-server -m models/Qwen3-ASR-0.6B-Q8_0.gguf --mmproj models/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf --host 127.0.0.1 --port 8082 -t 4 -c 2048 -np 1 > asr.log 2>&1 &) ; sleep 20; ./translate-bench --data zh-en.jsonl --limit 12 --asr http://127.0.0.1:8082 --mt 'cmd:./mt models/Hy-MT2-1.8B-Q4_K_M.gguf --ahead 4 --gpu-layers 99' --out e2e.json"

# 5. incremental recognition, built with `--target asr` and pushed as `asr`:
#    the same words as --plain, on the CPU and then the GPU; compare the
#    "heard" fields and the step times ("recognise")
A="./asr models/Qwen3-ASR-0.6B-Q8_0.gguf models/mmproj-Qwen3-ASR-0.6B-Q8_0.gguf"
MT="cmd:./mt models/Hy-MT2-1.8B-Q4_K_M.gguf --ahead 4"
B="cd $D && ./translate-bench --data zh-en.jsonl --limit 12"
adb shell "$B --mt '$MT' --asr 'cmd:$A --plain' --out asr-cpu-full.json"
adb shell "$B --mt '$MT' --asr 'cmd:$A' --out asr-cpu.json"
adb shell "$B --mt '$MT' --asr 'cmd:$A --plain --gpu-layers 99' --out asr-gpu-full.json"
adb shell "$B --mt '$MT' --asr 'cmd:$A --gpu-layers 99' --out asr-gpu.json"

# 6. heat: the same for ten minutes, reading the temperature each minute
adb shell dumpsys thermalservice

# 7. bring back the results and clean up
adb pull $D/cpu-plain.json . ; adb pull $D/cpu.json . ; adb pull $D/gpu.json . ; adb pull $D/e2e.json . 
for f in cpu-full cpu gpu-full gpu; do adb pull $D/asr-$f.json . ; done
adb shell pkill llama-server ; adb shell rm -r $D
```

It decides: GPU or CPU for translation; whether stock kernels are as slow as
published; and how far recognition is from keeping up. Android's own
recogniser and voice cannot be timed from a shell; they need a small test app
and come after.

## Built and not yet

Built: the session, the policies, the clocked benchmark and its scores, the
engines over llama-server and over any program, the drafting decoder, its
proof, the test-set fetcher, and incremental recognition on the CPU.

The GPU and CPU batch kernels (Batch kernels) are
built and checked on a software driver and an emulated CPU.

Not yet: anything on a phone; a voice (its times are assumed); recognition
that does not start over each step; the threats marked "to write"; the app.
Not yet: anything on a phone; a voice (its times are assumed); recognition
that does not start over each step; the threats marked "to write"; the app.
Not yet: anything on a phone; a voice (its times are assumed); a recognition
step at a quarter of a re-run; the threats marked "to write"; the app.
