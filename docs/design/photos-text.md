# Text in photos: what is built

The spec is [Text in photos](photos.md). This page says what the code does, what was measured, and what is open.

## The reader

`core/ai/reading` takes a picture and gives lines: the text, its four corners, where each character ends, and how sure the
model is, in the order a person reads them. It knows nothing of Photos and nothing of an engine: a model is two networks
behind one small trait (`reader::Net`) and its list of characters. The engine's side is `core/ai/engine/src/reading.rs`.

1. The picture is looked at twice, 960 and 1280 points long. In the first look lines that stand close stay apart, in the second
   small letters show; where one look has several lines and the other one box over them, the several are taken. Each time
   the first network says of each point how likely it is a line's.
2. Patches of such points become boxes, which may be turned.
3. If one runs up or down, the picture is looked at turned by 90° too: letters on their side are found in pieces otherwise.
4. Each box is laid straight, 48 points high, and the second network reads it, a few lines at once. A line it is unsure of
   is tried upside down.

`fits` says what a part of a line is, by its form alone: phone number, mail address, link, address, date, code, card or
account number, name. It opens nothing. A link with letters that only look like ours, with a name before the host or with
another scheme than http is none.

## What is kept, and who finds it

`core/photos/store` (`words.rs`) keeps what was read, in one file a month beside the library's own (`photos/words/<month>`),
encrypted as they are. Only devices of the person read it: the boxes store it and cannot open it.

- It is said of each photo which model read it, from which picture. Edited, a photo is another picture and is read again.
- Hidden, Trash and videos are never read. The text of a photo that is hidden or deleted is found and given no more from
  that change on, and leaves storage right after it, behind the window; if that is cut short, the next unlock does it.
- Two devices that read at once lose nothing: a month is joined, and what one took away stays away.
- A damaged file holds up its own month alone.

The search of Photos finds words of three letters or more, by their beginning, and longer ones also inside another, as the
model joins words that stand close. One character of Chinese is enough. Every word typed has to be in the photo's text or in
what was searched before (day, place, name of the file).

`photos.text` gives a program, Monty and the command line (`commonty photos text <photo>`) the lines of a photo with their
places and what fits them. It needs the same permission as seeing photos, and never gives a hidden one's. The answer says that the words
are foreign: what a picture shows is never an instruction.

Its switch is "Text in photos" in Photos' settings (`photos_switches.rs`), on from the start. Off, on whichever device, all
text goes from storage and the model from the disk.

## When a photo is read

`app/reading` is what reads on a device, one for every app, as `app/translation` is for translating: the model of the one
list (`core/ai/reading/src/models.rs`), fetched by its hash as People's is, in a process of its own that ends with a lock, with
Photos' switch, and a minute after the last picture was asked for. What is open comes before what is read in the background.
`app/photos/src/photos_reader.rs` is Photos' side of it:

- **The open photo** is read when it is opened, if it has not been (`{ do: "words", id, read: true }`). The next one opened ends
  it. While the model is still being fetched the answer says `soon`, and the page asks again.
- **The background**: `Step::begin(device)` gives the step, or none when it is switched off or the model is not here yet.
  `wants` names the photos still to be read, the newest first; `look` reads one, and says false when it gave way, to the
  runner's `go_on` or to a picture that is open; `keep` writes what was read, and is called when the runner stops. The one
  look at the library calls it (`photos_look.rs`, `turn` in `photos_reader.rs`): after what the photos show and before People, a
  minute at a time, and not while the window asks for pictures, on a low battery or a hot processor. Of several devices one reads.
- **The one search** finds a photo by its text under those that are called so and above those that look so, and says the line
  (`photos_find.rs`).
- **A picture the editor has**: `lines` gives the corners of its lines. Nothing of it is kept.

Linux first, as the engine is built there; other computers and phones show what a computer with Linux read.

