# Translate, time until it is heard: where it stands

Not for `main`. The commit before this one (4fa30d91b, the voice speeds up by
how much there is to say) is finished: its own PR after #1450, on the `main` of
then. This commit only keeps what was measured after it, and the replay's code.

All delays are calculated from recordings and the Pixel 9's measured computing
and voice times, never heard on a phone. Median / slowest tenth.

## Words final at a short pause (QUIET=1): dropped

| | Before | With it | COMET-22 |
| --- | --- | --- | --- |
| Mandarin into English, read | 3.13 / 4.65 s | 2.87 / 4.04 s | -1.0 (-1.7 to -0.3) |
| English into Mandarin, read | 2.88 / 4.33 s | 2.81 / 4.08 s | -2.7 (-4.3 to -1.3) |
| Four Mandarin meetings (AISHELL-4), from when a word is written | 6.28 / 11.21 s | 8.60 / 15.94 s | -1.8 (-3.3 to -0.6) |

The gain on read speech came from the gaps between joined sentences.

## Dense talk: the voice's top speed holds it back

The meetings' English is 308 to 402 words in 120 s: 110 to 144 % of the time at
the voice's own speed. Replayed without leaving out "um" and the like:

| Voice | Delay from when a word is written |
| --- | --- |
| #1450, up to 1.3 | 9.27 / 14.45 s |
| 4fa30d91b, up to 1.3 | 8.91 / 14.19 s |
| the same, up to 1.5 | 3.28 / 6.76 s, 88 % of the words faster than 1.3 |

Open, David's: may the voice go up to 1.5? Nobody has listened to it. It stays
1.3 until he has.

## Missing

- These tables are not in `docs/design/translator-live.md` yet.
- `handoff-replay/` has the replay's code, not run from here. `sim.rs` belongs in a
  copy of `core/translate/src` with `engine.diff` over it and app/translate's
  `voice.rs` and `unsaid.rs` beside it; `native.diff` is over
  `core/translate/native`. The scripts name a scratch folder that is gone.
- Recordings are not here: LibriSpeech, AISHELL-1, AISHELL-4 (Hugging Face,
  AISHELL/AISHELL-4, test/wav L_R003S01C02, L_R004S02C01, M_R003S04C01,
  S_R003S04C01, 150 to 270 s, first channel). The models are the release
  `translate-models-1`.
