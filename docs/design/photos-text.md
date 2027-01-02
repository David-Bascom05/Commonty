# Text in photos: what is built

The spec is [Text in photos](photos.md). This page says what the code does, what was measured, and what is open.

## The reader

`core/ai/reading` takes a picture and gives lines: the text, its four corners, where each character ends, and how sure the
model is, in the order a person reads them. It knows nothing of Photos and nothing of an engine: a model is two networks
behind one small trait (`reader::Net`) and its list of characters. The engine's side is `core/ai/engine/src/reading.rs`.

1. The picture is looked at twice, 960 and 1280 points long. In the first look lines that stand close stay apart, in the second
   small letters show; where one look has several lines and the other one box over them, the several are taken. Each time the first network says of each point how likely it is a line's.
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

`photos_words.rs` (`app/photos`) is the one place the background look at pictures calls: `wanting` for the photos that are
still to be read, `picture` for one of them, `keep` for what was read, `forget` when reading is switched off. Nothing calls it yet.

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

- Curved lines, handwriting, letters under about 10 points high, and spaces between words that stand close.
- Photos of Chinese signs and receipts, and real letters: no openly licensed set with its words was found yet, so the 19 of 20
  is shown there on drawn pages only.
- Phones: the runner is built for Android, but nothing there calls the reader yet, and its speed on a phone is not known.
