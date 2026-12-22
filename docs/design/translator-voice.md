# The translator's voice

Status: the stock voices and the engine's part of your own voice run on a
Linux computer (Built and not yet, at the end). The app's part is designed here
and not built. There is no screen, and nothing has run on a phone. Part of the live translator (translator.md).

## The voice

Qwen3-TTS-0.6B (Apache-2.0) over llama.cpp, in `core/translate/native/tts.cpp`.
It speaks the `speak` line protocol (`core/translate/src/engines/process.rs`),
so `translate-bench --tts "cmd:..."` measures it in place of the assumed times.

```
 phrase ─► talker (0.6B) ─► 16 codes each 80 ms ─► sound decoder ─► 24 kHz sound
           one frame at a time                      2 frames, then 24 at a time
```

- **Stock voices** are the CustomVoice model's own speakers: `ryan` in
  English and `serena` in Mandarin unless chosen otherwise. They are nobody's
  recording of ours.
- **Your own voice** needs the Base model, fetched only if you turn it on.
- **Sound starts before the phrase is finished**: the first 160 ms is decoded
  as soon as its codes exist.

### What our llama.cpp patch changes

`core/translate/native/llama/qwen3tts.patch`, applied to a copy of the source
when `tts` is built.

1. **The sound decoder takes any number of frames up to 72.** Unpatched it
   always takes 72 (5.8 s of speech) and pads a shorter batch with zeros that
   stay in its memory, so it cannot be used a piece at a time. The decoder is
   causal and its attention already allowed any length; only its graph and
   inputs were fixed at 72.
2. **The CustomVoice model converts**, though it has no speaker encoder, and
   its speakers are written into the `mmproj` as named voices.
3. **Those voices load**, through the voice list llama.cpp has for other
   models.
4. **A voice can be made from numbers the caller kept**
   (`mtmd_gen_audio_init_voice`), for your own voice.
5. **The code predictor's last matrix is kept in 8 bits** in the 8-bit file. It
   was in 32 bits because its input passes the 16-bit float range, which 8-bit
   blocks, each with its own scale, do not have. On a CPU the predictor is
   bound by memory, and this one change took the real-time factor from about
   1.6 to 1.2, with the recogniser's errors unchanged.

`decoder_check` shows the first: 200 frames of made-up codes, decoded in
batches of 1, 3, 4, 12, 29, 30, 54 and 71 and compared with batches of 72.
With 16-bit decoder weights every difference is 64 dB or more below the sound.
Unpatched, the same run gives -0.2 to 21 dB.

What is left is rounding: the CPU's attention kernel changes the last bit with
the number of frames. With 8-bit decoder weights ggml also rounds each layer's
input to 8 bits, so that bit becomes about 30 dB of the model's own
quantisation noise, in whole batches as much as in pieces.

## Measured

Linux, 4 virtual cores of a 2.1 GHz Xeon, CPU only; development figures, not
the phone's. 12 FLEURS sentences each way. 8-bit talker and decoder, 4
threads, nothing else running except where said.

| Stock voice, a sentence at a time | English | Mandarin |
| --- | --- | --- |
| First sound, median (worst) | 0.42 s (0.45 s) | 0.39 s (0.46 s) |
| Real-time factor | 1.20 | 1.15 |
| Silence inside a sentence if played as made, median | 3.1 s | 2.4 s |
| Misheard by Qwen3-ASR: word errors, character errors | 6.9% | 5.4% |
| The same, for the human recordings of the sentences | 2.4% | 4.4% |

- **It is not faster than real time.** Sound starts early and then stops and
  starts: a second of speech takes about 1.2 s to make.
- The recogniser writes spoken numbers as words. Without the two sentences with
  numbers, errors are 1.6% and 1.3% (human: 1.6% and 4.4%).
- A 4-bit (Q4_K_M) talker was no faster and was misheard more: 8.6% and 9.8%.
  The 8-bit one is the one to use.
- **Memory** of the voice alone: 2.9 to 3.0 GB at most with the 8-bit talker
  (0.6 GB of it the mapped file), 2.4 to 2.5 GB with the 4-bit one.
- **Pieces.** The first is 2 frames. Later ones of 24 frames: 12 or 4 frames
  raised the real-time factor to 1.4 and 1.5, and 48 lowered it only to 1.18.
- Two voice processes at once ran at a real-time factor of 6: ggml's threads
  spin while they wait, and telling them to sleep doubled the time alone.

In the whole translator (`translate-bench`, `agree`), medians. The benchmark
counts the time the real voice takes to make its sound, and its silences:

