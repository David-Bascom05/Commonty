# Search by what is in a photo: what is built

The spec is in photos.md, Search by what is in a photo. This page says what
there is, what was measured, and what is open.

Built: the model on our own engine, in a crate of its own (`core/looks`), which
knows of no app and no account, and the index of what it saw (`index.rs`). Not
built: the look at the library behind the window, the download of the model.

## How it works

A model has two networks. One turns a picture into 768 numbers, the other a line of
words; they were taught so that a picture and the words for it lie near each
other. Each number is kept as one byte. A search compares the line with every
picture and takes the nearest.

- `core/ai/engine` runs the networks (`looks.rs`, `native/shim_looks.cpp`) with the
  ggml that is there for the other models. No library was added for it.
- `core/looks/picture.rs` decodes a picture and cuts it into patches. The bytes may be
  anyone's, so the size is read and bounded before anything is decoded.
- `core/looks/pieces.rs` cuts words into the model's pieces, as its authors' own
  reader does. The table of 256,000 pieces is in the model's file.
- `core/looks/vectors.rs` holds the bytes and finds the nearest.
- The words' network is mostly a table with a row for each piece. Rows are read from the
  file as a line needs them, so it takes little memory and opens fast.

## The index

What a picture shows is kept as files in the app's own storage, which seals them as it
seals the pictures and brings them to the person's other devices. So a picture
is looked at once, and no box sees more than sealed bytes.

- `<prefix>/<model>/<name>`, up to 512 pictures a file. The name is made from what is in
  it, so two devices never write over each other.
- A file is never changed. To take a picture out, the file is written anew without it
  and the old one deleted. What storage holds of a deleted file, and how long, is
  storage's own rule.
- A row has the picture, which state of it was looked at (its edits), and one vector, or
  several for a video. A picture whose state is another now is looked at again.
- Two devices that looked at the same picture do no harm: the file whose name comes first
  counts, and a sweep takes the picture out of both.
- A file that does not read is left out and its pictures are looked at again. One of a
  later version is left as it is, and so is a part of a row that is not known here.
- 20,000 pictures take about 16 MB, in storage and in memory while the app is open.

| Threat | What stops it | Test (`core/looks/src/index/tests.rs`) |
|---|---|---|
| A hidden or deleted photo is found still | its rows leave memory at once and every file they are in | `a_hidden_or_deleted_picture_leaves_nothing_in_any_file`, `a_sweep_that_failed_is_done_by_the_next` |
| Numbers made by another model are compared | each file names its model, and its folder does | `another_models_numbers_are_never_compared` |
| A damaged file stops the search | every length is checked, the file is left out | `a_damaged_file_is_left_out_and_a_later_versions_is_left_alone` |
| An older app breaks what a newer one wrote | a later version's file and a part it does not know are kept | the same, `what_a_later_version_says_of_a_picture_outlives_a_sweep` |

## The model

| | SigLIP 2 B/32, 256 px | SigLIP 2 B/16, 224 px |
|---|---|---|
| Source | `google/siglip2-base-patch32-256` | `google/siglip2-base-patch16-224` |
| Licence, code and weights | Apache-2.0 | Apache-2.0 |
| Training data | pictures with their texts from the web, collected by Google and not published | the same |
| Size at 8 bits, pictures / words | 107.9 MB / 303 MB | 101.3 MB / 303.2 MB |
| One picture, 4 threads, decoding included | 52 ms | 153 ms |
| One line of words, 4 threads | 44 ms | 44 ms |
| Likeness to the original, at 8 bits | 0.9988 to 0.9997 | not measured |

Not taken: MobileCLIP 2, whose weights are for research only.

**B/32 is chosen**: three times as fast at pictures, for about one point of accuracy with
short words. On two threads B/16 would need well over the hour the spec allows for 20,000 photos.

### Accuracy

On the 3,600 pictures of Crossmodal-3600 (Open Images, CC BY), with captions
written by people in each language. The caption of one picture is looked for among all
3,600: how often that picture is first, and among the first five.

| B/32 | first | among five |
|---|---|---|
| German | 68.4 % | 89.3 % |
| English | 52.8 % | 79.1 % |
| Chinese | 40.6 % | 67.0 % |

The captions of each language were written by themselves, those in German more exactly than
those in English, so the languages are not alike as tests. A search is seldom a
caption, so short words were measured too: 70 things people look for (from the
labels people gave Open Images), all pictures with the thing wanted, as mean average
precision.

| 70 short words | B/32 | B/16 |
|---|---|---|
| English | 88.0 % | 89.3 % |
| German | 86.5 % | 87.4 % |
| Chinese | 85.3 % | 86.3 % |

**English and Chinese are held to one bar by the spec.** With short words they
are 2.7 points apart; with long captions Chinese is 12 points behind.

Weak matches are left out below a likeness. What is kept of the right ones, and
how many of those shown are right:

| Cut at | English | German | Chinese |
|---|---|---|---|
| 0.05 | 92.8 / 69.4 % | 89.0 / 70.9 % | 85.4 / 73.2 % |
| 0.06 | 87.7 / 75.3 % | 81.9 / 76.1 % | 75.8 / 77.7 % |
| 0.07 | 80.1 / 82.0 % | 73.1 / 82.7 % | 63.0 / 83.0 % |

A tile of the library is the middle of a photo, cut square. Looked at that way the right
picture is among five 1 to 2 points less often (German 89.3 to 87.9, English
78.8 to 77.2, Chinese 67.7 to 66.2 %, on 1,200 captions).

### Speed

On a rented machine with a Xeon of 2.3 GHz, 4 cores, no graphics card. Another
measurement on it at the same time makes these times longer, never shorter.

| B/32 | 1 thread | 2 | 4 |
|---|---|---|---|
| One picture | 182 ms | 96 ms | 52 ms |
| One line of words | 165 ms | 85 ms | 44 ms |
| Comparing 100,000 pictures | 5.5 ms | 2.7 ms | 1.3 ms |
| 20,000 pictures, worked out from these | 1 h 1 min | 32 min | 17.5 min |

The networks open in 45 ms (pictures) and 167 ms (words).

- **20,000 photos within an hour**: met from two threads on; with one it is a minute over.
- **50 ms from a key to the photos at 20,000, 100 ms at 100,000**: the model and the
  comparing take about 45 ms with four threads. That leaves 5 ms for the library and
  the page, so the first is **not surely met**; the second is. What helps: words
  already asked are kept; a graphics card; a smaller network for words.

## Open

- Where the converted files lie. Commonty's own release files, as Translate's
  do; they are not there yet.
- Speed on a real laptop, a phone, a graphics card, Windows and Mac.
- A model for words that is as good in Chinese captions as in English.
