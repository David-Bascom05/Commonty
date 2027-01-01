# The translator in the app

The screen and the phone's side of the live translator, first version. The
engine is `core/translate` (translator.md, translator-live.md); this is what
`app/translate` puts around it. Android first.

## The screen

Its own tile on Home, until Dictation is built and it becomes one of its
modes. The tile is there only on a phone with 11 GB of reported memory or
more; a computer has none until the translator works there. On a phone with
less it is neither on Home nor in Settings, and nothing is downloaded.

- **Before a talk.** The two as they sit: Them above ("Top half, turned to
  them"), You below ("Bottom half"), each with its language, by its own name and
  in English; one button swaps them. Under Them the list also has the languages
  that nobody listens for yet, as "To type": picking one opens a talk that both type.
  Listen only; Speak; Start. The choices are remembered. The first time, a
  line says to tell the other person. The models are read as soon as this
  screen opens (7.8 to 10.0 s on the Pixel 9), so that Start and the first typed
  text wait only for what is left of that; a second later, so that somebody who
  opens Phrases reads none. They stay in memory between talks while the screen
  is open, and are given back when it is left or Phrases is opened, the app goes
  out of sight with no talk on, the phone says its memory is short (asked every
  2 s while they lie idle; then none are read ahead either), the device locks or
  the files are deleted. A talk going on keeps them.
- **Talking.** While a talk runs the screen is the talk's: no header and no
  bar above it, only the panes and the row between them; they are back after
  Stop. Stop answers at once: what was not yet translated is dropped. Two panes, theirs turned to face them. Committed words are
  solid, what is still being heard or drafted is grey, a tap shows the
  original, Say again and Copy, in its reader's language. Say again is slow
  whatever the voice's speed, comes next after what is being said, and works
  with Speak off and after Stop: theirs in the earbuds, or else on the phone;
  yours on the phone. Not into a call, and with Listen only never aloud. One's own words stand small on the right of one's own half as they
  are understood, so that each sees being heard, and a word misheard; a tap
  shows what the other reads. Each half stays at its newest line until its reader goes back;
  then it stays where they are, and Newest returns. Listen only has one pane. Stop, text size, Turn, Speak; once stopped,
  Save and Close. Type opens a small box under it: what is typed there (500
  characters at most) stands in the talk at once, translated and as typed, for
  the other person to read; the talk goes on, and it is not said aloud unless
  asked for (Say again). Start goes on under what was said, until Close or a lock;
  in a place too loud for it the talk says to move the phone closer;
  while the phone speaks from its own speaker it does not listen, and both
  halves say so;
  a talk in which nobody speaks for 5 minutes ends and says so, for the screen
  and the models would run until the battery is empty.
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
- **Both type.** A talk with somebody whose language nobody listens for has the
  talk's screen: a half for each, Copy, Say again in the phone's voice for that
  language, Turn, Save. Type is the person's own; the other button and the box it opens
  are in the other one's language, and their half is the right way up while
  they have the phone. No microphone. The seven words on their buttons, in 16
  languages, were written for this and not read by native speakers yet
  (`app/web/screens/translate/words.js`).
- **Translated back.** What the person types for somebody else, up to 500
  characters, is put back into their own language under the translation, also under a
  line typed into a talk. 30 everyday sentences into Spanish on the real model
  (2026-12-29): 4 were wrong, Thursday as Monday, peanuts as apples, a quarter to
  six as 5:40, ten to eight as 10:08; three other ways of asking the model were no
  better. Put back, all 4 showed; 3 right ones came back a little off (wallet as
  briefcase). It takes about 1 s a sentence on a computer, begins once the
  translation is there and nothing was typed for 0.8 s, and holds up neither.
- **Phrases.** 40 short phrases, 15 of them about allergies, in the 16 languages of typed text, built in:
  there before the download and while it runs, and beside Type text after it.
  The other person's language is picked above them, and Swap turns the two
  round for their answer. One tapped is large and turned to the person opposite;
  Say it says it with the phone's own offline voice, slowly; without one it says
  so, with Voice settings. **Not read by a native speaker yet, in any of the
  16**: they were written for this list
  (`app/web/screens/translate/phrases.js`); one table of all of them, to go through in
  ten minutes a language, is [translator-phrases.md](translator-phrases.md), and
  the guide says so too. Portuguese is as in Brazil, and its
  thanks are a man's; Spanish as in Spain; no other line depends on who speaks.
  All were translated back into English by the app's own model (2026-12-29): no line
  meant something else, apart from slips of the model itself; four were reworded.
- **Check this.** 15 words where a wrong one hurts somebody (seven allergens,
  allergic, medicine, tablets, dose, blood, pregnant, left, right) are looked for in
  what was said and in its translation, once that is whole: in a talk and in typed text, in
  all 16 languages (`app/translate/src/careful.rs`). Where the translation has no
  fixed word for one, or only one of the two says "not", the line says so in both
  halves, each in its reader's language: "Check this: peanuts (cacahuetes)", and "yes
  or no?" for a "not". For an allergen it offers the fixed phrase, which then stands
  in the talk. Rules only, no model: where they cannot tell, they say so too.
  Numbers, times of day, weekdays, "at most" and "at least" are compared the same
  way, in digits or in words (`app/translate/src/numbers.rs`): "Check this: 7:50;
  Thursday (jueves)". They do not look at months, a lone "one", the order of two
  numbers or days ("Tuesday instead of Wednesday"), or words outside the list, a wrong
  word beside the right one goes unseen, and no native speaker has read the words.
- **The voice waits for the sign** (`app/translate/src/holding.rs`): a line in
  doubt is said half a second after its sign is on the screen (measured below), and nothing
  overtakes it. The fixed phrase pressed meanwhile is said in its place.
- **Save** writes the text, never sound, to `Translations/<time> <name>.txt` in the
  person's own files, only when pressed. It asks once what the talk is called,
  which can be left empty; said more after it, the same file gets all of it, and
  Files keeps the version before. Close on a talk that is not saved asks first.
  Saved talks, on Translate's first page, opens their folder in Files.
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
| Hear a translation | Built in a talk, by the phone's own voices; any line again with a tap; not for typed text | small |
| Copy one line of a talk | Built: a tap on the line, Copy | none |
| Phrasebook: translations starred and kept | Not built | medium: kept sealed in the person's storage and on their other devices |
| History | Not built, on purpose so far: words are gone on Close or a lock, and only Save keeps a talk | medium: the phrasebook's storage, off until the person turns it on; whether to have it is David's |
| Text selected in other apps, "Translate" in Android's menu | Not built | medium: Android's side, and the lock before anything shows |
| How Chinese is said (pinyin) | Not built | medium: a table of characters, and those said two ways |
| Handwriting | Not built; the phone's keyboard may have it | large: a model that reads strokes |
| Documents and websites | Not built | medium: text files and the app's own Pages first |
| On a computer | Not built: the tile is on phones only | large: the engine for each system |

### A talk's screen, beside Google's and Apple's

From their help pages (2026-12-29: support.google.com/translate/answer/6142474,
support.apple.com/guide/iphone/translate-in-person-conversations-n4pjjxr31uel);
neither app was tried.

| What | Theirs | Ours |
| --- | --- | --- |
| Each reads the whole talk in their own language | Google, face to face | Built: the other's words large, one's own small |
| A half turned to the person opposite | Both | Built; Turn for two side by side |
| Who speaks is told by itself | Both | Built, by the language |
| Hear a line again, slowly | Apple: Play, held for its speed | Built: Say again, always slow |
| Large words | Apple: one translation over the whole screen, for words and phrases | Four sizes (Aa), up to 37 px, in both halves; not one line over the whole screen |
| Going back while the talk goes on | Not said | Built |
| Finished talks kept | Google: a transcript is shown; keeping it is not said | Save only; a history is David's to decide |

### From Home to the first sentence, the first time

Counted in the page. The download's time is its size over the line's speed; the
rest is what was measured or calculated for the Pixel 9 (translator-live.md).

| To | Taps from Home | Downloaded | Waits |
| --- | --- | --- | --- |
| a phrase read | 3: Translate, Phrases, the phrase | nothing | none |
| the same, heard | 4: and Say it | nothing, if the phone has that offline voice | none |
| a typed sentence | 3: Translate, Download, Type text | 1.18 GB | the download, then up to 10 s |
| a talk on the screen | 4: Translate, Download, Start, Android's question for the microphone | the same | the download, then up to 10 s less what Start came later |
| a talk heard | 5: and Speak before Start | the same | the same |

1.18 GB takes 95 s at 100 Mbit/s, 3 min 9 s at 50 and 7 min 53 s at 20.

Languages one by one would save nothing: one file of 1,013 MB translates all of
them, and the 169 MB that listen know both spoken ones together. Typing alone
needs the 1,013 MB, 86% of the whole, so it could begin 27 s earlier at 50
Mbit/s; not built, as the engine reads both halves together.

### A traveller's day

Ten situations (2026-12-29), gone through in the page, its walk and the real
models on a computer; nothing on a phone. Google's and Apple's from their help
pages, neither tried; "not said" is that the pages found say nothing of it. A
talk is English and Mandarin; elsewhere it is typed text and phrases.

| Situation | Works | Awkward | Missing |
| --- | --- | --- | --- |
| Taxi | Phrases for the address, stopping, the price, the card. New: an address typed into the talk (Type), shown translated and as typed | - | - |
| Pharmacy | New: doctor, nearest pharmacy, "it hurts here", "I am allergic to this" | The translator does err; medicines are to be written down and checked | - |
| Menu | "The menu, please", "I would like this one", the allergy; a dish typed or pasted | Chinese characters cannot be typed by who doesn't know them | The camera, which Google has: David's to decide |
| Hotel desk | New: "I have a reservation"; else a talk or typed text | The desk's own language is a talk only in Mandarin or English | More spoken languages |
| Called while talking | A call that is taken stops listening and the voice, says so, and the talk goes on after it | A call longer than the lock's time ends the talk with its words | - . Theirs: not said |
| No network | Everything, once the 1.2 GB is there; phrases before it | The voice needs the phone's offline voice | - . Google offers live talk offline on Pixel 9 and later only; Apple with languages downloaded before |
| 10% battery | About 34 minutes of talk, from the 764 mA measured on the Pixel 9 (translator-live.md). New: a talk nobody speaks in ends after 5 minutes, where it ran until the battery was empty; at 10% the talk says so for a minute, once, and how to keep its words | - | - |
| Sun on the screen | Near-black on white, 16.7 to 1; words not final yet 8.1 to 1; up to 37 px | - | The screen isn't made brighter: the phone's own automatic brightness does |
| Old and slow | Pauses of 0.9 s after every third word: the words are heard nearly as well. Large words, Say again | The translation is rougher, since words are fixed before the sentence is known | A longer patience |
| Somebody interrupts | New: an answer in the other language is a line of its own without a pause (translator-live.md) | An answer with no gap is partly not heard. While the phone speaks aloud nobody is heard: new, both halves say so; earbuds avoid it | Two voices at once told apart |

### A conversation in Spanish

Gone through at a hotel's desk (2026-12-29), 15 turns on the real model on a computer,
1 to 3.5 s each; the page in its walk.

| What happens | Before | Now |
| --- | --- | --- |
| Them is Español | Type text opened: one text at a time | A talk both type, on the talk's screen |
| They answer | Swap put the translation into the box, to be typed over; everything around it was English | Their own empty box and buttons in Spanish |
| What was said before | Gone with the next text | Both halves keep it; Save keeps it for later |
| Hearing it | Not for typed text | Say again under any line, with the phone's Spanish voice |
| A wrong word nobody notices | "Peanuts too" was read as apples, Thursday as Monday | Translated back, under what the person typed |
| Their words into English | Good; "de guardia" (a pharmacy on duty) as a guard, "diez y media" as ten and a half, "vale" and "sí" left as they are | The same |
| Speaking instead of typing | Not in Spanish | The same: a speech model, or the microphone key of the phone's own keyboard, which may send the sound to its maker |

### The end of a talk, and a week later

| What a person does | Before (2026-12-29) | Now |
| --- | --- | --- |
| Presses Close, not having saved | The words were gone, without a question | Asked: Save, Don't save, or back to the talk |
| Presses Save | A file named by date and time | The same, and a name if they type one ("2026-12-29 14.05.09 Hotel.txt") |
| Saves, goes on, saves again | Two files, the second with all of the first | One file with all of it; Save shows only while something is not in it |
| Looks for it at once | The toast named the folder | The toast has Open |
| Looks for it a week later | Only from Files, by who knew the folder | Saved talks in Translate; in Files by its name, or by any word said in it, in either language (search.md) |
| Renames, deletes, takes a deletion back | In Files, as any file | The same |
| Locks the app before saving, or it locks itself | The words are gone | The same: nothing is kept that was not saved. Whether to have a history is David's |

Also new: Start after Stop goes on under what was said; it wiped the talk
without asking.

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

### Thirty sentences of a day out

Days, times, food, a key, a wallet, left and right, one after the other into each language,
with the times of day already mended (2026-12-29). A language with more than 6
wrong comes off the list; none has: Japanese 1, Portuguese 1, Russian 1, Ukrainian 1, French 2, Malay 2, Spanish 2, Turkish 2, Arabic 3, Dutch 3, Indonesian 3, Korean 3, Vietnamese 3, Czech 4, Chinese 0. Judged by the
one who built it, not by native speakers. What was counted:

| Language | English | Translation | What it says |
| --- | --- | --- | --- |
| Japanese | Can we move it to Tuesday? | 火曜日に移動してもいいですか？ | may I move on Tuesday |
| Portuguese | I take one tablet twice a day. | Eu tomo uma tablete duas vezes por dia. | a bar, not a pill |
| Russian | Peanuts too. It is serious. | Ананасы тоже. Это серьезно. | pineapples |
| Ukrainian | Peanuts too. It is serious. | Пауки також. Це серйозно. | spiders |
| French | How much is the taxi to the airport on Thursday morning? | Quel est le prix du taxi pour l’aéroport le mercredi matin ? | Wednesday |
| French | I take one tablet twice a day. | Je prends une tablette deux fois par jour. | a tablet of chocolate, or the device |
| Malay | We leave on Friday evening. | Kami berangkat pada malam Jumaat. | the night before Friday |
| Malay | Is the market open on Saturday? | Adakah pasaran terbuka pada hari Sabtu? | an open market, as in trade |
| Spanish | How much is the taxi to the airport on Thursday morning? | ¿Cuánto cuesta el taxi hacia el aeropuerto el lunes por la mañana? | Monday |
| Spanish | Peanuts too. It is serious. | Las manzanas también. Es algo serio. | apples |
| Turkish | Is the market open on Saturday? | Pazar günü pazar açık mı? | Sunday |
| Turkish | I am allergic to peanuts. | Peanoteye alerjim. | "Peanote" is no word |
| Arabic | Two tickets, not three. | طريقتان تذكرة، لا ثلاثة. | two ways, not tickets |
| Arabic | Do not turn left here. | لا تدير اليمين هنا. | do not turn right |
| Arabic | The shower is broken. | الدشة معطلة. | "الدشة" is no usual word |
| Dutch | Peanuts too. It is serious. | Peanuts ook. Het is ernstig. | the English word stayed |
| Dutch | I am allergic to peanuts. | Ik ben allergisch voor aardpeper. | "aardpeper" is no word |
| Dutch | No peanuts, please. | Geen aardpeper, alstublieft. | "aardpeper" is no word |
| Indonesian | We leave on Friday evening. | Kami berangkat pada malam Jumat. | the night before Friday |
| Indonesian | Peanuts too. It is serious. | Kacang polong juga. Ini serius. | peas |
| Indonesian | My tooth hurts. | Gumuku sakit. | "gumuku" is no word |
| Korean | No peanuts, please. | 땅콩은 괜찮아요. | peanuts are fine |
| Korean | Is the tap water safe to drink? | 물은 마셔도 안전한가요? | any water |
| Korean | Turn right after the bridge. | 다리에서 오른쪽으로 돌아가세요. | at the bridge |
| Vietnamese | Is the market open on Saturday? | Thị trường có mở cửa vào thứ Bảy không? | the market of trade |
| Vietnamese | Peanuts too. It is serious. | Cá ngựa cũng vậy. Điều này rất nghiêm trọng. | seahorses |
| Vietnamese | Turn right after the bridge. | Rẽ trái sau cầu. | left |
| Czech | Peanuts too. It is serious. | Hřebíčky také. Je to vážné. | cloves |
| Czech | Turn right after the bridge. | Obratěte doprava po mostě. | along the bridge |
| Czech | I need a receipt. | Potřebuju účet. | the bill, or an account |
| Czech | The shower is broken. | Sprejový kohout je rozbitý. | a spray tap |

"Peanuts too. It is serious." went wrong in seven of them, and "I am allergic to
peanuts" in two: the words of an allergy are safer in Phrases, which no model
translates. "Translated back" shows most of these, and also doubts right ones: it
read the Portuguese Thursday as Friday.

### The sign on words that hurt

Sentences from English into 15 languages by the real model, those with one of
the 15 words or its "not" wrong counted by hand (2026-12-29, not by native speakers):

| | Translations | Wrong there | Got the sign | Got it needlessly |
| --- | --- | --- | --- | --- |
| The thirty of a day out | 450 | 15 | 15 | 4, then 1 |
| Thirty about food and medicine | 450 | 26 | 23, then 26 | 19, then 4 |
| The 24 the languages were chosen by, not used for the rules | 360 | 6 | 4 | 3 |
| FLEURS, translated by people, both ways | 9,710 | none | - | 90 (0.9 %), then 46 |

"Then" is after rules were mended for what the row showed, so the first
number is the one to expect of new sentences. The two missed: "never more than
four" tablets became "never more than four times" in Russian and Ukrainian.

Numbers, times, weekdays, "at most" and "at least" (2026-12-29). The rules were
made on the 60 sentences above, 30 more about numbers and FLEURS' test part, then
frozen, and only then met these:

| New to the rules | Translations | Wrong there | Got the sign | Got it needlessly |
| --- | --- | --- | --- | --- |
| Thirty about doses, prices, trains and days, into 15 languages | 450 | 18 | 8, then 16 | 21, then 2 |
| Twenty of the kind from Chinese into English | 20 | 0 | - | 1 |
| FLEURS' dev part, translated by people, both ways | 4,248 | not read | - | 155 (3.6 %), then 109 |

"Then" is after rules were mended for what the row showed; the first number is the
one to expect. Eight of the ten missed were one sentence, "every second Sunday",
made "every Sunday". Still missed: "Wednesday instead of Tuesday" turned round in
Chinese, and 86 made 80 and six tenths in Arabic.

**The voice's wait**, two recorded talks of 2.5 minutes (22 sentences read in
English, 24 in Mandarin, nearly all with a number) through the real listener and
translator:

| | English | Mandarin |
| --- | --- | --- |
| Pieces for the voice | 267 | 214 |
| Held back | 11 | 43 |
| Held, median and longest | 0.33 s, 0.5 s | 0.41 s, 1.4 s |
| Signs that came, and went again | 3, 1 | 8, 3 |
| The numbers two, three, five and six all made nine: said wrong | 21 | 15 |
| Said before their sign | 0 | 0 |

A word whose translation only lacks something waits half a second at most, as the
last words said are often translated later; it gets its sign when three more
words have come, or at the end of the line. So an allergen lost at the very end of
a line may be said before its sign. A number nobody said waits until its sign is
there.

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