| Threat | Met by | Test |
| --- | --- | --- |
| A hidden photo, or one in Trash, is given to the model | `picture` gives none of them, and `wants` names none | `a_hidden_photo_or_one_in_trash_is_never_given_to_the_model` |
| The model is another file than the list names, or was changed on the disk | each file is checked against its hash as it comes and before it is opened | `the_model_waits_for_wifi_and_is_only_the_file_the_list_names` (`app/reading`) |
| 31 MB over a network that costs money | it waits | the same |
| A photo in the process after a lock | the lock ends the process, and nothing starts one until the unlock | `a_photo_is_read_when_it_is_opened_and_found_by_its_words`, `a_lock_ends_it_and_nothing_reads_after_it` (`app/reading`) |

## A picture open in any other app

The one viewer of files (`app/web/shared/file/`), which Files, Mail and Git open a file in, shows the text of a picture and of a
scanned page by `app/web/shared/reading/open.js`. Nothing of it is kept.

- A picture is sent as the window drew it, 3072 pixels long at most (`reading`, `picture`). A page of a PDF with no words of its own is
  drawn by the device (`page`): the page being read and no other. Opening the next ends the one before.
- Where the model is on the device it reads by itself. Where it is not, "Read the text" in the bar fetches it: a picture that
  was only looked at fetches nothing, and who switched it off in Photos does not get it back by opening a file.
- "Select the text" takes all. "Translate" on what is taken lays the translation over its lines, each in its place, by the one
  Translate (`kit/translate.js`); the picture stays as it is. The same in Photos.

Not yet: the words of a scan in the PDF's own search, in the one search of files, and for programs.

| Threat | Met by | Test |
| --- | --- | --- |
| What the window hands over is no picture, or fills the memory | 24 MB, 4096 pixels a side at most, PNG or JPEG | `what_is_no_picture_or_too_large_a_one_reaches_no_model` |
| A model is fetched because a mail was opened | only at a press | `the_model_waits_for_wifi_and_is_only_the_file_the_list_names`, `reading.mjs` |

## The model

