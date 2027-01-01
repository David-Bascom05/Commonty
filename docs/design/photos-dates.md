# Dates: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Facts

What a photo has beyond its first fields (who is on it, archived, what it goes
with, that its source's details are missing) is read and written in one place
(`core/photos/core` `facts.rs`), so that where it is kept can change. One file
is always one entry with its own original: a group of files is a link from
each part to the photo it shows as, so nothing that frees originals knows of
groups, and a part whose photo is gone shows by itself.

## Dates and places: the spec

Decided with David 2027-01-01. Built: correcting dates and time zones, one or many, with
undo (below). Not yet: places, Check dates, the corrected copy, albums, agents.

How it is kept (core/photos/core/src/dates.rs, the one place that reads and writes it):

- An entry's `taken`, `offset_minutes` and `place` are the ones shown, so the timeline, the
  map, search, Files and albums need not know of corrections. What was said is beside them
  in one of the photo's facts (facts.rs), `dates`: the date and the place said, when, and how sure; what the file
  says; and every earlier correction. The three shown are worked out from it.
- Two devices that correct one photo apart: the later correction is shown on both, the other
  is kept among the earlier ones. A date corrected on one and a place on the other both hold.
- A time not known to the month has a heading of its own: 1974, Summer 1974, 1970s. They
  stand after the months of the time they begin. Seasons are the north's, by the month.
- Undo is the sitting's: twenty changes back, each in one step. What was corrected since,
  here or on another device, stays.
- A version that keeps no field it does not know (0.49 and before) still shows the corrected
  date; if it writes the entry again, how sure it was is gone.

# Photos: dates and places

What is built of "Dates and places: the spec" in [photos.md](photos.md), and how.

**Built:** correcting dates, time zones and places (a town or a press on the map), one or
many, with undo, from the viewer and from photos selected in the grid
(`app/web/screens/photos/dates.js`, `places.js`).
**Open:** looking for an address, Check dates, the corrected copy, albums, agents.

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
