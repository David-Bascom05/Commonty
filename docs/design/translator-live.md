# The translator on the phone: delay, conversation, speech

Status: measured on David's Pixel 9 (Tensor G4, Android 16) on 2026-12-22,
from a shell, without an app. Nothing here ships yet. Part of the live
translator (translator.md).

## What runs where

```
 microphone ─► X-ASR, one stream, never cut ─► its words, cut ─► translator ─► screen
               one A720 core                    into segments     GPU
```

- **The sound is never cut.** A streaming recogniser is worst at a beginning.
  Starting it afresh at every pause gave 35.3% errors on half an hour of real
  conversation; one unbroken stream over the same sound gives 18.7%
  (`session::Follower`).
- **It holds for half an hour.** Live on the phone, 30 minutes: 19.0% errors,
  a word's translation solid 0.95 s after the word was written (90th
  percentile 1.5 s, at most 3.5 s; the longest wait for new words 5.0 s). By
  minute the median stays between 0.85 and 1.05 s, and errors do not grow:
  13.4% in the first five minutes, 15.7% in the last. The skin settled near
  41 C and reached 41.5 C.
- **Without a charger it draws 764 mA**, measured over 12 minutes with the
  screen on: about 17% an hour of this phone's battery (4,393 mAh when full).
- **Memory is the narrow place** (below). Free memory fell to 269 MB once in
  that half hour, under the 300 MB we want to leave to the rest of the phone.
- **Only its words are cut**, at a pause, at a mark once a segment is long, or
  at 48 words (or characters).
- **A line also ends where the language changes**, however short the pause: the
  answer is the other person's. Before (2026-12-29), a line ended only after
  0.64 s of silence with no words, and people answer sooner: of answers after
  0 to 0.8 s, one line often held both, on one side of the screen. On 36
  recordings, three pairs of voices both ways, gaps of 0 to 1.2 s:

  | Middle speaker's words on their own side | gap 0 to 0.8 s, before | now | 1.2 s |
  | --- | --- | --- | --- |
  | Mandarin between English | 29 to 63% | 38 to 72%, all that was heard | 72% |
  | English between Mandarin | 0% | 64 to 100%, all that was heard | 100% |

  After Chinese, one or two words in Latin letters may be a name in it: they
  wait for the next word, a third one makes them an answer. A sentence's end
  before them does at once. What is not mended: an answer with no gap at all is
  partly not heard, as the recogniser stays with the first language for a moment.
