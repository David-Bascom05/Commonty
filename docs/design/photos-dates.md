# Photos: dates and places

What is built of "Dates and places: the spec" in [photos.md](photos.md), and how.

**Built:** correcting dates, time zones and places (a town or a press on the map), one or
many, with undo, from the viewer and from photos selected in the grid
(`app/web/screens/photos/dates.js`, `places.js`; `corrections.js` offers them there).
Check dates (`checkdates.js`).
**Open:** looking for an address, the corrected copy, albums, agents.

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
