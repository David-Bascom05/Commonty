# Photos: dates and places

What is built of "Dates and places: the spec" in [photos.md](photos.md), and how.

**Built:** correcting dates, time zones and places (a town or a press on the map), one or
many, with undo, from the viewer and from photos selected in the grid
(`app/web/screens/photos/dates.js`, `places.js`; `corrections.js` offers them there).
**Open:** looking for an address, Check dates, albums, agents.

## How it is kept

`core/photos/core/src/dates.rs` is the one place that reads and writes it.

- An entry's `taken`, `offset_minutes` and `place` are the ones shown, so the timeline, the
  map, search, Files and albums need not know of corrections. What was said is beside them
  in one of the photo's facts (`facts.rs`), `dates`: the date and the place said, when, and
  how sure; what the file says; and every earlier correction. The three shown are worked
  out from it.
- Two devices that correct one photo apart: the later correction is shown on both, the other
  is kept among the earlier ones. A date corrected on one and a place on the other both hold.
- A time not known to the month has a heading of its own: 1974, Summer 1974, 1970s. They
  stand after the months of the time they begin. Seasons are the north's, by the month.
- Undo is the sitting's: twenty changes back, each in one step. What was corrected since,
  here or on another device, stays.
- A version that keeps no field it does not know (0.49 and before) still shows the corrected
  date; if it writes the entry again, how sure it was is gone.

## Towns

A list built into the app (`app/photos/src/towns.rs`, made by `app/photos/map/towns.py`):
GeoNames' 227,000 places of more than 500 people or that govern others, 3.7 MB, CC BY 4.0.
No box and no network learns where a photo was taken. A photo's details and the search know
the small towns too. A few villages are not in GeoNames' list (Hallstatt, Austria): a press
on the map names the nearest one it has.

## A copy with the corrections in it

A download is the original, byte for byte. `download { what: "corrected" }`, and
`photos.get` with the same word, give a copy with the corrected date and place written in
it (`core/photos/core/src/corrected.rs`).

- **JPEG only.** The picture and all else the file says stay byte for byte. Exif, XMP and IPTC are
  changed where they say a date or a place; a camera's own notes keep their place in the file.
- **A date less sure than a day** has no form in Exif: Exif says when that time begins, and XMP's
  `photoshop:DateCreated` says 1974 or 1974-06.
- **A place taken away is in no part of the copy.** Where something in the file may still say it (a
  film behind the picture) there is no copy, and the app says so.