- **In a noisy place** (2026-12-29). Four talks of 55 s, two English and two
  Mandarin, with a café or a restaurant mixed in (DEMAND, CC BY 4.0, which of its places
  told by the set's order), so many dB under the voice:

  | Noise | words wrong, English | Mandarin | sentences whose line never ended, of 28, before | now |
  | --- | --- | --- | --- | --- |
  | none | 6% | 3% | 0 | 0 |
  | 20 dB under | 10 to 13% | 4% | 0 to 2 | 0 |
  | 10 dB under | 17 to 19% | 14 to 17% | 23 | 2 |
  | 5 dB under | 30 to 33% | 37 to 41% | 24 | 4 |
  | as loud | 57 to 62% | 72% | 24 | 13 to 15 |

  - *Mended:* a line ended only in silence, and in a café there is none: whole
    minutes were one line, and its last words were not made final. It ends now after 1 s
    without words too. 0.8 s cuts slow talk in quiet (26 lines instead of 16).
  - *Mended:* where voices hardly stand out for 10 s, the talk says to move the
    phone closer. Half as far is about 6 dB: from a third of the words wrong to a
    sixth. It came after 12 to 16 s in all four talks at 5 dB, in the two Mandarin
    ones at 10, in none at 20 or in quiet, and twice in one of four real meetings.
  - The noise is not taken for words: 30 s of either place alone, none.
  - *A voice at the next table* is taken for words, mostly in the talk's own
    pauses: 20 dB under, 20% wrong in English and 11% in Mandarin; 10 dB
    under, 50 and 73%. Leaving out what is much quieter than the
    talk was tried: at 18 dB it gains nothing, and at 16 it already takes words from a
    person who speaks 10 dB lower than the other (29% wrong instead of 23%).
    Not built. It needs a voice print, which is a new model.
  - Filtering the noise out first (a Wiener filter) was tried: no gain. Not built.
  - What a phone's own microphone processing does to this is not measured.
- **What is typed into a talk goes between two of its translations.** On four
  cores of a computer, 30 s of read English with three things typed: they were
  translated in 1.2 to 2.4 s, and the spoken words came 0.14 s later (median
  1.10 s instead of 0.96 s, once each); none was lost. Not measured on a phone.
- **A pause is silence in which no words come either.** By loudness alone a
  quiet voice across the table counted as silence, and each new word was cut
  off by itself. Ten minutes of the talk, live on a laptop: 204 pieces became
  118, those under 5 characters 69 became 5, and the translation went from
  COMET 66.8 to 70.6 (+3.8, 95% range +1.9 to +6.1) and BLEU 19.2 to 23.5, for
  20 ms more delay. On the phone the same: 201 pieces became 116, COMET 66.5
  became 70.8 (+4.2, +2.5 to +6.2); a word's translation is solid 1.01 s after
  it is written instead of 0.95 s, 1.83 s instead of 1.52 s for the slowest
  tenth. Before this, half the hearing errors had not made the
  translation any better (COMET 66.0 with the sound cut and uncut). The
  yardstick is the same translator's work on whole sentences of the true
  transcript, not a person's.
- **Solid words are never taken back.** Words still open are not shown: with
  only the likely ones shown, 18 to 30% of them changed, to gain 0.3 to 0.5 s.

## What the times leave out

"Solid after 0.95 s" starts where the sound given to the listener stood when
the text handed to the translator first held the word, and stops when its
translation is final. The listener's computing is in it; its wait for enough
sound to know the word is not. Nor are the microphone, the screen's drawing or
Bluetooth: the sound is a recording fed in at real speed. A translated word is
matched by its share of the line, not by its meaning.

On an English meeting whose words have known times (AMI ES2004a, 613 moments)
the same moments give:

| | Median | Slowest tenth |
| --- | --- | --- |
| Our clock | 0.99 s | 1.91 s |
| From the end of the spoken word | 1.68 s | 2.59 s |

The Mandarin talk has no such word times; with the 0.44 s below it is about
1.4 s, an estimate.

**The whole path as the app has it**, five minutes each way on the Pixel 9: the
engine in one process, the phone's own voice in another, following the engine's
events live by the rule under "The spoken output". From the end of the spoken
word, median and slowest tenth:

| | Mandarin to English | English to Mandarin |
| --- | --- | --- |
| Read, every word | 1.8 / 3.0 s | 2.0 / 3.3 s |
| Read, the newest word each time words became final | 1.4 / 2.4 s | 1.6 / 2.6 s |
| Heard, every word | 2.9 / 4.9 s | 3.8 / 6.1 s |

0.44 s of each Mandarin figure is estimated. The playing was counted, not
sounded. No word was left as text only, no sound was lost, and it was never
said to be behind. It took 1.65 to 1.7 GB when loaded and up to 2.2 GB in use,
and left at least 1,073 MB free; the skin reached 38.9 C.

## The plan for one second

From a word said to its translation on the screen, live on the phone, ten
minutes of the talk, with the new cutter and all weights in 4 bits. These are
medians of each step, so their sum is not exactly the median of the whole:

| Step | Now | At best | What it would take |
| --- | --- | --- | --- |
| 1. The listener writes the word | 0.44 s | 0.28 s | Its 160 ms version. It hears a little worse (7.6 to 8.5%, 41.3 to 44.8%, 25.0 to 26.7% on three meetings) and needs 0.9 instead of 0.34 to 0.4 s of a core a second |
| 2. It computes that | 0.12 s | not known | A second core; not tried |
| 3. Waiting for the words that confirm it | 0.48 s | 0.02 s | Knowing at once which words will stay |
| 4. The translator's step | 0.31 s | 0.18 s | One batch and no token after it; 0.18 s is that batch as measured with today's larger weights |
| Sum | 1.35 s | 0.60 s or less | |

Microphone and screen come on top, 0.1 to 0.2 s estimated; a shell cannot
measure them.

- **Step 3 is the largest and is caution, not computing.** A word is shown when
  two translations in a row agree, and the next one is only made when the
  listener writes again, every 480 ms. The right word already stood there a
  median 0.46 s earlier (1,616 words); for 24% of them no earlier.
- **It is also the slowest tenth** (1.8 s and more after the word was written).
  96% of those words waited for two translations to agree; the piece's end
  accounts for 4%, and the piece is hardly longer (18 characters against 16).
  They needed three more blocks of sound, 1.44 s, where the others needed one:
  70% of them became solid at the fourth translation or later.
- **No simple rule finds the words that stay.** Showing all but the last word
  at once is 0.40 s faster, but 18% of those words differ from what stands
  there in the end. Holding back two gains nothing. The translator's own
  certainty (`--sure`) was faster and clearly worse.
- **Shorter steps alone cost quality.** On read sentences today's rule at
  240 ms instead of 480 is 0.5 to 0.8 s faster and loses 3 to 4 COMET, because
  two translations so close together agree too easily.

In this order, each measured on the talk by COMET and by the slowest tenth:

1. **A limit on the disagreement** (built): after the third translation the
   word is shown as it stands. Ten minutes of the talk, live on a laptop, once
   with and once without: of the moments at which words appear, the slowest
   tenth came after 1.06 s instead of 1.51 s, the median stayed (0.56 and
   0.58 s), and the longest wait for new words fell from 3.6 to 1.5 s. Counted
   by word the slowest tenth hardly moved (1.06 and 1.09 s): the late moments
   bring few words. It costs a little quality: COMET 70.3 against 71.2 (-0.9,
   95% range -1.5 to -0.3). Not yet measured on the phone.
2. **Confirm sooner, but not more easily** (measured, not worth it): the
   160 ms listener, with agreement counted over 480 ms of sound. Ten minutes
   each of four meetings (ES2004a, IS1009b, two of AISHELL-4) with the app's
   own cutter, rule and translator; the phone's computing times are put in
   (translation batch 0.18 s, 0.065 s a token), so the delays are calculated.
   Median / slowest tenth, from the end of a word:

   | Listener | Written | Final | Words misheard | Final, but other than the whole line's translation | Translator at work |
   | --- | --- | --- | --- | --- | --- |
   | 480 ms, sound in steps of 240 ms | 0.91 / 1.66 s | 2.10 / 3.33 s | 16.3% | 42% | 52% |
   | 480 ms, steps of 80 ms, final too once 480 ms bring no new words | 0.83 / 1.56 s | 1.95 / 3.06 s | 16.3% | 43% | 52% |
   | 160 ms, two in a row agree | 0.68 / 1.35 s | 1.51 / 2.47 s | 18.8% | 59% | 74% |
   | 160 ms, agreement over 480 ms | 0.69 / 1.37 s | 1.89 / 2.95 s | 18.8% | 46% | 74% |

   The second row gives nearly all of it without a new model. Of its two
   parts the smaller step is built. Alone it has words written 0.08 s sooner,
   and final after 1.88 / 3.28 s instead of 1.97 / 3.55 (ES2004a) and
   1.94 / 3.23 s instead of 2.00 / 3.32 (AISHELL-4). The 160 ms listener also
   takes 2.3 times the processor. It is the official one, made 8-bit here; the
   official 480 ms one hears as well as ours (16.2%), so the difference is the
   block's.
3. **A small judge of which words stay**, trained on our own logs: each
   translation and what became of it. Half of step 3's gain is 0.23 s.
4. **The translator's step** (built): what is final does not wait for the
   tokens after the batch. The draft's check settles it, so it is sent then,
   and the same words are final after each step as before. At a line's end each
   word is sent as it is made. The real translator over four minutes of a
   meeting each way, on a cloud machine's CPU: 70% of the words that became
   final in the talk were known right after the batch into Mandarin, 81% into
   English, and a word was final after about 0.65 of the time into the step it
   took before (all words, line ends included). On the phone, whose step is 0.31 s and its
   batch 0.18 s, that would be about 0.1 s; not measured there. Making 1
   token after the batch instead of 3 leaves nearly half fewer words final
   before the line ends; making 6 gives 7% more or none, in longer steps.

If 3 and 4 give this, 1.35 becomes about 1.0 s, before microphone and screen.
None of it is certain; 3 needs training and is the one that decides.

## A translator trained for unfinished sentences

An adapter on the same model (piece by piece, then rewarded by COMET less a
penalty for waiting). 60 read sentences each way, perfect recognition,
computing free; the delay is a word said to its translation solid:

| | ZH to EN: delay, COMET, MetricX | EN to ZH: delay, COMET, MetricX |
| --- | --- | --- |
| Today's rule, 240 ms | 0.90 s, 80.4, 3.39 | 1.28 s, 83.5, 3.16 |
| Trained | 0.93 s, 82.3, 2.58 | 1.02 s, 85.7, 2.39 |
| Today's rule, 480 ms | 1.65 s, 84.5, 1.84 | 1.74 s, 86.8, 2.22 |

(MetricX: lower is better; the training never saw it.)

- **At one second it beats today's rule**, in both directions and by both
  judges, sentence by sentence (95% ranges above zero). BLEU disagrees: 13.4
  against 14.3, and 31.6 against 32.3.
- **On conversation it is worse, so it is not used.** Ten minutes of the talk,
  live: COMET 64.3 against 70.6 (-6.3, 95% range -10.3 to -3.0), though a word
  shows 0.11 s after it is written instead of 0.59 s on a laptop. It learned
  from single sentences. The yardstick here is today's model's own work, which
  favours today's rule by an unknown part.
- A second one, rewarded for longer and without AliMeeting, is no better: into
  English 81.8 and 3.15 at 1.00 s, on the talk COMET 61.8. While it was
  rewarded it learned to speak earlier, not better.
- **AliMeeting is not needed for it.** Trained without it, before the reward
  stage: 82.2 at 1.17 s against 80.6 at 1.02 s, and 87.5 against 87.2 at
  1.61 s.
- Showing the translator the piece before does not help (COMET -0.5, 95% range
  -1.5 to +0.5).

## Memory

What each takes from the rest of the phone, loaded and waiting: translator
1,601 MB, listener 226 MB, speaker model 49 MB. Android's own AICore (Gemini
Nano) may hold about 3 GB beside them, and on David's phone it did.

