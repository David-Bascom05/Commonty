# Text in photos: what is built

The spec is [Text in photos](photos.md). This page says what the code does, what was measured, and what is open.

## The reader

`core/ai/reading` takes a picture and gives lines: the text, its four corners, where each character ends, and how sure the
model is, in the order a person reads them. It knows nothing of Photos and nothing of an engine: a model is two networks
behind one small trait (`reader::Net`) and its list of characters. The engine's side comes in a part of its own.

1. The picture is looked at twice, 960 and 1280 points long. In the first look lines that stand close stay apart, in the second
   small letters show; where one look has several lines and the other one box over them, the several are taken. Each time the first network says of each point how likely it is a line's.
2. Patches of such points become boxes, which may be turned.
3. If one runs up or down, the picture is looked at turned by 90° too: letters on their side are found in pieces otherwise.
4. Each box is laid straight, 48 points high, and the second network reads it, a few lines at once. A line it is unsure of
   is tried upside down.

`fits` says what a part of a line is, by its form alone: phone number, mail address, link, address, date, code, card or
account number, name. It opens nothing. A link with letters that only look like ours, with a name before the host or with
another scheme than http is none.

## The model

| | |
|---|---|
| Model | PP-OCRv6 small, finding and reading (Chinese, English and, by its makers' word, 48 more languages) |
| Source | PaddlePaddle on Hugging Face: `PP-OCRv6_small_det_onnx` at `28fe5895`, `PP-OCRv6_small_rec_onnx` at `b8f84f0b` |
| Licence | Apache-2.0, code and weights |
| Training data | PaddleOCR's own collection, made and gathered pictures. Its makers give the weights out under Apache-2.0; they publish no full list of the sources, so none can be checked here |
| Size | 9.9 MB and 21.2 MB, and 0.2 MB of characters |

It is meant for the engine that AI and Dictation use (ggml), straight from the published ONNX files: no file is made from
them beforehand, and no runtime is added. The runner of small networks is shared with People; it lacks some steps this model
takes, and until it has them no app reads text.

### Measured

With a runner of our own on ggml, made to prove the model, on 4 cores of a shared Xeon at 2.1 GHz, beside ONNX Runtime with OpenCV as the original:

- The same numbers in, the networks' answers differ by 0.00003 at most.
- 24 made-up pictures (sign, receipt, letter, screen; English and Chinese; straight, and turned with perspective, blur,
  shade and noise), 1161 words, a Chinese character counted as a word: 1159 right here, 1158 with the original.
- Time for one 1600 × 1200 picture: 0.5 to 0.9 s here, 0.4 to 0.7 s with the original. A shelf with 60 small lines: 2.5 s.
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
- Phones: the engine is not built for Android yet, so nothing is read there.