| Recognition, voice | Direction | First sound | Text behind | Voice behind | Voice ends after the speaker | Real-time factor |
| --- | --- | --- | --- | --- | --- | --- |
| perfect, assumed | EN to ZH | 2.6 s | 1.9 s | 3.4 s | 3.8 s | 0.41 |
| perfect, real | EN to ZH | 2.8 s | 4.9 s | 9.2 s | 12.2 s | 1.64 |
| Qwen3-ASR, assumed | EN to ZH | 3.2 s | 3.8 s | 4.8 s | 5.3 s | 0.98 |
| Qwen3-ASR, real | EN to ZH | 3.3 s | 6.1 s | 10.6 s | 14.1 s | 2.12 |
| perfect, assumed | ZH to EN | 2.2 s | 1.8 s | 3.2 s | 3.8 s | 0.44 |
| perfect, real | ZH to EN | 2.4 s | 5.5 s | 11.2 s | 16.3 s | 1.89 |
| Qwen3-ASR, assumed | ZH to EN | 3.0 s | 3.7 s | 5.1 s | 6.3 s | 0.92 |
| Qwen3-ASR, real | ZH to EN | 3.1 s | 5.6 s | 11.3 s | 17.1 s | 2.20 |

**On this CPU the translator with its voice does not keep up with a speaker.**
Recognising and translating already take nearly all the time there is, and the
voice needs more than the whole of it again. The first sound still comes about
3 s in, but what follows falls further behind the longer someone talks. The
voice has to run beside the other two, on another chip or with much faster
kernels, before this is usable for speech of any length.

**The predictor in Q4_K.** `shrink_predictor.py` puts only the code predictor's
layers in llama.cpp's Q4_K (4 and 6 bits). Later runs, on the same kind of VM
when it was slower, so compare within this table only. 36 sentences each way
with the recogniser loaded beside the voice, then 12 with the voice alone:

| | 8-bit, English | Q4_K, English | 8-bit, Mandarin | Q4_K, Mandarin |
| --- | --- | --- | --- | --- |
| Errors, 36 sentences | 5.2% | 5.4% | 6.8% | 7.0% |
| Real-time factor, recogniser beside | 1.41 | 1.04 | 1.30 | 1.05 |
| Real-time factor, voice alone | 1.27 | 1.15 | 1.20 | 1.09 |
| First sound, voice alone | 0.43 s | 0.39 s | 0.41 s | 0.37 s |

It is understood as well and is faster, by about 10% alone and by 20 to 25%
with another model in memory, so it is the file to speak with. It is still not
reliably faster than real time. Q4_0 was tried and is not used: Mandarin errors
went from 5.4% to 15.2% (12 sentences). Your own voice with it: 2.9% and 1.9%
errors on 6 sentences each, none cut off.

**In the whole translator it makes no clear difference.** A later run, with the
recogniser of pull request 414 and both decoder files back to back, 12
sentences each way (`translate-bench`, real recognition, translation and voice):

| | EN to ZH, 8-bit | EN to ZH, Q4_K | ZH to EN, 8-bit | ZH to EN, Q4_K |
| --- | --- | --- | --- | --- |
| Real-time factor | 2.06 | 1.99 | 2.47 | 2.48 |
| First sound | 3.3 s | 3.4 s | 3.0 s | 2.8 s |
| Voice behind | 10.2 s | 9.5 s | 12.3 s | 13.2 s |

The differences are within what the same setup varies by from run to run. The
translator still does not keep up with a speaker on this CPU, and Q4_K does not
change that.

**Your own voice**, with the Base model, enrolled from a 7 s CC BY 4.0 FLEURS
recording, 6 sentences each way, the recogniser loaded beside it (which slows
the voice):

| | English | Mandarin |
| --- | --- | --- |
| First sound, median | 0.50 s | 0.48 s |
| Real-time factor | 1.58 | 1.66 |
| Word errors, character errors | 2.2% | 1.9% |
| Cut off as runaway, of 6 | 0 | 1 |

Only the speaker's 1,024 numbers are kept. An earlier run also gave the
recording's transcript and the sound's codes: the first sound took 3.3 s, it
ran slower, errors were higher and more phrases ran away, so that way is not
used. Whether it sounds like the speaker was not measured.

## Your own voice (designed, not built)

David's decision: off unless you turn it on, made on the device from a
recording you choose to make, never leaving your devices.

### Making it

1. Settings, Translate, **Use my voice**. Off in every new install. A line
   says what will happen: a short recording now, kept only on this device,
   used only to speak your translations, removed by Delete.
2. The app shows a sentence to read: a fixed part saying the recording is to
   make your voice, and a few words picked at random at that moment.
3. You press record and read it (about 10 s). The app's own recorder is the
   only source.
4. Qwen3-ASR hears it. If the random words are not what was shown, nothing is
   made and the recording is dropped.
5. The speaker encoder turns the recording into 1,024 numbers. The recording
   is zeroed. **The numbers are all that is kept**: no audio is ever written.
6. You hear a test sentence, and keep it or delete it.

### What the code allows

Built, in `tts` (the protocol is at the top of `tts.cpp`):

- A voice is made only from samples its caller sends: **nothing in it reads a
  voice or a recording from a file**, and it writes none. 3 to 30 s, at 24 kHz,
  and not near silence.