The translator's part, from the engine's own list of its buffers (read on a
laptop GPU with the same layout):

| | MB |
| --- | --- |
| Weights, 1,076 in the file | 1,290 |
| KV cache, 1,024 tokens | 64 |
| Working buffer | 32 |
| Scores of a batch, copied to the CPU | 32 |

- About 180 MB of the phone's 1,601 are not in that list and not explained
  yet.
- **The fast layout costs 214 MB.** It keeps 6-bit weights in 9 bits (364 to
  499 MB) and 4-bit ones in 5 (711 to 790 MB).
- **All weights are in 4 bits from now on** (`llama-quantize --pure`, decided
  2026-12-23). It should save about 222 MB, not only the 120 MB by which its
  file is smaller; worked out, not measured. On 60 sentences each way it costs little or
  nothing (whole sentences: COMET 86.7 against 86.5 into English, 90.2 against
  90.3 into Mandarin; MetricX, lower is better, 1.49 against 1.46 and 1.30
  against 1.27; live, 1.97 against 1.84 and 2.50 against 2.22). Ten minutes of
  talk live on the phone: COMET 70.9 against 70.8, a step 308 ms instead of
  348, solid after 0.95 s instead of 1.01 s.
- There is no draft model to leave out: the draft is the last translation. A
  context of 256 tokens saves 48 MB.
- Weights read from the mapped file instead of a copy: the phone's driver
  offers it (VK_EXT_external_memory_host) and the engine has the code, switched
  off. The file would have to be stored in our layout. Whether the driver then
  lets Android take those pages back is not tested.

## The engine inside the app

`core/translate` is a library that runs in the app's own process: `load`,
`start`, `feed`, `stop`, `unload`, and one channel of events (`engine.rs`).

- **The translating half is built.** ggml with our patches is one library of
  ours with three C functions (`core/translate/native`), opened when a talk
  first needs it, so an app without the models never loads it.
- **Baseline ARM code only.** An app has one build for every phone, so the CPU
  part assumes nothing beyond arm64; the work is the GPU's.
