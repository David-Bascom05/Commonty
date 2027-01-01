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

## Open

- The files opened in Lightroom, digiKam, darktable and Immich, and unpacked on Windows and macOS.