- It gives back the 1,024 numbers, speaks from them, and forgets them. Its
  copies of the recording are zeroed.
- An error never repeats what was sent.

To build with the app:

- Only a `Recording`, a type only the app's microphone recorder can make, is
  ever sent to enroll. It has no constructor from a path, a file, a message or
  bytes from elsewhere. There is no "import a voice".
- Enrolling runs in a voice process of its own that then ends, so what
  llama.cpp's encoder held of the recording goes with it.
- The kept numbers are one file in the app's own data folder, sealed with the
  device's key (app.md, the Android keystore). It is not in Commonty storage,
  so it is in no catalog, no sync, no box and no file history. The app has
  Android backup off.
- Each device makes its own. Nothing sends it to another of your devices, and
  a helper computer (translator.md, "Use my computer") is never given it: your
  voice is spoken on the device that made it, or the stock voice is used.
- **Delete**, one button, removes the file, stops the voice process and removes
  the Base model. There is nothing else to remove.
- Never in a log or a crash report.

The sound your voice makes does leave the phone, as sound: the other person
hears it, and could record it. The first-run line says they are hearing a
translation in a voice made to sound like you.

### Threats

| Threat | Met by | Test |
| --- | --- | --- |
| Someone else's voice is cloned from a file or a message | The engine reads no file; only a `Recording` from the microphone is sent to it | To write with the app: the type has no other constructor (a compile-fail test), and the app's commands take no path or bytes for a voice |
| Someone else's voice is cloned from a recording played to the phone | A sentence with random words, checked by recognition, at that moment | To write: a recording of another sentence, or with the wrong words, is refused |
| It is on by default | Off in every new install, and after Delete | To write: a fresh profile has no voice and speaks with the stock one |
| It leaves the device | One sealed file outside storage; never offloaded or backed up | To write: after making a voice, the storage catalog, the outgoing requests and the helper's requests hold none of it |
| It survives Delete | One file and one process | Engine, built: forgotten, it speaks no more (`check_tts.py`). To write: after Delete the file is gone and the process stopped |
| The recording is kept | Zeroed once the numbers are made; never written | `check_tts.py`: the voice program wrote no file. That the buffers are zero has no test |
| A voice or recording gets into a log | Errors say what was wrong, never what was sent | `check_tts.py` |
| Numbers that are not a voice crash it or are spoken | Exactly 1,024 finite numbers of a sane size; a refused one leaves no voice | `check_tts.py` |
| A thief of the unlocked phone speaks as you | The app's own lock; the voice says only translations of what is said to the microphone | To write: no command speaks arbitrary text in your voice |

Not met: someone who plays a good imitation of another person saying the
random words. Spoken consent cannot be proved by sound alone.

### Threats to the voice engine (built)

| Threat | Met by | Test |
| --- | --- | --- |
| What the other person said acts as the model's control marks | The angle brackets every mark is made of are removed, and the result is checked against the model's tokenizer | `tests/translate/check_tts.py`: marked text is spoken exactly as the same words without brackets |
| A runaway voice talks on and on | A longest length from the text's size; 600 bytes of text at most | `check_tts.py`: too long a phrase is refused. The length cap itself has no test: nothing makes the model run away on demand |
| A bad request stops the voice | One error line and it goes on | `check_tts.py` |
| One phrase bleeds into the next | The memory is emptied before each | `check_tts.py`: the same phrase sounds the same after another |

## Running it

```
python3 tests/translate/fetch.py <folder> --models tts,tts-own,asr,mt
cmake -S core/translate/native -B <out> -DLLAMA=<llama.cpp> -DCMAKE_BUILD_TYPE=Release
cmake --build <out> --target tts decoder_check
# llama-quantize is that source's own tool, built from it as usual
LLAMA_QUANTIZE=<llama-quantize> tests/translate/convert_tts.sh <out>/llama-src <folder>
M=<folder>/models N=Qwen3-TTS-12Hz-0.6B-CustomVoice
<out>/decoder_check $M/$N-Q8_0.gguf $M/mmproj-$N-f16.gguf
B=Qwen3-TTS-12Hz-0.6B-Base
python3 tests/translate/check_tts.py <out>/tts $M/$N-Q8_0.gguf $M/mmproj-$N-Q8_0.gguf \
    $M/$B-Q8_0.gguf $M/mmproj-$B-Q8_0.gguf <folder>/fleurs/wav/en-1521.wav
```

`llama.cpp` is the source inside llama-cpp-python 0.3.38's source package, as
for `mt`. The GGUF files are converted from Qwen's own weights: the app's
model list will need them hosted somewhere, which is open.

## Built and not yet

Built: the stock voices in both languages, sound in pieces, your own voice in
the engine, the patch and its check, the engine's checks, and the fetching,
converting and measuring.

Not yet: anything on a phone; the app (its recorder, its screens, the sealed
file and Delete); playing sound as it is made (the protocol returns times, not
sound); faster than real time.