- **The listening half** is one library of ours too (`native/listen.cpp`): the
  sound's features, the X-ASR model in 480 ms pieces and the words, over ONNX
  Runtime. How the model is fed follows sherpa-onnx, whose notice stays in the
  file. Against sherpa-onnx itself on a laptop, the same sound and model:

  | | Ours | sherpa-onnx 2.0.4 |
  | --- | --- | --- |
  | Mandarin, 30 minutes, characters wrong | 19.64% | 19.67% |
  | English meeting (AMI ES2004a), 10 minutes, words wrong | 22.76% | 22.53% |
  | Seconds of one core, for those 40 minutes | 180 | 181 |

  On the Pixel 9 the finished library heard the same English meeting with
  22.87% of the words wrong, at 0.14 to 0.15 s of one core for each second of
  sound. It takes about 235 MB and gives back all but 40 MB when closed; a
  second opening did not add to that by more than 3 MB.

  Live on the Pixel 9 beside the translator for 30 minutes: 3,773 runs of the
  model, one for every 480 ms of sound, median 113 ms, two over 240 ms (the
  slower, 277 ms, closed the recording), none over 480 ms. While sound came it
  was never more than 286 ms behind, no later at the end than at the start,
  and no sound was missing. Words were solid after 0.96 s (median), 1.51 s for
  the slowest tenth; the phone's skin reached 41.2 C.

- **ONNX Runtime is built from source**, 1.32.0, with only the operators this
  model uses and without the part that reports to Microsoft, which their own
  Android build has switched on. `native/offline.sh` looks at the finished
  library: our three functions and nothing else exported, no call that opens a
  connection or starts a program, no address. The check `translate-listen`
  fails if a new version brings one back.
- **Nobody is told apart in version 1.** The interface has no such option; what
  was measured is under "Who speaks".
- The screens are built on the stand-in (feature `stand-in`), which keeps the
  same contract tests.
- **`unload` gives the memory back.** On the Pixel 9, twice in each of
  two runs: loaded in 7.8 to 10.0 s, all but 105 to 122 MB given back, and the
  next talk worked.
- **The models are a pack** (`pack.json`): five files, 1.18 GB, each with its
  size, hash and licence. Where it is downloaded from is not decided.

## What the app has to do

- **Hold the phone awake itself.** With the screen off Android froze our
  programs again and again, so a run from a shell stops being live.
- **A foreground service of type `microphone`**, with the permissions
  FOREGROUND_SERVICE, FOREGROUND_SERVICE_MICROPHONE and RECORD_AUDIO, the last
  granted by the person, and its notification while it runs.
- **Started from the front.** The microphone may only be used while the app is
  in use, so Android 14 and later refuse to create this service from the
  background; starting it from a notification or a widget is allowed. It cannot
  start with the phone.
- For Google Play the type has to be declared in the Play Console.
- **A voice only if the phone lists it as installed and as offline**, checked
  before the first word. On 2026-12-23 four Mandarin lines given to a voice
  listed as not installed were followed by the phone listing it as installed a
  minute later, so asking for speech can start a download. Without an installed
  voice for the language the switch says so and leads to the phone's own voice
  settings.
- **Wake the voice when a talk starts**, silently: its first Mandarin sound
  took 0.84 s and later ones 0.12 to 0.13 s (medians).

Source: developer.android.com, "Foreground service types" and "Restrictions on
starting a foreground service from the background", read on 2026-12-23. Not
tried: a shell cannot start such a service.

## People talking over each other

Half an hour of a two-person conversation, a microphone on the table
(AliMeeting, CC BY-SA 4.0). Each character of the transcript is matched with
what one unbroken stream of the small recogniser heard:

| Said | Share of the characters | Wrong | Share of all errors |
| --- | --- | --- | --- |
| alone | 53% | 7.7% | 22% |
| alone, under 1.5 s | 12% | 12.1% | 8% |
| talked over in part | 17% | 15.7% | 15% |
| talked over for more than half | 18% | 59.0% | 56% |

Where people talk over each other, words are mostly missing (54.8 of the
59.0%), not wrong: the recogniser writes down one of the two. So it needs to
be told whom to write down, twice.

Three ways, from the least to the most work:

| | What it is | For | Against |
| --- | --- | --- | --- |
| A filter in front | A small network that keeps one voice, given its print; the recogniser runs once for each voice that speaks | The recogniser stays as it is. Google's VoiceFilter-Lite does this in 2.2 MB on a phone (arXiv 2009.04323) | It distorts; a recogniser not trained on its output can get worse where nobody overlaps |
| A recogniser told whom to follow | The voice print, or who speaks when, goes into the recogniser's encoder | One model, no distortion, works in a stream (arXiv 2506.22646) | Our recogniser has to be trained for it |
| One recogniser that writes two lines | Trained to write both voices at once | One pass for two people | The most training; more than two people do not fit |

- **The voice print is the key to the first two**, so B's model should be the
  one they are given: CAM++ (Apache-2.0, 28 MB), or whichever print a ready
  filter was trained with.
- **It only has to run while two people speak**, about a third of the
  conversation above, so its cost is paid for that part only. The second pass
  of the recogniser costs 0.15 s of one core for a second of speech.
- **Data that may be used.** Mandarin conversation: AliMeeting, AISHELL-4 (both
  CC BY-SA 4.0). Voices to mix ourselves: AISHELL-3 (Apache-2.0), CN-Celeb
  (CC BY-SA 4.0), LibriSpeech (CC BY 4.0); noise: MUSAN (CC BY 4.0). Not
  usable: MagicData-RAMC (non-commercial, no derivatives).
- **What perfect separation would win.** The same recogniser on one person's
  own headset misses or mishears about 7% of his words where he is talked over
  for more than half the time, against 59% from the table. Overall errors would
  fall from 18.7% to roughly 9 to 10%.
