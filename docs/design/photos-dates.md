# Photos: dates and places

What is built of "Dates and places: the spec" in [photos.md](photos.md), and how.

**Built:** correcting dates, time zones and places (a town or a press on the map), one or
many, with undo, from the viewer and from photos selected in the grid
(`app/web/screens/photos/dates.js`, `places.js`; `corrections.js` offers them there).
Check dates (`checkdates.js`), an address, the corrected copy, dates in shared albums, and
`photos.edit { date, place }` for programs (`photos_dates_agent.rs`).
**Open:** places in shared albums.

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

## Shared albums

- An album's entry says when its photo was taken and, where that is not known to the minute,
  how sure it is (`album.rs`, `Shared::sure`), so others see "About 1974" too. An app that
  does not know `sure` shows the day the time begins with.
- A correction, and its undo, reads the albums that have the photo again
  (`app/photos/src/photos_dates_shared.rs`). Each time an album is read, this account's
  entries are compared with its library and written anew where the date differs: what could
  not be reached at the correction is mended then.

## Towns

A list built into the app (`app/photos/src/towns.rs`, made by `app/photos/map/towns.py`):
GeoNames' 227,000 places of more than 500 people or that govern others, 3.7 MB, CC BY 4.0.
No box and no network learns where a photo was taken. A photo's details and the search know
the small towns too. A few villages are not in GeoNames' list (Hallstatt, Austria): a press
on the map names the nearest one it has.

## An address

Looked for where no town begins with what was typed (`app/photos/src/streets.rs`): the town
in the built-in list, then the street by its name (St, Ave, Str. written out) and the house
number in the map's own tiles, up to 4 km round the town. No service is asked. The
boxes learn what they learn when somebody looks at the map there. Without the detailed map
only towns are found. A number the map hasn't gives the street, and none is said.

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

## Check dates

`core/photos/core/src/doubts.rs` says which dates are not to be believed, and what the name
or the photos beside it say instead. It is worked out when asked, and nothing of it is kept.

- **Not to be believed:** later than tomorrow; the day a clock starts from (1 January 1904,
  1970, 1980 or 2000); a scan, by the camera's name or the file's; known only from when the
  file was last written, unless its name says the same day. A date a person said, or said
  is right, is never asked about again.
- **Its name:** a day, with a clock or without, as cameras, phones, WhatsApp, Signal,
  Facebook and screenshots write it (a Pixel's are UTC), or a year among words ("Anna and
  Tom 1974"). Never a camera's number: IMG_1974, DSC01974.
- **The photos beside it:** those numbered before and after it by the same camera in the
  same folder, at most twenty away on each side: the day where both say one day, else the
  month or the year they share.
- Of a scan only a date less sure than a day is taken from its name: the day there is
  mostly the day it was scanned.
- It is in the menu only while there is something to check, asked for once a page stands.
- It has a line in Photos' settings. Off, nothing is looked for and the menu is without it.
