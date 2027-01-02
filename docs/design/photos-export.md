# Exporting the library: what is built

The spec is in [photos.md](photos.md), Exporting the library: the spec. This page says what is
built of it, and how.

## What a zip holds

`core/photos/core/src/export` is pure: what a zip holds, each file's form, and how it is written.

- Photos lie in `Photos/2026/12 December/`, as Files shows them; the hidden, when asked for, in
  `Hidden/`. A name is made safe for the strictest system, and two that differ in case or in how an
  accent is written are told apart, or one file would be unpacked over the other.
- A zip that was stopped is read from its start: each file whose sum is right stays, the rest is
  cut off. Nothing is kept of it but the zip itself.
- Each zip's `library.json` has its own photos and every album whole, so each opens by itself. Its
  form is in `READ ME.txt`, and a test holds every field to it.
- A corrected date is the one shown, with how sure it is and the file's own beside it (`sure`,
  `file_taken`; in the XMP `commonty:DateSure`, `commonty:FileDate`, as its standard fields have no
  word for "summer 1974"). Read back, both are there again. A place taken away is said nowhere, only
  that it was; corrections before the last one are not in the zip.
- A favourite is five stars in the XMP, which other programs show, and a field of ours. A photo that is
  none has no rating at all.
- The date is the clock of where the photo was taken, and its zone is beside it
  (`exif:OffsetTimeOriginal`, and on `photoshop:DateCreated`). digiKam takes a clock with a zone on it
  over to the zone of the computer, and showed another hour or day.

## Read back

`core/photos/import/src/own.rs` reads the zips, or the folder they were unpacked in, where they lie
(packed.rs); `app/photos/src/photos_import_own.rs` brings them in.

- Each photo keeps the id it had: imported twice, or after a stop, it is the same photo, and what the
  person changed here since stays. Its bytes are first compared with the SHA-256 in the list. An id
  that another photo has here is not taken: the photo comes in beside that one
  (`photos_an_export_never_takes_the_place_of_another_photo`).
- Albums come back with their ids, so two of one name stay two
  (`photos_an_exported_library_comes_back_as_it_was`).
- Another's photo from a shared album comes in as the person's own copy, and the Import page says so:
  the zip stands without the album it was shared in.
- Our own field says what is a favourite, never the stars: somebody's ratings are not favourites
  (`photos_stars_are_never_taken_for_a_favourite`).
- A list may be made by hand: a name that leads out of the folder, through a link too, is not followed
  (`a_list_that_names_a_file_outside_its_export_is_not_followed`).

## Made on the device

`app/photos/src/photos_export.rs`, not on Android.

- What is asked is set down once, sealed on this device alone: the photos in their order, the zips that
  are finished, and what could not be read. After a stop or a lock it goes on from there
  (`photos_an_export_goes_on_where_it_stopped`).
- A zip is written under a name that ends in `.part`, put on the disk, read back from it and each
  photo compared with its SHA-256. Only then it has its name
  (`photos_an_export_is_read_back_before_it_has_its_name`).
- What cannot be read is tried once more at the end, then named in the app and in the zip
  (`photos_an_export_names_what_it_could_not_read`). Twenty in a row that no box gives are taken as no
  connection, and it waits.
- Hidden photos are in it only when ticked and after the device's own check; Trash never
  (`photos_an_export_holds_no_trash_and_no_hidden_ones_unasked`).
- Another's photo in a shared album has beside it only what the album shows
  (`photos_anothers_photo_has_neither_its_place_nor_its_edits_beside_it`).
- Who is on a photo is beside it only when that was ticked.
- Decided: when a shared album can say that its photos may not be downloaded, the export leaves them
  out and the page says how many. There is no such setting yet: each member can save an original
  today, so each is in the export.

## Asked for

- **The page** is `app/web/screens/photos/export.js`, opened from Photos settings. The folder is picked in the
  system's own dialog, and an export from the page goes to no other
  (`photos_an_export_from_the_page_goes_only_where_the_person_picked`). `go("photoExport", { ids })`
  opens it for photos that are selected.
- **The command**: `commonty photos export --all --to <folder> [--album <id>] [--year <year>]
  [--zip-size <size>]`. The app asks each time and names the folder. A program that may read some albums
  only is refused. Hidden photos and names of people are never in what a program asks for.
- The last day is `--until` in every command of Photos, as `--to` is the folder.
- Decided: Android has no page for it for now.

## Open

- No button for it where photos are selected yet: one line in the list of actions (`acts.js`) adds it.
- The files opened in Lightroom and Immich, and unpacked on Windows and macOS. exiftool 12.76, darktable
  4.6.1 and digiKam 8.2.0 read the date, place, caption, albums and stars as they are meant. They show a
  date known by its season or year as its first day. digiKam reads files beside a photo only when its
  settings say so.
