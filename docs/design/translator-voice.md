# The translator's voice

Status: the stock voices run on a Linux computer (Built and not yet, at the
end). Your own voice is designed here and not built. There is no screen, and
nothing has run on a phone. Part of the live translator (translator.md).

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

`decoder_check` shows the first: 200 frames of made-up codes, decoded in
batches of 1, 3, 4, 12, 29, 30, 54 and 71 and compared with batches of 72.
With 16-bit decoder weights every difference is 64 dB or more below the sound.
Unpatched, the same run gives -0.2 to 21 dB.

What is left is rounding: the CPU's attention kernel changes the last bit with
the number of frames. With 8-bit decoder weights ggml also rounds each layer's
input to 8 bits, so that bit becomes about 30 dB of the model's own
quantisation noise, in whole batches as much as in pieces.

## Measured

Linux, 4 virtual cores of a 2.3 GHz Xeon, CPU only; development figures, not
the phone's. 12 FLEURS sentences each way. 8-bit talker and decoder, 4
threads, nothing else running except where said.

| Stock voice, a sentence at a time | English | Mandarin |
| --- | --- | --- |
| First sound, median (worst) | 0.37 s (0.81 s) | 0.38 s (0.76 s) |
| Real-time factor | 1.30 | 1.25 |
| Silence inside a sentence if played as made, median | 4.4 s | 3.0 s |
| Misheard by Qwen3-ASR: word errors, character errors | 8.2% | 6.9% |
| The same, for the human recordings of the sentences | 2.4% | 4.4% |

- **It is not faster than real time.** Sound starts early and then stops and
  starts: a second of speech takes 1.25 to 1.3 s to make.
- The recogniser writes spoken numbers as words. Without the two sentences with
  numbers, errors are 2.6% and 3.1% (human: 1.6% and 4.4%).
- A 4-bit (Q4_K_M) talker was understood about as well and ran about as fast.
- **Memory** of the voice alone: about 1.8 GB loaded and 3.0 GB at most with the
  8-bit talker; 1.3 GB and 2.2 to 2.3 GB with the 4-bit one.
- **Pieces.** A first piece of 2 frames gives the sound in about 0.4 s; 4 frames
  take 0.6 to 0.75 s, 8 frames 1.2 to 1.4 s. Smaller later pieces cost speed.
- Two voice processes at once ran at a real-time factor of 6: ggml's threads
  spin while they wait, and telling them to sleep doubled the time alone.

In the whole translator (`translate-bench`, perfect recognition, `agree`),
medians, with the assumed voice run again on the same computer:

| | First sound, assumed | measured | Voice behind, assumed | measured | Voice ends after speaker, assumed | measured |
| --- | --- | --- | --- | --- | --- | --- |
| EN to ZH | 2.6 s | 2.9 s | 3.4 s | 5.9 s | 3.8 s | 7.8 s |
| ZH to EN | 2.1 s | 2.3 s | 3.2 s | 8.4 s | 3.7 s | 15.5 s |

The voice falls behind because it speaks more slowly than was assumed: over
whole sentences 473 ms a word of English (assumed 350), 227 ms a Mandarin
character (assumed 220), and each short phrase is spoken on its own. The
benchmark does not yet count the time the voice takes to make its sound after
it starts, or the silences that causes, so the real lag is longer still.

**Your own voice**, measured with the Base model and a 5 s CC BY 4.0 FLEURS
recording, 6 sentences each way, the recogniser loaded but idle:

| What is kept from the recording | First sound | Real-time factor | Errors | Cut off as runaway |
| --- | --- | --- | --- | --- |
| The speaker's 1,024 numbers | 0.49 s, 0.50 s | 1.51, 1.48 | 2.2%, 1.5% | 0, 1 |
| Those, the sound's codes and its words | 3.3 s, 3.2 s | 1.69, 1.59 | 3.0%, 4.5% | 2, 5 |

(English, Mandarin.) So only the numbers are kept. The first phrase takes about
1 s while the recording is read. Whether it sounds like the speaker was not
measured.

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

- The engine's way to make a voice takes a `Recording`, a type only the app's
  microphone recorder can make. It has no constructor from a path, a file, a
  message or bytes from elsewhere. There is no "import a voice".
- `tts --speaker FILE` exists for measuring, in the benchmark's program only.
  The app links the engine and not that program's flags.
- The kept numbers are one file in the app's own data folder, sealed with the
  device's key (app.md, the Android keystore). It is not in Commonty storage,
  so it is in no catalog, no sync, no box and no file history. The app has
  Android backup off.
- Each device makes its own. Nothing sends it to another of your devices, and
  a helper computer (translator.md, "Use my computer") is never given it: your
  voice is spoken on the device that made it, or the stock voice is used.
- **Delete**, one button, removes the file, zeroes the copy in memory, stops
  the voice process and removes the Base model. There is nothing else to
  remove.
- Never in a log, a crash report or an error message.

The sound your voice makes does leave the phone, as sound: the other person
hears it, and could record it. The first-run line says they are hearing a
translation in a voice made to sound like you.

### Threats

| Threat | Met by | Test (to write with the app's code) |
| --- | --- | --- |
| Someone else's voice is cloned from a file or a message | Only a `Recording` from the microphone recorder can make a voice | The type has no other constructor (a compile-fail test); the app's commands take no path or bytes for a voice |
| Someone else's voice is cloned from a recording played to the phone | A sentence with random words, checked by recognition, at that moment | A recording of another sentence is refused; one with the wrong words is refused |
| It is on by default | Off in every new install, and after Delete | A fresh profile has no voice and speaks with the stock one |
| It leaves the device | One sealed file outside storage; never offloaded or backed up | After making a voice, the storage catalog, the outgoing requests and the helper's requests hold none of it |
| It survives Delete | One file, one copy in memory, one process | After Delete the file is gone, the buffer is zero and the next phrase is the stock voice |
| The recording is kept | Zeroed once the numbers are made; never written | The buffer is zero after making, and on every failure; no new file holds audio |
| A thief of the unlocked phone speaks as you | The app's own lock; the voice says only translations of what is said to the microphone | No command speaks arbitrary text in your voice |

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
python3 tests/translate/fetch.py <folder> --models tts,asr
cmake -S core/translate/native -B <out> -DLLAMA=<llama.cpp> -DCMAKE_BUILD_TYPE=Release
cmake --build <out> --target tts decoder_check
tests/translate/convert_tts.sh <out>/llama-src <folder>
M=<folder>/models N=Qwen3-TTS-12Hz-0.6B-CustomVoice
<out>/decoder_check $M/$N-Q8_0.gguf $M/mmproj-$N-f16.gguf
python3 tests/translate/check_tts.py <out>/tts $M/$N-Q8_0.gguf $M/mmproj-$N-Q8_0.gguf
```

`llama.cpp` is the source inside llama-cpp-python 0.3.38's source package, as
for `mt`. The GGUF files are converted from Qwen's own weights: the app's
model list will need them hosted somewhere, which is open.

## Built and not yet

Built: the stock voices in both languages, sound in pieces, the patch and its
check, the engine's checks, the fetching, converting and measuring.

Not yet: anything on a phone; your own voice (only measured through the
benchmark's flag); the app; playing sound as it is made (the protocol returns
times, not sound); faster than real time.