- **What a ready filter wins.** WeSep's BSRNN (not causal, 115 MB, its weights'
  licence unconfirmed, so for measuring only) was given ten seconds of each
  person's voice and ten minutes of the table's sound, then the same
  recogniser. Against one person's own transcript, all errors fall from 82.0 to
  58.7% and from 99.2 to 54.8%. That is not enough: where he is talked over for
  more than half the time, the other person's words still come through (added:
  166 to 116% and 174 to 78% of his characters). It takes 0.32 to 0.35 s for a
  second of sound and person on five laptop threads.
- **More microphones.** The Pixel 9 lists two inputs, the bottom microphones
  and the back ones. Both offer 48 kHz sound with 3 and with 4 channels side by
  side (channel index masks 0x7 and 0xf, read from Android's audio policy on
  the phone). If those are the single microphones, a voice from one side can be
  kept by its direction, without a model. An app has to record to find out.

## Who speaks

A voice print of the last 1.5 s, every half second, given to the nearest voice
known so far or, if none is near enough, to a new one (3D-Speaker CAM++,
Mandarin and English, 7 million weights, Apache-2.0; run through sherpa-onnx,
outside the repository). Four AliMeeting recordings, first ten minutes each,
from the table microphone. Wrong: the share of the time in which one person
spoke alone that went to the wrong voice. The threshold for a new voice was
chosen on the two meetings not scored:

| Meeting | People | Wrong | Voices found |
| --- | --- | --- | --- |
| R8009_M8019 | 2 | 6.2% | 6 |
| R8009_M8020 | 2 | 2.3% | 3 |
| R8001_M8004 | 4 | 2.5% | 9 |
| R8007_M8011 | 4 | 13.6% | 4 |

Two people can be told apart as it is. It finds too many voices: a voice with
little time has to be joined to the one it is nearest to, which is not built.
Moments where two speak at once are not scored; one print cannot name both.
WeSpeaker's ResNet34 for Mandarin was worse on three of the four.

## The spoken output

Goal: from a word being said to its translation being heard, 2.0 s median.

