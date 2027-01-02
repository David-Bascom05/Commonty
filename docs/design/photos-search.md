# Search by what is in a photo: what is built

The spec is in photos.md, Search by what is in a photo. This page says what
there is, what was measured, and what is open.

Built: the model on our own engine, in a crate of its own (`core/looks`), which
knows of no app and no account; the index of what it saw (`index.rs`); the model on a
device (`app/looks`); the look at the library behind the window and what is found by it
(`app/photos/src/photos_by_look.rs`, `photos_find.rs`). A phone with 64 bits looks itself too. Not built:
Windows and Mac.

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

## The look at the library

On a computer with Linux, unasked, while Photos is switched on in the account.

- **The model comes by itself**, checked against the hash in `core/looks/src/models.rs`, and not
  over a line the system calls metered. Settings say how far it is.
- **It runs in the engine's own process**, which can reach no file and no network once the model
  is open (`core/ai/device/src/worker/looks.rs`). The one that looks at pictures has the lowest
  priority; the one that reads words is another, started when the search field is chosen.
- **Order:** the newest photo first, from the square tile of 256 pixels the library has; then videos,
  each first by its own picture and later by four more out of its length. A photo that comes in is next, whenever it was taken,
  and the others' turn comes right after it, however long the look at the rest goes on.
  After those it takes one step of People's look (photos-people.md): there is one runner.
- **It gives way:** to the person looking at photos, at once; below 30 % of the battery; for a minute
  when the processor had to slow down for heat. Between two photos it rests half as long as it worked, on a
  battery three times as long.
- **One device looks at a time.** It says so in a small sealed file, `photos/looking`, with a time; another
  takes over ten minutes after that. Two that look at once cost time and do no harm.
- **Kept** each 512 photos or every 20 seconds, which is when they are found here and go to the other devices.
- **A picture that breaks the reader** is noted as looked at with nothing seen, and the next is taken.
- **An edit** changes the photo's state, so it is looked at again.
- **Hidden, Trash, others' photos in shared albums** are never looked at. Hiding or deleting takes the
  numbers from memory before the answer, and from the files behind it.
- **The switch** (Settings, Done by itself) ends it, and deletes the numbers from all devices and the model
  from this one.

`photos/l/` and `photos/looking` are new names in storage. An app from before them does not read
them and leaves them as they are; a photo it hides or deletes is taken out by the next newer
app that runs, and is not shown there meanwhile, as the library says what may show.

## What is found

- What is called so comes first (days, places, albums, names, people), what looks like the words under it,
  the nearest first, none twice, from a likeness of 0.06 up. In Photos' own view that is the
  last part, "Looks like this".
- Years, months and days in the words narrow both, and are not asked of the model.
- One or two Latin letters are not asked of it: they mean nothing yet.
- A program finds by looks only among the photos it may see: `photos.list` with `looks_like`, `find`,
  `commonty photos list --looks-like`, `commonty photos find`.

| Threat | Test (`app/photos/src/e2e_look.rs`) |
|---|---|
| A hidden or deleted photo is found, or its numbers stay | `photos_a_hidden_or_deleted_photo_is_found_by_nothing_and_its_numbers_go` |
| The lock or the switch leaves something | `photos_a_lock_ends_the_look_and_the_switch_takes_all_of_it` |
| A box reads what is in a photo | `photos_one_device_looks_and_the_other_finds_and_a_box_sees_only_sealed_bytes` |
| A program finds more than it was given | `photos_a_program_finds_by_looks_only_in_the_albums_it_was_given` |
| A broken picture stops the look | `photos_a_picture_that_cannot_be_read_stops_nothing` |

These run with a model of a few kilobytes made by hand (`core/looks/src/made_up.rs`), which knows
three colours, in the real process.

## The family library

A space's library is found in the one search beside the person's own photos, and from its own page (`app/photos/src/photos_family_find.rs`):
by day, by who added a photo, and by what it shows. What is found opens in the library.

- Every member's own device looks at it, after the person's own photos: the libraries of the spaces that give them Photos,
  opened there before or not, asked of the boxes at most every ten minutes, and at once when the change feed tells of one.
- It looks at the tiles this device keeps of shared albums, or at the screen picture where a tile was let go.
- What is learned stays on that device: `photos-family-<account>/texts`, sealed to its key, as Files' pictures are. A member
  with two computers has it looked at on both; nothing of it goes to the other members, or to the person's other devices.
- A photo taken out of the library, or a library that is no longer the person's, is found no more and its numbers go at the next
  look. The switch takes all of them, and so does the end of the device's membership of the account.
- Shared albums are not looked at. A program is given nothing of a family library.

| Threat | Test (`app/photos/src/e2e_family_find.rs`) |
|---|---|
| Found or kept after it was taken out, the person left the family, the switch went off, or the device left the account; learned numbers in the person's storage; a program reads it | `photos_a_familys_library_is_found_on_each_members_own_device_and_nowhere_else` |