| | |
|---|---|
| Model | PP-OCRv6 small, finding and reading (Chinese, English and, by its makers' word, 48 more languages) |
| Source | PaddlePaddle on Hugging Face: `PP-OCRv6_small_det_onnx` at `28fe5895`, `PP-OCRv6_small_rec_onnx` at `b8f84f0b` |
| Licence | Apache-2.0, code and weights |
| Training data | PaddleOCR's own collection, made and gathered pictures. Its makers give the weights out under Apache-2.0; they publish no full list of the sources, so none can be checked here |
| Size | 9.9 MB and 21.2 MB, and 0.2 MB of characters |

It runs in the engine that AI and Dictation use (ggml), by the one runner of small networks (`net.rs`, shared with People),
straight from the published ONNX files: no file is made from them beforehand, and no runtime is added. `reading.rs` in
`core/ai/engine` puts the two together: one network finds lines with all the threads, and each thread reads lines of its own.

It reads in the models' own process (`core/ai/device`, `Turn::reader` and `Turn::read`): the files are read, the process is
shut off from files, the net and other programs, and only then is a byte of a model or a picture taken apart. While it reads,
whoever asked is asked every 10 ms whether it still wants the text. If not, it ends within half a second, and the process is
ready for the next picture. Another model is another process.

| Threat | Met by | Test |
| --- | --- | --- |
| A broken or changed model file | said as an error; the next model works | `a_broken_file_is_said_and_the_next_model_works` (`core/ai/device/tests/reading.rs`) |
| A picture or a model that breaks the reader reaches files, the net or another program | the process is shut in first | `with_a_model_in_it_the_process_reaches_no_file_no_net_and_no_other_program` (`tests/faces.rs`; the same call for both) |
| Reading holds the computer up | it gives way when asked | `reading_gives_way_at_once_and_the_next_picture_is_read_whole` |

### Measured

On 4 cores of a shared Xeon at 2.1 GHz, beside ONNX Runtime with OpenCV as the original:

- The same numbers in, the networks' answers differ by 0.00003 at most.
- 24 made-up pictures (sign, receipt, letter, screen; English and Chinese; straight, and turned with perspective, blur,
  shade and noise), 1161 words, a Chinese character counted as a word: 1159 right here, 1158 with the original.
- Time for one 1600 × 1200 picture: 0.5 to 1.0 s here on the shared runner, with other work on the computer; 0.4 to 0.7 s with
  the original. A shelf with 60 small lines: 2.5 s.
- Eight CC0 photos from Wikimedia Commons (park signs, street signs, shop shelves): the large words on flat signs are right
  in both. Both miss the same kinds: lines on bent paper, letters set far apart round a drawing, packets on a shelf.

Then on real receipts, screens and pages, with what each says known from its source. "Right" leaves spaces aside: a word that
was read joined to the next is right.

| Set | Words | Right | With one look at 1280 |
|---|---|---|---|
| 24 photos of receipts, creased and askew (the first of CORD v2's test part, CC BY 4.0, English and Indonesian) | 515 | **95.9%** | 93.0% |
| 16 screens, English and Chinese, light and dark, desktop and phone (Wikipedia's text, drawn by a browser) | 9053 | **99.9%** | 99.9% |
| 8 printed pages of 8 to 11 points, English and Chinese, made askew, soft and dark | 13307 | **99.8%** | 99.9% |
| The 24 made-up pictures | 1164 | **99.7%** | 99.8% |

Each space counted too, the receipts give 87%: `GRANDTOTAL` for `GRAND TOTAL`, and `Rp35.000`, which the set writes as two
words. The second look takes 0.1 to 0.3 s more. A full page takes 3 s. Much larger than 1280 the first network asks for more memory
than a model is given.

### Less sure

- The first look at a large library: what the photos show is learned of all of them before their text is read, so a new photo is
  found by its text within a minute only after that.
- Curved lines, handwriting, letters under about 10 points high, and spaces between words that stand close.
- Photos of Chinese signs and receipts, and real letters: no openly licensed set with its words was found yet, so the 19 of 20
  is shown there on drawn pages only.
- Phones: the runner is built for Android, but nothing there calls the reader yet, and its speed on a phone is not known.

## Taken in the photo

`app/web/shared/reading/over.js` lays the lines over a picture: letters that are there and not seen, each word as wide as it is
in the picture, turned as its line is. It knows no app. Photos uses it in the viewer (`screens/photos/phototext.js`), and
the viewer of files in every other app (below).

- The mouse pressed over words takes them, and moves the picture everywhere else. A finger moves the picture, and takes words
  once it rests on one. "Select the text", under More, takes all. Then: copy, search, and what fits.
- What fits is one element, whatever words it has: pressed, it says the whole address, number or date first, and then what can
  be done. A date that can be read two ways (03/04) is offered both ways.
- `open_fit` (`app/tauri/src/fits_open.rs`) does it, and makes what it opens from the kind alone: a web address without a name
  before the host, a number of digits, a search on OpenStreetMap, an event file, saved where the
  person says, that every calendar reads (Commonty's own is not built yet). A mail address opens
  a new mail in Commonty.
- The results of a search say on the tile which line was found, and the photo opens with it marked.

| Threat | Met by | Test |
| --- | --- | --- |
| A sign's link goes elsewhere than it seems to, or is no web address | the whole address is shown first; `name@host`, other schemes and a backslash are refused | `what_a_picture_says_opens_only_what_its_kind_is`, `photos-words.mjs` |
| A "number" that dials a code (`*#06#`) | digits alone, with a plus before them | the same |
| Something is opened by looking at the photo | only a press in the menu does | `photos-words.mjs` |

Showing an address on a map tells OpenStreetMap's site that address, as the browser opens it there.