- **Whose voice.** The phone's own text-to-speech, only a voice that needs no
  network, until ours is fast enough (translator-voice.md: 3.7 times too slow
  on this phone's GPU so far). Ours needs about 15 GB/s of reading before its
  sound decoder, half of what the GPU reads at best.
- **What is said at once.** A short piece: up to a mark, or from 4 words on.
  Waiting for whole lines is slower (table).
- **Catching up** (built otherwise: "The voice behind the talk", below).
  1.15 times as fast with nothing waiting, 1.3 when behind.
  The silence at a piece's ends is cut to 0.04 s: it is 18% of all sound at
  speed 1.0 and 20% at 1.3, about 0.2 s after each piece at any speed (402
  pieces). Nothing is dropped
  in silence: if the voice is more than 8 s behind, it says so on the screen
  and the text goes on alone.
- **Not hearing itself.** Earbuds first. On the speaker: Android's echo
  canceller, and English words we have just said are left out of what was
  heard. Untested.
- **Bluetooth** is not measured on this phone. Guides give 120 to 250 ms for
  AAC and SBC and 20 to 40 ms for LE Audio, so LE Audio earbuds are worth more
  than any 100 ms won in the models. The app reads the true figure from
  `AudioTrack.getTimestamp`.

Measured on 2026-12-23 with the phone's offline English voice (`iob-local`) on
ten minutes of Mandarin talk, as data and never played. First sounds and
lengths are the phone's; the waiting line and the sums are worked out from
them. From a word said to its translation heard, without Bluetooth:

| | Median | Slowest tenth | Furthest behind |
| --- | --- | --- | --- |
| Pieces, speed 1.0 | 25.6 s | 48.9 s | 50.5 s |
| Pieces, 1.15 | 5.5 s | 10.9 s | 11.9 s |
| Pieces, 1.3 | 3.4 s | 6.0 s | 6.6 s |
| Whole lines, 1.3 | 5.9 s | 7.7 s | 4.4 s |
| The rule above, silence not cut | 3.6 s | 6.4 s | 7.2 s |
| The rule above | 2.8 s | 4.5 s | 5.4 s |

The other way, ten minutes of an English meeting (AMI ES2004a) heard in Mandarin
(`cmn-cn-x-ccc-local`, measured alone), pieces up to a mark or from 7
characters on:

| | Median | Slowest tenth | Furthest behind |
| --- | --- | --- | --- |
| The rule above, silence not cut | 6.2 s | 9.7 s | 7.8 s, and 2.2% of the words as text only |
| The rule above | 3.6 s | 5.3 s | 4.7 s |

The listener's part is taken as 0.69 s here and as 0.44 s for Mandarin speech.

- **The goal of 2 s is not met.** 1.8 s (median) pass before a piece can be
  spoken; the rest is speaking it and the line before it.
- **Where that time goes** (means, Mandarin to English / English to Mandarin):
  listener 0.44 / 0.69 s, until the translation is final 1.13 / 1.13 s,
  collecting the piece 0.28 / 0.31 s, the voice's first sound 0.08 / 0.08 s,
  waiting behind the piece before 0.56 / 0.87 s, speaking the words before it
  in its piece 0.55 / 0.66 s.
- **Words are not spoken before they are final.** Replayed from the same runs,
  speaking each word when it is first written gains 0.71 s, and 27 / 31% of the
  words then differ from the final text; with two newer words behind it the
  gain is 0.15 / 0.36 s for 5 / 16%. Speaking early only what the translator is
  sure of gains less:

  | Sure of | Gain (mean) | Words that differ |
  | --- | --- | --- |
  | 99% | 0.07 / 0.01 s | 1.9 / 0.2% |
  | 95% | 0.14 / 0.03 s | 4.1 / 0.4% |
  | 90% | 0.20 / 0.06 s | 6.0 / 1.1% |
  | 80% | 0.30 / 0.11 s | 9.2 / 3.5% |
  | 60% | 0.50 / 0.29 s | 17.8 / 10.5% |

  18 of 50 such words at 80%, judged by hand, changed the meaning. How sure it
  was comes from a laptop, which wrote exactly what the phone had written in
  78% of the requests, so part of the difference is the laptop's.
- Nobody has listened to the speech with its silence cut.
- The voice itself is quick: first sound after 77 ms (median) beside the
  translator, 100 ms for the slowest tenth.
- Beside the voice the translator is hardly slower: words solid after 0.98 s
  (speed 1.0) and 0.99 s (1.3) against 0.95 s without it, slowest tenth 1.72 s
  and 1.88 s against 1.80 s, one run each.

### The voice behind the talk

Worked out on 2026-12-25 for the app's own queue, which says all that waits as
one piece: the word times of eight AMI meetings (15 minutes each, one word at a
time and without "um"), a word final 1.7 s after its end, the voice 0.43 s a
word or 0.24 s a character, 1.6 characters for a word. On ES2004a the same
model with each piece said by itself gives 5.5 s at speed 1.15 and 4.2 s at
1.3 (0.45 s a word). It is a calculation; the phone's own figures are in its
log. From a word said to its translation heard, silence cut, means over the
meetings:

| | To English: median, slowest tenth | To Mandarin | Words faster than 1.2 |
| --- | --- | --- | --- |
| Speed 1.0 | 28.0 s, 67.2 s | 14.5 s, 35.0 s | none |
| 1.15 | 11.9 s, 29.4 s | 4.7 s, 12.2 s | none |
| Always 1.3 | 4.4 s, 11.2 s | 3.0 s, 5.2 s | all |
| 1.0 to 1.2 over 2 s of waiting | 8.4 s, 21.8 s | 4.2 s, 9.0 s | none |
| **1.0 to 1.3 over 1 s** | 4.6 s, 11.5 s | 3.3 s, 5.4 s | 70%, 60% |
| The same, the next piece asked 0.15 s before the end (built) | 4.3 s, 10.5 s | 3.1 s, 5.0 s | 66%, 52% |

- **1.3 is needed, not only allowed.** At its own speed the voice would need
  68 to 121% of a meeting's time to say it in English.
- **Speed is where it pays.** Calm talk stays at the voice's own.
- **With nothing left out the densest talk still runs away**: at worst 18.6 s
  for the slowest tenth of one meeting. The rest is the translation's length.
- Nobody has listened to 1.3.

**Dense talk, from the real final texts** (the same runs, ten minutes each;
median / slowest tenth from a word said to its translation heard). The figures
above took one spoken word for each word said; a Mandarin meeting into English
needs more:

| | Mandarin meeting into English | English meeting into Mandarin |
| --- | --- | --- |
| The voice at speed 1.0 fills | 129% of the time | 93% |
| Words said twice where a line was cut | 14.1 / 33.6 s | 3.7 / 6.1 s |
| No word in two lines (built) | 10.4 / 28.0 s | 3.3 / 5.3 s |
| And what waits over 2 s translated shorter | 4.1 / 8.0 s | 3.1 / 4.5 s |

- Of the slowest tenth's 29 s into English 1.6 s pass until a word is final;
  the rest is waiting for the voice and hearing the words before it.
- **Shorter** is the same translator asked for concise speech: 77% of the words
  into English and 83% into Mandarin for three lines together (12 and 7
  samples; 80% is calculated with). It sometimes loses a detail, and left some
  Mandarin untranslated, so its answer has to be checked. Not built.
- **Pauses at the marks inside a joined piece** are not in these figures (below). At
  0.2 s each the 28.0 s would be 47.1 s, and 32.4 s with them cut to 0.05 s.
  The phone's real pauses are not measured.
- Leaving "um" and words said twice out before translating saves only 0.5%:
  the translator leaves them out already.

**Faster by how much there is to say** (built, 2026-12-26). The real listener,
translator, cutter and queue over nine minutes of read speech each way
(LibriSpeech, with its word times; AISHELL-1, whose characters are spread
evenly over the sound), on a clock with this phone's computing times and the
voice's 0.43 s a word and 0.24 s a character. Calculated, not heard. From the
end of a spoken word, median / slowest tenth:

| | English into Mandarin | Mandarin into English |
| --- | --- | --- |
| Written | 0.68 / 0.97 s | 0.81 / 1.15 s |
| Final | 1.94 / 3.10 s | 1.99 / 3.46 s |
| Heard, faster only by how long it waited | 3.03 / 4.58 s | 3.32 / 4.88 s |
| Heard, also by what there is to say: 1.0 up to 0.5 s of it, 1.3 from 1.5 s | 2.88 / 4.33 s | 3.13 / 4.65 s |
| Always 1.3 | 2.70 / 4.16 s | 2.96 / 4.54 s |

- 45 and 58% of the words are then said faster than 1.2, before 31 and 35%.
- **A voice that took no time would be heard after 2.0 s**: below that only
  words that are final sooner help.
- **Making likely words final at once is worse** (measured, not built). A rule
  learned from how sure the translator is of a word and where it stands, at two
  settings. COMET-22, with the same translator's work on whole lines as the
  yardstick, is given as the change from today's rule:

  | | Final, median | Heard, median | COMET, 95% range |
  | --- | --- | --- | --- |
  | Into Mandarin, bold | 1.36 s | 2.67 s | -11.9 (-14.6 to -9.3) |
  | Into Mandarin, careful | 1.68 s | 2.69 s | -5.5 (-7.4 to -3.6) |
  | Into English, bold | 1.54 s | 2.77 s | -3.3 (-4.4 to -2.3) |
  | Into English, careful | 1.80 s | 3.19 s | -1.4 (-2.2 to -0.6) |

- **Making words final at a short pause is worse** (measured, not built): as
  soon as the next 480 ms bring no new word. Read speech gains 0.07 s into
  Mandarin at COMET -2.7 (-4.3 to -1.3), and 0.26 s into English at -1.0
  (-1.7 to -0.3), and that from the gaps between the sentences joined for the
  test. In four real Mandarin meetings (AISHELL-4, two minutes each) the
  translation is heard later, 8.6 s after a word is written instead of 6.3,
  at -1.8 (-3.3 to -0.6).
- **In dense talk the voice's top speed holds it back.** Those meetings have 308
  to 402 English words in two minutes: 110 to 144% of the time at the voice's
  own speed. From when a word is written, with "um" and the like still said:

  | | Heard |
  | --- | --- |
  | Faster only by how long it waited, up to 1.3 | 9.3 / 14.5 s |
  | Also by what there is to say, up to 1.3 | 8.9 / 14.2 s |
  | The same, up to 1.5 (not built) | 3.3 / 6.8 s |

  Up to 1.5, 88% of the words are said faster than 1.3. Nobody has listened to
  that yet, so 1.3 stays the top.

### Times of day

The model reads "ten to eight" as ten o'clock and eight, and 八点差十分 as minutes
past. `clock.rs` writes such times as a clock shows them (7:50) before the model gets
the text; the person's own words stay on the screen as they were said. A range
stays a range ("open ten to eight", "from ten to eight"), and so do a coin, a
part of the year and a score: in English "five to three" is a time only after a
word that says so (at, by, until, it's) and where no thing that could be
counted follows. In a talk, words that may only have begun a time ("at ten",
一点 without what follows) wait for the next ones, and "…", the model's sign for
what was not said yet, is never final.

Sentences with a wrong meaning, of 27 English and 19 Mandarin ones, 16 and 14
of them with a time and the others only looking so (2026-12-29, on a computer; judged by the
times and the thing that must be in the translation; the talk's words were
written into it as the listener writes them, at the pace of speech):

| | Before | Now |
| --- | --- | --- |
| Typed, English into Mandarin | 11 | 1 (a quarter as a coin became small change) |
| Typed, Mandarin into English | 10 | 0 |
| Talk, English into Mandarin | 13 | 1 (the coin) |
| Talk, Mandarin into English | 10 | 1 ("Doctor 2 can see you") |
| A word until it is final, median, English / Mandarin | 0.55 / 0.73 s | 0.67 / 0.73 s |
| The slowest tenth | 1.16 / 1.27 s | 1.24 / 1.76 s |

These sentences are full of times, so the waiting shows more than in a talk
about something else. In 2.6 million characters of read sentences, meetings
and this repository's documents the rules changed nothing.

### From the end of a sentence

The listener writes a word only when it has heard on. Built, 2026-12-29: after
480 ms of silence it is given the silence it still waits for at once, block by
block until it writes nothing more, and as much is left out when it comes from
the microphone. Anything near the noise threshold is heard all the same.

Read sentences by turns, 1.6 to 2.6 s of the room's own noise between them
(LibriSpeech and AISHELL-1). The real listener, translator, cutter and queue
on a clock with the Pixel 9's computing and voice times. Calculated, not heard.
Median / slowest tenth, from the end of the sentence:

| | English: before | now | Mandarin: before | now |
| --- | --- | --- | --- | --- |
| Its last word is written | 0.79 / 2.01 s | 0.60 / 2.04 s | 0.76 / 1.20 s | 0.65 / 1.00 s |
| Its translation is final | 1.51 / 1.84 s | 1.27 / 1.45 s | 1.59 / 1.98 s | 1.39 / 1.69 s |
| Its last word is heard | 2.76 / 3.60 s | 2.76 / 3.78 s | 2.95 / 3.94 s | 2.77 / 3.87 s |
| Misheard | 3.3% | 3.0% | 4.0% | 3.8% |

(The first and last rows are 72 sentences each way, the others 36.)

- **The words are no worse**: COMET -0.2 (-2.1 to +1.6) into Mandarin and -0.6
  (-1.6 to +0.4) into English. In four Mandarin meetings (AISHELL-4, two
  minutes each), against people's transcripts, +1.7 (-0.4 to +3.7), with 17.1%
  instead of 16.5% of the words not heard right. There the translation is heard
  6.1 / 13.6 s after a word is written, before 6.3 / 11.2 s.
- **What is left is speaking.** When a sentence ends, about 2.5 s of its
  translation is not final, and the voice needs about 2 s for it. Only a faster
  voice helps: always 1.3 gives 2.60 and 2.58 s, up to 1.5 gives 2.61 and
  2.55 s, always 1.5 gives 2.33 and 2.32 s. Saying only a sentence's last words
  at 1.3 gains 0.02 to 0.08 s.
- **Not built: ending the line then too**, after 640 ms without waiting for
  480 ms without words. The translation is final 0.1 s sooner, but the meetings
  fall into 135 lines instead of 91 (101 as built), at COMET 0.0 (-2.4 to +2.5).
- **Silence after only 160 or 240 ms** falls inside words: Mandarin ones came
  out twice, and 4.2 to 5.3% were misheard.

### Dense talk

Why the slowest tenth of the four meetings came later (13.6 instead of 11.2 s):
one of them has more words than the voice can say. At 1.3 its words take 111%
of the time (113% with the 6 words more the listener then wrote), so the voice
falls behind by the minute: from 3 s in the first 20 s of it to 14 s. The other
three stayed as they were (10.3 to 9.5, 10.0 to 10.6 and 7.6 to 7.6 s).

Built, 2026-12-29: a voice still behind at 1.3 goes on to 1.5, from 2 s waited,
wholly at 4 s. And Faster, a person's choice: up to 1.5 in ordinary talk too.
The app's own queue on the same recordings, from when a word is written, median
/ slowest tenth. Calculated, not heard:

| | Before | Normal | Faster |
| --- | --- | --- | --- |
| Four Mandarin meetings into English | 6.1 / 13.6 s | 4.7 / 8.1 s | 3.5 / 7.0 s |
| The densest of them | 12.9 / 14.6 s | 5.9 / 8.8 s | 4.4 / 7.4 s |
| Read English into Mandarin | 1.8 / 2.7 s | 1.8 / 2.7 s | 1.8 / 2.5 s |
| Read Mandarin into English | 1.8 / 2.8 s | 1.8 / 2.8 s | 1.7 / 2.6 s |
| Words faster than 1.3: meetings, read into Mandarin, into English | none | 51, 0, 2% | 83, 34, 47% |

- **No word is left out for it.** Of 1,524 words given to the voice in the
  meetings it left out two sounds of thinking and one word said twice, and
  said "it is" as "it's".
- **Not built: going on to the newest line when 8 s behind.** 10.3 s for the
  slowest tenth instead of 9.4 (a simpler count of the same), and 5% of the
  words only on the screen.

### Work in half an hour

What warms the phone, counted in the same replays with its computing times. It
is not a temperature: only the phone shows that (41.2 C after 30 minutes, "What
runs where").

| In 30 minutes of | Translator at work: before | now | Listener, minutes of one core: before | now |
| --- | --- | --- | --- | --- |
| English by turns | 15.6 min | 15.5 min | 7.1 | 6.7 |
| Mandarin by turns | 13.0 min | 12.6 min | 7.1 | 6.8 |
| Meetings | 18.6 min | 18.6 min | 7.1 | 7.6 |

The translator is most of it: about 80 to 110 steps a minute. Fewer steps would
be cooler and later, so that is for a phone that says it is hot, and is not
built.

### Fewer words for the voice

The screen shows the full translation; the voice may be shorter, but may lose
no number, name, negation or event. Three ways, on the same recorded meetings
(the phone's 0.18 s a batch and 0.065 s a token; delays calculated):

- **Both made live.** The translator is at work 60% of the time for the full
  text in the Mandarin meetings and 50 and 37% in the English ones; with the
  short one too 119, 119, 100 and 75%. It does not fit.
- **The short one made from the full one, once a line.** It fits (9 to 21% of
  the time more), but not one of 78 lines kept every word that counts; made
  from what was said instead, one did. "Many property owners are not satisfied
  and ask why my vehicle stops, while other vehicles can stop here" became
  "Vehicles stop, owners upset". A check that holds the short one to every such
  word leaves next to nothing to say shorter.
- **Leaving out only what means nothing** (built, `app/translate/src/unsaid.rs`):
  sounds of thinking, "you know" and "I mean" between commas, words said twice in
  a row, and "it's" for "it is". It costs no computing and saves 0.5 to 1.8% of
  the sound. Where the voice hardly keeps up that counts: the densest meeting
  into English goes from 11.3 / 28.2 s to 10.3 / 24.8 s (median, slowest tenth),
  the other from 5.2 / 10.7 to 4.8 / 9.3 s. Into Mandarin nothing changes to
  speak of.

### Pauses while the voice catches up

Built: once a piece is said faster than the voice's own speed, a pause inside it
is cut to 0.3 s, and to 0.1 s at speed 1.3 (`VoiceEnds.kt`). A stop inside a word is
shorter. Calculated as above, with "um" already left out, median / slowest
tenth; how long the phone's voice pauses at a mark is not measured:

| A pause at its own speed | Dense Mandarin into English | Mandarin into English | Dense English into Mandarin |
| --- | --- | --- | --- |
| 0.15 s | 13.7 / 38.9 s, cut 13.2 / 37.4 | 5.7 / 15.1 s, cut 5.7 / 14.2 | 3.9 / 7.0 s, cut 3.9 / 6.8 |
| 0.25 s | 16.2 / 48.9 s, cut 13.2 / 37.1 | 6.1 / 20.8 s, cut 5.7 / 14.3 | 4.1 / 7.7 s, cut 3.9 / 6.9 |
| 0.40 s | 20.7 / 65.3 s, cut 13.2 / 37.1 | 9.1 / 30.5 s, cut 5.7 / 14.3 | 4.6 / 9.2 s, cut 3.9 / 6.9 |

## Models and data: what their licences ask

| | Licence | What follows |
| --- | --- | --- |
| Hy-MT2-1.8B, the translator we train further | Apache-2.0 | Keep the notice, say it was changed |
| X-ASR, sherpa-onnx, kaldi-native-fbank, 3D-Speaker CAM++ | Apache-2.0 | Keep the notices (app/web/licences/translator.txt) |
| ONNX Runtime and what it is built from | MIT, BSD, Apache-2.0, Boost, MPL-2.0 (Eigen) | Keep the notices, say where Eigen's source is |
| Common Voice's sentences | CC0 | Nothing |
| Tatoeba's sentences | CC BY 2.0 FR | Credit |
| AliMeeting's transcripts | CC BY-SA 4.0 | Credit, and share alike |
| COMET-22 (the reward), MetricX-24 (the judge) | Apache-2.0 | Used in training and measuring only |

Whether "share alike" reaches weights trained on such a text is not settled.
The careful reading is that an adapter trained on AliMeeting is published
under CC BY-SA 4.0 with credit, or not at all. So there are two adapters, one
trained without it, and David chooses before anything ships.
