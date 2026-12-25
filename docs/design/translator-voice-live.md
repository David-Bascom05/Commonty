# The translator's voice, word by word

Status: a prototype, measured on a cloud computer on 2026-12-25. Nothing here
ships.
Part of the live translator (translator.md).

The wish: one utterance, fed each word as the translator settles it, sound out
in small pieces, a fall only at the real end, and a wait when a word is late.
A translated word should be heard 1 to 2 s after it was spoken; the text takes
about 1.4 s of that.

## The answer

- **It can be done with the model we have, and sounds the same to a
  recogniser.** Qwen3-TTS takes its text one token a frame. llama.cpp gives it
  the whole phrase first; our patch now also takes it in pieces.
- **It cannot run on the Pixel 9's CPU beside the translator.** It is slower
  than real time on four cores here, and it needs about 2.7 GB where the phone
  has about 1 GB to spare.
- So the phone's own voice in pieces stays. A running voice of our own needs
  either a far smaller model, which David has to allow (below), or a GPU much
  faster than this one.

## Fed word by word

Text token *i* is added to frame *i* (80 ms). Words take three or four frames
each to say, so the model is through the known text long before it has said it.
What the frames are given then decides everything. 24 FLEURS sentences, 12 each
way, in pieces every 480 ms (one and two English words in turn, two Mandarin
characters), heard again by Qwen3-ASR:

| What a frame gets when there is no new token | EN wrong | ZH wrong | |
| --- | --- | --- | --- |
| (the whole phrase first, as before) | 6.9% | 5.4% | |
| Nothing is made: wait for the word | 6.5% | 7.6% | 370 stops inside the sentences: a frame for each token is too little to say it |
| The model's "no text" token | 95.5% | 96.1% | noise |
| The same, up to 3 frames a token | 96.7% | | noise |
| **The end of the text; read again when more comes** | **5.3%** | **6.6%** | no stop |

The last way is the one built. The voice says what it has as if that were the
end. When more text comes, the talker's memory goes back to the frame where
the text ran out, the frames already made are read again with the new tokens
in their places, and the same utterance goes on. Sound already given is never
taken back, and the sound decoder is never reset. Reading again costs 4 to 8%
of the computing.

- **A late word** is waited for only when the voice has said all it has: it
  then stops as at an end, and goes on in the same utterance. In these runs
  that never came to pass, because the voice was always still speaking.
- **The real end** is the model's own end. No ear has judged the fall there,
  nor whether a slight fall can be heard where the voice had to go back.
- **It speaks longer.** The English took 110 s as whole phrases, 136 s with
  the same text open but all there at once, 150 s word by word; the Mandarin
  92, 96 and 124 s. A voice that has to keep up with a speaker can spare none
  of this.
- **It begins with silence**, 0.44 s in English and 0.22 s in Mandarin, which
  would have to be cut.

## Time and memory

This computer: 4 cores of a Xeon at 2.3 GHz without a GPU, which reads memory
at 31.5 GB/s on four threads and 8.5 on one. Real-time factor: the time to make
the sound over its length; under 1 keeps up. Two sentences each but the first
two rows (six), nothing else running:

| Code predictor | Threads | Whole phrase | Word by word | First piece of sound, word by word |
| --- | --- | --- | --- | --- |
| 8 bits | 4 | 2.42 (6 sentences) | 2.68 (6 sentences) | 0.51 s |
| 8 bits | 4 | 2.63 | 2.73 | 0.80 s |
| 4 and 6 bits | 4 | | 2.24 | 0.67 s |
| 4 and 6 bits | 3 | | 2.76 | 0.82 s |
| 4 and 6 bits | 2 | | 3.68 | 1.07 s |
| 4 and 6 bits | 1 | | 5.93 | 1.37 s |

The first piece is two frames, from the moment the first word is there.

- **The computer matters as much as the code.** Three days earlier a cloud
  computer of the same description ran the whole phrase at 1.20 to 1.27
  (translator-voice.md), and the same program, unchanged, now takes 2.5 times
  the sound's length. Even the better figure does not keep up.
