# Photos: dates and places

What is built of "Dates and places: the spec" in [photos.md](photos.md), and how.

**Built:** correcting dates, time zones and places (a town or a press on the map), one or
many, with undo, from the viewer and from photos selected in the grid
(`app/web/screens/photos/dates.js`, `places.js`; `corrections.js` offers them there).
**Open:** looking for an address, Check dates, the corrected copy, places in shared albums, agents.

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
