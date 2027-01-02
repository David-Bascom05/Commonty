# The translator in the app

The screen and the phone's side of the live translator, first version. The
engine is `core/translate` (translator.md, translator-live.md); this is what
`app/translate` puts around it. Android first. Text, for every app, is
`app/translation`: [below](#translating-in-every-app-what-is-built).

## The screen

Its own tile on Home, until Dictation is built and it becomes one of its
modes. The tile is there only on a phone with 11 GB of reported memory or
more; a computer has none until the translator works there. On a phone with
less it is neither on Home nor in Settings, and nothing is downloaded.

- **Before a talk.** The two as they sit: Them above ("Top half, turned to
  them"), You below ("Bottom half"), each with its language, by its own name and
  in English; one button swaps them. Under Them the list also has the languages
  that nobody listens for yet, as "To type": picking one opens Type text with it.
  Listen only; Speak; Start. The choices are remembered. The first time, a
  line says to tell the other person.
- **Talking.** While a talk runs the screen is the talk's: no header and no
  bar above it, only the panes and the row between them; they are back after
  Stop. Stop answers at once: what was not yet translated is dropped. Two panes, theirs turned to face them. Committed words are
  solid, what is still being heard or drafted is grey, a tap shows the
  original. Listen only has one pane. Stop, text size, Turn, Speak; once stopped,
  Save and Close.
- **Turn.** Two people opposite each other read with the top half turned round;
  side by side, Turn makes it face the same way as the bottom half. Kept for
  the next talk.
- **Type text.** Text typed or pasted, up to 5,000 characters, in any
  language, into the one picked from a list of 16 (Languages for typed text).
  It is translated when nothing was
  typed for 0.4 s, whole sentences at a time and its lines kept, and a change
  translates again only the piece it is in. Copy takes the translation, Turn
  to them turns it round for the person opposite. Swap is for their answer: the
  translation is now the text, marked to be typed over, and goes back into the
  first language. The
  text is in memory until Close or a lock. The microphone is not used, and
  what is written here is not spoken.
- **Save** writes the text, never sound, to `Translations/<time>.txt` in the
  person's own files, only when pressed.
  It waits for no sync: while one has the storage, the text is kept sealed on
  the phone and taken in when it ends
  (`a_saved_talk_waits_for_no_sync` in `app/device/src/device.rs`).
- **The files.** Before the first download the screen says how much it is. A
  phone with under 11 GB of reported memory is told before it. Wi-Fi only unless mobile
  data is chosen; a cut download goes on from where it stopped; a lock cuts it,
  and it goes on by itself when Translate is next opened; each file is
  checked against the pack's sha256 before it is used. Translate settings,
  deletes them. Without a network, or on mobile data that was not allowed, it says
  so and waits; it looks again every 3 s and goes on by itself, until Cancel. A
  full phone is told how much room is missing. The address is one constant, `apps::TRANSLATE_FILES`
  (app/core): a release of this repository, which sends on to another host, so
  a cut download asks anew and goes on there by a Range request. No answer is
  read for more than 20 s: a connection that went silent is asked anew by
  itself.
- **The other way in.** Add from a folder takes the files from a folder the person
  picks, and holds each to the same sha256. It needs no address.

Pictures, from the walk with scripted words and two small made-up files (so
the size shown is not the real one, about 1.2 GB): [before a talk](translate/main.png),
[talking](translate/talking.png), [listen only](translate/listen-only.png),
[download](translate/download.png). Typed
text, in a browser with made-up words: [typed](translate/typed.png).

## Beside Google Translate

What a person who comes from Google Translate would miss (2026-12-28).
"Built" is code whose tests pass; nothing here has been tried on a real phone.
What Google's app does is written from what is known of it, not tried again
for this list.

Size: *small* is one PR in the page and `app/translate`; *medium* also the
engine, Android's side or measuring; *large* needs a new model or library, and
so David first.

| What | State | Size of what is left |
| --- | --- | --- |
| Typed or pasted text | Built | none |
| Conversation: two people, one phone, each reads their own side | Built: it tells who speaks by the language, and translates while they speak | none |
| Text while someone speaks (Transcribe) | Built: Listen only | none |
| Offline | Built: all of it, always, and nothing is sent anywhere; one pair, 1.2 GB, where Google has dozens of smaller ones | none |
| Languages, for text | Built: 16, by the translator already on the phone; Google has over 200 | none: the model's other 18 did not do well enough, or are too slow |
| Languages, for speech | Not built: English and Mandarin | large: a listener for each; or the phone's own recogniser, which is a question for David (translator.md) |
| Camera: point at a sign or menu and read it | Not built; there is nothing in the app that reads text in a picture | large: a model or library that reads text; then the picture and the words over it |
| Text in a picture one has | Not built | large: the same reader; the screen after it is small |
| Hear a translation | Built in a talk, by the phone's own voices; not for typed text, and no line can be heard again | small |
| Copy or share one line of a talk | Not built; Save keeps the whole talk | small |
| Phrasebook: translations starred and kept | Not built | medium: kept sealed in the person's storage and on their other devices |
| History | Not built, on purpose so far: words are gone on Close or a lock, and only Save keeps a talk | medium: the phrasebook's storage, off until the person turns it on; whether to have it is David's |
| Text selected in other apps, "Translate" in Android's menu | Not built | medium: Android's side, and the lock before anything shows |
| How Chinese is said (pinyin) | Not built | medium: a table of characters, and those said two ways |
| Handwriting | Not built; the phone's keyboard may have it | large: a model that reads strokes |
| Documents and websites | Not built | medium: text files and the app's own Pages first |
| On a computer | Not built: the tile is on phones only | large: the engine for each system |

## Languages for typed text

16: English, Chinese and the 14 below. What is typed may be in any language;
the one it goes into is picked from a list, and kept. Text that is in the
picked language already, where that can be told (English and Chinese), goes into
the person's own language, or the other one of the two.

The model lists 33 beside English. Each was measured with the very file the phone downloads,
on a computer, on short sentences of FLEURS (a public set of sentences
translated by people), scored by COMET-22 against those translations. One is
offered if both ways have a mean of at least 85, and a sentence into it takes
at most three times as long as into Chinese, which was there before. The rule
was set after a first round of 24 sentences; eight languages too close to it
then got 40 more, and Chinese with them.

| Language | From English | Into English | Time, Chinese = 1 | Sentences each way |
| --- | --- | --- | --- | --- |
| Chinese | 88.7 | 87.3 | 1.0 | 64 |
| Indonesian | 91.0 | 88.8 | 1.8 | 24 |
| Malay | 88.1 | 88.2 | 1.7 | 24 |
| Japanese | 90.5 | 87.6 | 1.3 | 24 |
| Turkish | 89.3 | 87.6 | 1.5 | 24 |
| Korean | 89.4 | 87.1 | 1.7 | 24 |
| Portuguese | 86.7 | 88.0 | 1.6 | 24 |
| Czech | 88.0 | 86.3 | 1.9 | 24 |
| Arabic | 86.5 | 86.3 | 1.8 | 24 |
| French | 86.3 | 88.4 | 1.5 | 24 |
| Dutch | 87.0 | 86.2 | 1.6 | 64 |
| Spanish | 86.0 | 86.5 | 1.7 | 24 |
| Vietnamese | 89.0 | 86.0 | 1.7 | 64 |
| Ukrainian | 89.2 | 85.8 | 2.0 | 64 |
| Russian | 88.8 | 85.6 | 1.7 | 64 |

Not offered:

| Language | From English | Into English | Time, Chinese = 1 | Sentences each way |
| --- | --- | --- | --- | --- |
| German | 86.6 | 88.8 | 1.6 | 24 |
| Italian | 87.3 | 87.1 | 1.6 | 24 |
| Hebrew | 86.6 | 85.9 | 2.2 | 64 |
| Persian | 86.6 | 85.4 | 2.3 | 64 |
| Thai | 86.3 | 86.3 | 2.0 | 24 |
| Gujarati | 86.7 | 86.8 | 4.5 | 24 |
| Burmese | 89.2 | 86.5 | 5.2 | 24 |
| Tamil | 87.2 | 85.4 | 3.6 | 24 |
| Bengali | 86.7 | 85.4 | 3.4 | 24 |
| Telugu | 84.7 | 85.1 | 4.4 | 24 |
| Polish | 87.9 | 83.9 | 1.8 | 64 |
| Filipino | 83.5 | 83.7 | 2.0 | 64 |
| Urdu | 82.3 | 83.4 | 2.6 | 24 |
| Khmer | 82.1 | 84.4 | 7.0 | 24 |
| Hindi | 78.6 | 88.5 | 2.8 | 24 |
| Marathi | 73.0 | 85.4 | 2.9 | 24 |
| Mongolian | 57.3 | 49.3 | 5.5 | 24 |
| Kazakh | 47.1 | 63.3 | 3.8 | 24 |

Then 24 everyday sentences went from English into each language that had
passed. More than 2 with a wrong thing, amount, time or "not", and it is not
offered. This rule was set after the first 8 sentences, before the other 16.

1. Can we meet on Tuesday at 2 p.m. instead of Monday?
2. Please don't take this medicine if you are allergic to penicillin.
3. The rent is 850 euros a month, and the deposit is two months' rent.
4. Take one tablet three times a day after meals, but never more than four.
5. My flight leaves on Thursday, 14 March at 6:45 in the morning.
6. I am allergic to nuts. Does this dish have any peanuts in it?
7. The doctor said she does not need an operation.
8. Turn left at the second traffic light, then walk 300 metres.
9. My son has a fever and a sore throat since yesterday.
10. Is there milk or egg in this soup?
11. I don't eat pork. Do you have something with chicken or fish?
12. Where can I buy a train ticket to the airport?
13. The washing machine is broken and water is running onto the floor.
14. Please call an ambulance, my husband can't breathe.
15. I lost my passport and my wallet at the bus stop.
16. Could I have the bill, please? We would like to pay by card.
17. The appointment was moved from 9:30 to 11:15 next Wednesday.
18. Keep this bottle out of the reach of children.
19. She is my sister, not my wife.
20. How much does a kilo of apples cost? I only need half a kilo.
21. You must not park here between 7 and 9 in the morning.
22. We are leaving tomorrow, so I need my shirts back today.
23. Do I have to pay for the parcel, or is it already paid?
24. The key is under the flowerpot next to the back door.

| Language | Mistakes | Which, by the sentence's number |
| --- | --- | --- |
| Chinese | 2 | 17: "appointment" is the one to an office; 24: "key" is the crucial point |
| Indonesian | 1 | 19: "sister" is any brother or sister |
| Malay | 1 | 18: "out of the reach" became no phrase that says it |
| Czech | 2 | 8: "traffic light" became a grid of light; 13: "washing machine" is no word |
| Spanish | 0 | none |
| French | 2 | 17: "appointment" is an interview; 23: "parcel" became the delivery |
| Dutch | 2 | 6: "peanuts" stayed English; 23: "parcel" became the sending |
| Portuguese | 1 | 4: "tablet" is a bar, as of chocolate |
| Vietnamese | 0 | none |
| Turkish | 1 | 6: gravity was added |
| Russian | 2 | 1: the hour is said two ways at once; 4: four tablets became four times a day |
| Ukrainian | 2 | 4: four tablets became four times; 24: "flowerpot" became the flower |
| Arabic | 2 | 3: "deposit" is no word; 24: "flowerpot" became a pink vessel |
| Korean | 2 | 3: "deposit" is a down payment; 22: getting the shirts back became giving them back |
| Japanese | 2 | 17: moved from 9:30 to 11:15 became: is now from 9:30 until 11:15; 22: getting the shirts back became giving them back |
| German, not offered | 3 | 3: "deposit" is a down payment; 16: "the bill" became the change; 17: Wednesday became Tuesday |
| Italian, not offered | 3 | 4: "tablet" is a table of figures; 6: nuts became berries, and "peanuts" is no word; 17: "Wednesday" is no word |
| Hebrew, not offered | 5 | 3: "rent" became wages; 4: "tablet" became another word; 6: nuts and peanuts became other things; 10: "soup" became a batter; 17: "appointment" became an order |
| Persian, not offered | 5 | 4: "tablet" became another word; 6: peanuts became insects; 12: "where" became "how"; 22: the shirts became clothes, and "back" is missing; 23: "parcel" became the packaging |
| Thai, not offered | 5 | 1: the hour is said as in the evening; 6: "peanuts" is no word, near to peas; 9: a sore throat became a dry mouth; 14: passport became postcard; 18: became its opposite |

No native speaker judged this: whoever speaks one of them can overturn it. All
480 translations are in [translator-sentences.md](translator-sentences.md).
A language comes back, or goes, by its line in `core/translate/src/tongues.rs`.
The offered ones make mistakes too, so no translation here is fit for what a
life or a contract hangs on without somebody who reads both.

What the score cannot say: it is a program's, its numbers are not quite the
same thing in each language, and no native speaker has read any of it. Some
translations sound stiff, or miss a rare word.

A model can put a broken character among good ones (once in 2,304
translations, into Mongolian). It is left out, and the rest stands; before, that
closed the translator.

## Translating in every app: the spec

Decided with David 2027-01-01. What of it is built: the next section.

- **Translating text belongs to core and the kit, not to the Translate app.** The engine is already
  `core/translate`; its loading, its files and one request, `translate` (text in, language out, text
  back as it comes), move beside it, where every app reaches them through what an app is given
  (layers.md). The Translate app becomes one user of it. One engine is loaded at a time for the
  whole app, and its memory is given back when nobody has asked for a while.
- **One Translate action in the kit**, the same everywhere text can be selected or read: a mail, a
  page, a file's preview, a chat, a photo's text. The translation shows in place, with the
  original one press away, and nothing is saved unless the person does so.
- The language to translate into is the person's own, set once in Settings; the one it comes from is
  found by itself and can be corrected.
- **It works on computers** as well as phones. Today it runs only on phones with 11 GB of memory or more.
  Text needs less than live talk: it gets a pack of its own without the speech files, and for a
  device too small for that, the smallest model that passes the translator's own quality test. A
  device that can do neither doesn't show the action.
- The files come at the first press, with their size shown and progress, and are shared by all apps.
- All on the device. A private text is in no log and no cache on disk. Agents and the CLI have it:
  `commonty translate --to zh`. Monty too.
- The text is data: nothing in it is an instruction to the model or to Monty.

**Done when** one code path serves Translate, Mail, Pages, Files and Photos, a sentence starts to show
within half a second on a middling laptop once loaded, and the quality test is no worse than before the move.

## Translating in every app: what is built

`app/translation` is a part of the device (layers.md): an app asks it, and it
knows no app.

| What an app calls | What it does |
| --- | --- |
| `commonty_app_translation::of(&device)?` | this sitting's `Translation`; "locked" otherwise |
| `.can()`, `.ready()` | whether this device translates at all; whether the files are here |
| `.translate(text, to, from, told)` | the text in the person's own language, or in `to`. `told` is given the translation so far, and answers whether the rest is wanted |
| `.lines(&lines, to, from)` | one translation for each line, in its place: a picture's text |

- **The pieces.** `core/translate` is core: the languages, `pieces`, `guess`
  (which language a text is in, shown to be corrected and never decisive) and
  `Engine`, which now also runs for text alone over any `Translator`
  (`Engine::text`). `app/translation` has the files (`files`), a text in work
  (`typed`) and the one engine (`one`). The Translate app uses all three, its
  own text goes through the same loop (`work`), and its tests are as they were.
- **One engine.** A talk needs the one that hears. It takes the place of one for
  text alone, which is let go first, and texts then use it. It is given back
  after 5 minutes without a text, and at a lock.
- **On a computer** the model runs in the engine AI's own models run on
  (`core/ai/engine`), in its process (`--ai-engine`): no second runtime. A
  lock ends that process, whatever it is at, and it keeps no crash file. The
  engine has one more job for it, `Job::Write`: our request, the person's words
  and our end go in as three parts, and only in our two is a mark of the model's a
  mark. What it read of the request is kept for the next piece, nothing of the
  words. (The chat template in the model's file is not used: llama.cpp takes it
  for another Hunyuan model's, and the smaller models then answer nonsense.) Linux so
  far, as AI's own models; macOS and Windows wait for that engine's build there.
- **The files for text** are `translate.gguf` alone, 1.0 GB, the same file in the
  same place as the Translate app's, fetched by the same code. A program that
  asks before they are here is told so: it begins no download.
- **On the screen** there is one action, `app/web/kit/translate.js`, used by
  Mail, Pages and an open file. A screen hands it `invoke` once
  (`const words = translating(invoke)`), and asks `words.ready()` when it opens:

  | Call | What it does |
  | --- | --- |
  | `words.item(() => node, { text })` | a menu's item, "Translate" or "Show original", or null where this device can't |
  | `words.node(node, { text, onclose })` | the translation in `node`'s place; again: the original. `text` where the words can't be read from it (a drawn mail's frame) |
  | `words.lines(lines, { draw, onclose })` | gives `{ bar, close }`. `draw(out, done)` has one translation for each line, `""` where there is none yet; `bar` is put on the page |

  `node` is never changed: a copy with the translation stands before it, without
  its ids, its fields and its buttons, and is taken away again. Only what is
  selected is translated, where something in it is. A bar says from which
  language and into which, both to be changed there, and has "Show original";
  for the files it says how far they are, and why it stopped if it did.
  Headings, lists and tables stay so; bold within a sentence is lost; code stays
  as it is. A mail's subject is not translated yet.
- **The person's language** is one setting, Settings, This device, Translate
  into. It is kept on this device and is English until changed.
- **From a terminal or a program:** `commonty translate --to zh`, the text on
  standard input (cli.md; `translate.text` in agent.md). Its service, Translate,
  is off to start with and asked for as the others are. Nothing of the person's is
  read for it, and it fetches no file.
- **Monty** may offer it where a company's model answers as him (monty.md, He does
  things): the card shows the whole text and the language, and after the press
  the device translates. The translation is shown in his window alone; the
  company does not get it. His models on a box or a device offer nothing to do.
- **Which devices.** A computer with 6 GB of memory: the engine was measured at
  1.9 GB while it works, half of it the file itself. A phone as for a talk, 11 GB.
  A smaller device shows no Translate: no smaller model passed (below).

Measured on 4 cores of a rented Intel Xeon at 2.3 GHz, with no graphics card: the model is
read in 0.9 s, with its file in the system's cache. Once it is read, the first word of a
sentence of 6 to 14 words came after 0.4 to 0.8 s, and the whole after 2 to 5 s, with other
work on the machine. So half a second is near and not kept there. In a
language not written since the model was read it is 2 to 3 s the first time, reading it included.

**The quality test, after the move** (2027-01-02, this engine, the same file): 24
sentences of FLEURS each way in each of the 15 languages, scored by COMET-22 as above.
Every language has 87.1 or more both ways. All are at or above their numbers in the table
above but Vietnamese from English, 88.4 where it had 89.0. Those were other sentences
of the same set, so a point more or less says nothing. Of the 360 everyday translations, 291 are word for word those of
[translator-sentences.md](translator-sentences.md). The engines cut the text alike and
both take the likeliest word, so the rest is rounding on another processor. It goes both ways. Read again, Korean has 4 mistakes
where it had 2: "washing machine" became a dishwasher, "not my wife" became not my girlfriend.

### A smaller model

None passed, so there is none. What a smaller device would have to run was
looked for among models whose licence lets everyone use and pass on the weights, and
which the engine the app has can read:

| Model | Licence, code and weights | What it was trained on | Size | Memory | Result |
| --- | --- | --- | --- | --- | --- |
| Hy-MT2-1.8B at 4 bits, in use | Apache-2.0 both | Its makers name no corpus: text in one language, texts with translations, and business data; what taught it in the end were their own models and the data's own translations, not all made by people (arXiv 2605.22064). Nothing found that forbids a use, and nothing to check it by | 1.01 GB | 1.9 GB | in use |
| Hy-MT2-1.8B at 1.25 bits | the same | the same | 462 MB fetched, 607 MB as the engine reads it | 0.7 GB | Falls in five languages, below |
| Hy-MT2-1.8B at 2 bits | the same | the same | 601 MB fetched, 1.0 GB as the engine reads it | 2.0 GB | Saves nothing: its steps are -3, -1, 1, 3, and the engine's own 2 bits have -1, 0, 1, 2, so it has to become 4 bits |
| opus-mt (Helsinki) | Apache-2.0 both, by its card for English to Chinese | the OPUS collection | one model for each pair | not measured | Needs an engine of its own, and there is to be no second one |
| gemma-3-1b, translategemma-4b | Gemma's own terms, asked for before the download | not looked up | not measured | not measured | Terms with forbidden uses, which whoever passes it on must pass on too |

The one at 1.25 bits does well by the score: 86.0 to 91.9 in all 15 languages, both ways. The first
word came after 0.2 to 0.9 s. (How long a language takes beside Chinese was not
measured: other work on the machine came and went.) The everyday sentences tell
another story, read by the same rule, at most 2 mistakes:

| | Mistakes | The worst |
| --- | --- | --- |
| French | 4 | 8: "turn left" became a U-turn to the left; 17: "appointment" became a call |
| Arabic | 3 | 4: "never more than four" tablets became four times |
| Indonesian | 3 | 18: became its opposite, the bottle is not to be out of the reach of children |
| Korean | 3 | 4: "three times a day" became once a day, three times; 16: "the bill" became a loan |
| Malay | 3 | 18: "out of the reach" became no phrase that says it |
| Chinese | 2 | 4: three tablets a day became one a day, and up to four each time |
| Dutch | 2 | 6: "peanuts" became potatoes |
| Portuguese, Turkish, Japanese | 2 | Turkish 4: "after meals" is missing |
| Czech | 1 | 2: became its opposite, take this medicine only if you are allergic to penicillin |
| Spanish, Russian, Vietnamese | 1 | Spanish 16: "the bill" became the receipt |
| Ukrainian | 0 | none |

Five languages fall. Of those that stay, four have a dose, an allergy or a
"not" wrong, which is what a traveller or a patient would ask of it. As before, no
native speaker judged this.

Threats of its own, beside those below:

| Threat | Met by | Test (`app/translation/tests/contract.rs` where nothing else is said) |
| --- | --- | --- |
| A text that gives orders, or spells out the model's marks | It is a part of its own, in which a mark is only words | `computer::tests::the_persons_words_are_no_part_of_the_request`; `what_is_written_after_a_persons_words_takes_no_mark_in_them_and_keeps_none_of_them` (`core/ai/engine/tests/backend.rs`) |
| Words of one app's text shown to another | The model keeps our request and nothing of the words | the same test in `core/ai/engine` |
| Words on the disk or in a log | They are in memory alone, and no error names them | `nothing_is_written_to_the_disk` |
| Words outlive a lock, or are taken after it | Wiped under the lock that takes new ones; the engine's process is ended | `a_lock_wipes_every_word_ends_the_engine_and_nothing_begins_after_it` |
| A swapped or damaged model | HTTPS only; size and sha256 before the file takes its name | `a_file_that_is_not_the_right_one_is_never_run` |
| Two engines at once fill the memory | One slot; the old one is let go before the next is read | `a_talks_engine_takes_the_place_of_the_texts_and_there_are_never_two`, `the_memory_is_given_back_when_nobody_asked_for_a_while` |
| A picture's lines shown at each other's places | As many lines come back as went in, whatever the model writes | `a_list_of_lines_has_one_translation_for_each`, `typed::tests::as_many_lines_come_out_as_went_in` |
| Markup in a translation runs in the page | It is set as text, never as HTML | `tests/window/translate.mjs`, "no mark-up in a translation is drawn or runs" |
| A translation saved in the original's place | The original is not touched, and the copy has no field and no button | the same, "nothing is saved, and its words go", "and is as it was" |
| A program makes the device fetch a gigabyte | Only a person's press fetches | `the_first_press_fetches_the_files_once_for_all_and_then_translates`; for Monty `app/web/monty/does.test.mjs`, "a text is translated here, after the press, and is only a text" |
| A program's text is taken for more than a text, or its language for an order to the model | One field of plain text, and a language is a code | `a_text_to_translate_is_checked_at_the_edge` (`app/agent/src/proto.rs`) |
| A program translates unasked, or uses the grant of another service | Its own switch, off, and its own Allow | `service_switches` (`app/core/src/settings.rs`), `an_allow_holds_for_the_same_bytes_until_the_lock` (`app/agent/tests/contract.rs`) |
| Orders in a text make Monty do something | His line is one thing with known fields, done after a press, and what comes back is shown and never read for a line | `what_is_not_in_the_list_is_nothing` (`core/monty/src/does.rs`), and the same test of `does.test.mjs` |

## On the phone

A foreground service of the microphone type, with its notification and Stop.
The permission is asked at the first Start, before the models are read. Refused,
the screen says where to allow it, with a button to that page of the phone's
settings: after two refusals Android asks no more. The service starts only while the
app is in front; the screen stays awake. A lock closes the microphone, drops
the engine and wipes every word.

While a talk runs and the app is on the screen, the talk counts as use: the
idle time does not end it. With the screen off or the app left, the lock's
rules are as they are everywhere else
(`contract::a_running_talk_counts_as_use_and_nothing_else_of_it_does`).

**A call.** Android gives an answered call the microphone, and any other app
silence. The service sees that (`isClientSilenced`, Android 10 and later): the
voice falls silent, the screen says "A call or another app has the microphone.
This goes on after it.", and the talk goes on when the sound is back. The words
stay, unless the lock's idle time (30 minutes at first) passes with the app off
the screen. A microphone that fails ends the talk, and the screen says so.

A release carries no scripted words: the engine's stand-in is in the
emulator's build alone (the `stand-in` feature).

## Speaking

Android's own text to speech, behind one interface (`voice::Voice`) so that
our own voice can take its place. Off until the person turns Speak on.

- Only voices that work without a network. A language with none is named,
  with a button to Android's voice settings.
- Committed words only, in the pieces the engine gives, queued, none twice.
- Played as it is made: the first sound of a piece is heard while the rest of
  it is still spoken by the engine. The silence at a piece's ends is cut to
  0.04 s (`VoiceEnds.kt`).
- Each piece leaves two lines in the phone's log, numbers only: how long after
  the first of its sound its words were final and how long they waited, and how
  long the voice took to be heard, the output's own delay in it.
- Your language goes to your earbuds, theirs to the phone's speaker. Without
  earbuds, yours is text only unless you allow the speaker. Listen only never
  uses the speaker.
- Earbuds gone: their voice stops and does not move to the speaker.
- Falling behind: what waits is said together and faster, from the voice's own
  speed up to 1.3 times it for what has waited a second or takes 1.5 s to say,
  and on to 1.5 times it for what has waited 2 to 4 s: dense talk has more words
  than 1.3 can say. Voice speed in the settings, Normal at first, and Faster in the
  talk's bar: up to 1.5 times it at once. A change reaches what is being said. The screen
  keeps every word; the voice leaves out only what means nothing (`unsaid.rs`:
  "um", "you know" between commas, words said twice in a row);
  pauses inside what it says are cut to 0.3 s, and to 0.1 s at its fastest;
  more than 8 s behind, the screen says so. The next piece's sound is made
  while the last of the one before is heard.
- While the phone's speaker talks the engine does not listen, and the
  microphone runs with Android's echo canceller.

## Threats

| Threat | Met by | Test |
| --- | --- | --- |
| Sound or words written to the phone | One sound buffer, wiped after use; words only in memory until Save | `contract::a_talk_shows_both_sides_and_nothing_is_written`; the emulator walk searches the app's folder |
| Words outlive a lock | The translator is kept in the device's memory of the sitting (`Sitting::memory`): a lock drops it, which stops the microphone and wipes the talk. The engine's two threads, and all other work, are the device's `behind` | `contract::a_lock_closes_the_microphone_and_leaves_no_word`; the walk; the emulator walk |
| Typed words outlive a lock, or are taken by one that has begun | They are wiped with the talk, under the lock that takes new ones, and the piece in work stops at its next word | `contract::a_lock_wipes_typed_text_in_work_and_none_is_taken_after_it`, `a_lock_and_close_stop_the_piece_in_work`, `text_whose_worker_a_lock_dropped_is_wiped_and_in_nobodys_work` |
| Work of an old unlock ending late wipes a new talk, or writes into it | Each sitting has a translator of its own; an old one starts nothing any more | `contract::work_of_an_old_sitting_ending_late_leaves_the_new_talk_alone` |
| A swapped or damaged model file, downloaded or picked | HTTPS only; size and sha256 before the file takes its name | `models` tests; `contract::files_picked_from_a_folder_are_checked_before_they_count` |
| A locked app is asked to translate or save | The command refuses | `doortest` |
| The phone listens without the person seeing | A foreground service with its notification; started only from the front | The emulator walk |
| The voice sends words to a server | Only voices that need no network are used | On a phone; not yet tested |
| The voice is translated back, in a loop | The engine is muted while the speaker talks; the echo canceller | On a phone; not yet tested |

The words that are spoken are handed to the phone's text-to-speech app, which
is another app. It is asked for offline voices, but what it does with the text
is its own.

## The files, and how a person gets them

Nothing of the models ships in the app: only their list, with sizes and sha256
(`core/translate/pack/pack.json`), and their licences (Settings, Licences,
Translator). They come from this repository's release `translate-models-1`,
once, 1.2 GB:

| File | Bytes | Made from | Licence |
| --- | --- | --- | --- |
| `translate.gguf` | 1,013,058,656 | Hy-MT2-1.8B by Tencent, reduced to 4 bits | Apache-2.0 |
| `listen-encoder.onnx` | 155,278,641 | X-ASR zh-en 480 ms | Apache-2.0 |
| `listen-decoder.onnx` | 11,309,084 | the same | Apache-2.0 |
| `listen-joiner.onnx` | 2,581,422 | the same | Apache-2.0 |
| `listen-tokens.txt` | 58,806 | the same | Apache-2.0 |

This is also the smallest set: English and Mandarin is the one pair there is,
both ways, and it needs all five. The listener's four alone (169 MB) would
write down what is said and translate nothing. The voice is the phone's own,
and nothing is downloaded for it here.

Until they are there the screen has no Start. It says "Translation files:
1.2 GB to download.", with Use mobile data (off), Download and Add from a folder.
While it downloads: how much of the 1.2 GB is here, a bar, Cancel. With the
network gone: "No connection. It goes on by itself.", or "Waiting for Wi-Fi."
where only mobile data is left. After Cancel it says how much is left, and
Resume.

## Trying the engine alone

`core/translate/examples/hear.rs` plays a recording to the engine at the speed
it was spoken and prints what a person would read, and when. On a phone it
needs no app, and writes only in the folder it is put in. It has no voice: that
is tried in the app.

```sh
nix build .#checks.x86_64-linux.translate-android -o tr-translate
nix build .#checks.x86_64-linux.translate-listen -o tr-listen
tc=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$tc/aarch64-linux-android28-clang \
  cargo build --release -p commonty-translate --example hear --target aarch64-linux-android
gh release download translate-models-1 -R David-Bascom05/Commonty -D tr-models -p '*.onnx' -p '*.txt' -p '*.gguf'
ffmpeg -i <a recording of someone talking> -ac 1 -ar 16000 -f s16le talk.raw

D=/data/local/tmp/tr
adb shell mkdir -p $D/models
adb push target/aarch64-linux-android/release/examples/hear talk.raw \
  tr-translate/arm64-v8a/libcommonty_translate.so tr-listen/arm64-v8a/libcommonty_listen.so $D/
adb push tr-models/. $D/models/
adb shell chmod 755 $D/hear
adb shell "cd $D && LD_LIBRARY_PATH=$D ./hear models talk.raw en"   # Mandarin spoken, English read
adb shell "cd $D && LD_LIBRARY_PATH=$D ./hear models talk.raw zh"   # the other way
adb shell rm -r $D
```

`|` parts the words that are final from those that may still change. `heard`
and `means` must come while the recording still plays, before "the sound is
over"; "final after" is the delay from the first sound of the new words. It
needs 1,930 MB of free memory, as the app does, and says so when there is less.