## Files

Pictures among the person's files (JPEG, PNG, WebP, GIF, up to 32 MB) are found by what they show too, after those
found by name and by what they say, in the one search and on Files' own page (`app/files/src/pictures.rs`).

- They are looked at behind the window, after the texts are read, the newest first, by the same model in the same process.
- What they show is kept on this device alone, as the texts are: `files-pictures-<account>/texts`, sealed to this device's key
  (`app/looks/src/kept.rs`). Each computer looks for itself. A phone does not look at them (A phone, below).
- A picture is known by what is in it: renamed or copied it is not looked at again, and deleted its numbers go at the next look.
- There is a model only while Photos' switch is on; without it the numbers go at the next look.
- Not looked at: a shared space's files, and videos.

| Threat | Test (`app/files/src/pictures/tests.rs`) |
|---|---|
| Someone reads the disk, or comes to a locked device; numbers left once switched off | `what_the_pictures_show_is_sealed_goes_with_the_lock_and_with_the_model` |

## Mail

A message is found by a picture sent with it, under the messages that say the words (`app/mail/src/pictured.rs`).

- Looked at behind the window after the list's first words, from messages that are on this device. None is fetched for it, so
  a message that left the device before the model came is not found by its pictures until it is here again.
- Spam and the Trash are never looked at nor found; put there, a message's numbers go at the next look.
- Kept on this device alone, as Files' are: `mail-pictures-<account>/texts`.
- With a sign of Mail's in the words (`from:ann`) no picture is looked for. The chips narrow pictures too.
- On Home and in the one search. Mail's own list does not show them yet.

| Threat | Test (`app/mail/src/pictured/tests.rs`) |
|---|---|
| Spam or the Trash is found; something is left after the lock or the switch | `a_mail_is_found_by_a_picture_sent_with_it_and_never_spam_nor_the_trash` |
| A box is asked for a message because of its pictures | `no_message_is_fetched_for_its_pictures` |

## A phone

An Android phone of 64 bits with 3 GB of memory or more searches by itself, without a network too, and looks at photos itself
(`app/looks/src/within.rs`). A TV, a smaller or older phone and the iPhone find by names, days and places.

- **Searching** needs the two files (411 MB, fetched over Wi-Fi alone) and the index other devices made. What reads words leaves the
  memory a minute after the last search.
- **Looking** is the same runner as a computer's. It looks only while the phone charges, and while no other device says that it
  looks. It waits when the phone says it is warm. Another device's numbers are never made again.
- **Within the app**: a phone gives an app no second process for this. So it opens only the two files of Commonty's list,
  checked by their hash, and only the library's own small pictures, which the person's devices made. Pictures in Files and Mail,
  which anybody may have sent, are not opened on a phone.
- A lock, or the switch, ends it after the one picture or line under way, and that one's answer is thrown away.

| Threat | Test |
|---|---|
| The look or the words go on after the lock; another file is opened in the app | `what_looks_within_the_app_ends_with_the_lock_and_opens_no_file_but_the_lists` |
| A phone's battery is spent on it | `a_phone_looks_only_while_it_charges_and_finds_what_is_known_without` |

Measured: the real model built for ARM and run by qemu gives the original's numbers (0.9988 alike or more, as on a computer).
No phone was at hand: neither its speed nor its warmth is known. The made-up model runs on ARM in `nix build .#android-nets`.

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

In the app, on the same machine, a release build (`e2e_look.rs`, the two tests run by hand), four threads:

| | 20,000 photos | the spec | 100,000 photos | the spec |
|---|---|---|---|---|
| A search by words not asked before | 58 ms the middle one, 68 ms the longest | 50 ms | 94 ms, 118 ms the longest | 100 ms |
| of it reading the words | 43 ms | | 44 ms | |
| of it comparing | 7.2 ms | | 16.9 ms | |
| The same words again | 12 ms | 50 ms | 47 ms | 100 ms |
| By name alone, two letters | 2 ms | 50 ms | 10 ms | 100 ms |
| One photo looked at, of 400 real ones | 76 ms | | | |
| All looked at, worked out from that | 25 min, 38 with the rests | 1 hour | | |

- **The look within an hour**: met here; on a battery it rests longer and takes about 1 h 40 min.
- **100 ms at 100,000: met** by the middle one, not by the longest. **50 ms at 20,000: not met** for words not asked
  before; met for names and for words asked again. Reading the words is 43 of the 58 ms, and
  its network always reads 64 places, however short the line. What it would take: a words' network half the
  size taught from this one, or a graphics card.

## Open

- Pictures in Mail's own list, the iPhone, Windows and Mac.
- A smaller download for a phone: three quarters of the words' file is the table of pieces, most of them of languages its owner does not write.
- Where the converted files lie. Commonty's own release files, as Translate's
  do; they are not there yet.
- Speed on a real laptop, a phone, a graphics card, Windows and Mac.
- A model for words that is as good in Chinese captions as in English.
