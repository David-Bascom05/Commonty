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

## Open

- The files opened in Lightroom, digiKam, darktable and Immich, and unpacked on Windows and macOS.