- **On the Pixel 9** (an estimate, not a measurement): the listener keeps one
  big core, the translator is on the GPU and shares the memory, so the voice
  would have at most three big cores. Nothing above suggests it would keep up;
  I expect two times real time or worse. On the phone's GPU it was found 3.7
  times too slow (translator-live.md).
- **Memory:** the running program held 2.7 GB. The translator leaves at least
  1,073 MB of the phone free.

## Against the phone's voice in pieces

The phone's figures are from translator-live.md (Pixel 9); ours from here.

| | Phone voice, in pieces | Qwen3-TTS, word by word |
| --- | --- | --- |
| First sound after it has text | 0.08 s | 0.5 to 0.8 s of computing here, plus its opening silence |
| Keeps up | yes | no |
| Memory | the phone's own | 2.7 GB |
| Stops between pieces | yes, one utterance each | none |

A running utterance would not remove most of the delay measured with the
phone's voice. Of the time after a translation is final, collecting a piece is
0.3 s; waiting behind the piece before is 0.56 to 0.87 s and saying the words
before in the same piece 0.55 to 0.66 s, and both come from how long speech
takes, whoever speaks it.

## Models David would have to allow

Looked up on Hugging Face on 2026-12-25; none was downloaded or measured. None
is known to take text while it speaks, so each would be "short phrases with a
look ahead", not one running utterance.

| Model | Languages | Licence | Size of the weights | What else it takes |
| --- | --- | --- | --- | --- |
| Kokoro-82M v1.1-zh | English, Mandarin | Apache-2.0 | 127 MB (the 8-bit ONNX export) | ONNX Runtime, which the app has, built with more operators; a step from text to sounds with its dictionaries (misaki, MIT). The usual fallback, espeak-ng, is GPL-3 and must stay out |
| MOSS-TTS-Nano 100M | many, Mandarin and English | Apache-2.0 | 671 MB (its ONNX export), and its audio tokenizer besides | ONNX Runtime with more operators; SentencePiece |
| KittenTTS nano | English only | Apache-2.0 | 24 MB | a step from text to sounds |

I would try Kokoro first: it is the smallest that speaks both languages.

## The prototype

- `core/translate/src/voice.rs`: the `Voice` trait, and `Mouth`, which follows
  the engine's events and gives a voice each final word once, holding back an
  English word that may still grow. The player pulls the sound as it needs it,
  so the voice is never far ahead of what has been heard; a voice that ran
  ahead would have finished, and fallen, before the next word came.
- `core/translate/native/voice/speak.cpp`: that voice over llama.cpp, as a
  program. It leaves out the opening silence. The app would need it as a
  library like the translator's, and the member's own voice (pull request 412)
  is not in it.
- `core/translate/examples/speak_live.rs`: writes six samples, three
  sentences each fed word by word and in pieces.

The samples are on a clock on which computing takes no time, so they are what
a fast enough device would sound like, **not this computer or a phone**. "In
pieces" is the same model standing in for the phone's voice.

| Sample | Word by word: first sound, end | In pieces: first sound, end |
| --- | --- | --- |
| English, last word at 6.2 s | 0.0, 10.3 s | 1.0, 13.2 s |
| Mandarin, last word at 7.2 s | 0.0, 7.9 s | 1.5, 9.8 s |
| English with a word 4 s late, last at 8.8 s | 0.0, 11.5 s | 0.0, 12.3 s |

Qwen3-ASR read all six back as written, but for one word in the third in
pieces.

**Mandarin that just stops makes the model babble.** Two of four pieces cut in
mid-sentence ran to their longest (9.8 s for 8 characters), with pull request
412's program too; with a mark at the end all four took 2.3 to 3.1 s. `Mouth`
closes a Mandarin line that ends without one.

## Reproducing this

llama.cpp as in llama-cpp-python 0.3.38's source package, with
`core/translate/native/voice/llama/qwen3tts.patch`; models from pull request
412's `fetch.py`, `convert_tts.sh` and `shrink_predictor.py`; then
`tests/translate/voice/` (`make_in.py`, `probe.cpp`, `score.py`). The rows
"nothing is made", "no text" and "up to 3 frames" came from earlier forms of
the probe and the patch, which are not kept. The prototype:
`cmake -S core/translate/native/voice`, then `tests/translate/voice/check.py`
with the program and the models, and the line at the top of `speak_live.rs`.
