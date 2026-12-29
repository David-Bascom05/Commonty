# The translator in the app

The screen and the phone's side of the live translator, first version. The
engine is `core/translate` (translator.md, translator-live.md); this is what
`app/translate` puts around it. Android first.

## The screen

Its own tile on Home, until Dictation is built and it becomes one of its
modes. The tile is there only on a phone with 11 GB of reported memory or
more; a computer has none until the translator works there. On a phone with
less it is neither on Home nor in Settings, and nothing is downloaded.

- **Before a talk.** Your language and theirs, with one button to swap them;
  Listen only; Speak; Start. The choices are remembered. The first time, a
  line says to tell the other person.
- **Talking.** While a talk runs the screen is the talk's: no header and no
  bar above it, only the panes and the row between them; they are back after
  Stop. Stop answers at once: what was not yet translated is dropped. Two panes, theirs turned to face them. Committed words are
  solid, what is still being heard or drafted is grey, a tap shows the
  original. Listen only has one pane. Stop, text size, Speak; once stopped,
  Save and Close.
- **Type text.** Text typed or pasted, up to 5,000 characters, in either of
  the two languages; the app tells which. It is translated when nothing was
  typed for 0.4 s, whole sentences at a time and its lines kept, and a change
  translates again only the piece it is in. Copy takes the translation. The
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
  deletes them. The address is one constant, `apps::TRANSLATE_FILES`
  (app/core): a release of this repository, which sends on to another host, so
  a cut download asks anew and goes on there by a Range request. No answer is
  read for more than 20 s: a connection that went silent is asked anew by
  itself.
- **The other way in.** Choose folder takes the files from a folder the person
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
| Typed or pasted text | Built, English and Chinese | none |
| Conversation: two people, one phone, each reads their own side | Built: it tells who speaks by the language, and translates while they speak | none |
| Text while someone speaks (Transcribe) | Built: Listen only | none |
| Offline | Built: all of it, always, and nothing is sent anywhere; one pair, 1.2 GB, where Google has dozens of smaller ones | none |
| Languages, for text | Not built: 2, Google has over 200. The translator already on the phone lists 33 | medium: the request names the language; a list to choose from; each language measured before it is offered |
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

**Most wanted that needs nothing new: more languages for typed text.** The
translator's file stays the same. Tried on a computer with that very file, one
sentence each into 14 languages and back to English (Spanish, French, German,
Portuguese, Italian, Russian, Japanese, Korean, Arabic, Hindi, Vietnamese,
Turkish, Polish, Ukrainian): the sense came through in all of them, but not
every detail. Into Polish, Tuesday became Monday; back from Korean, Wednesday; back
from Arabic, 2 p.m. became 2 a.m. So each language is measured on a public test set first,
and one that gets such things wrong too often is not offered.

## On the phone

A foreground service of the microphone type, with its notification and Stop.
The permission is asked at the first Start; the service starts only while the
app is in front; the screen stays awake. A lock closes the microphone, drops
the engine and wipes every word.

While a talk runs and the app is on the screen, the talk counts as use: the
idle time does not end it. With the screen off or the app left, the lock's
rules are as they are everywhere else
(`contract::a_running_talk_counts_as_use_and_nothing_else_of_it_does`).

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
  speed up to 1.3 times it for what has waited a second or takes 1.5 s to say. The screen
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
1.2 GB to download.", with Use mobile data (off), Download and Choose folder.
While it downloads: how much of the 1.2 GB is here, a bar, Cancel. Cut off, it
says how much is left, and Resume.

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
