# Everyday use: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Everyday use: the spec

Chosen 2027-01-01 from a review of the real screens. What is built is said at
the end of each part; the rest is built in the order written. Nothing here
may slow opening or scrolling: `tests/window/photos-speed.mjs` measures both
with 20,000 made-up photos.

**Through the library**

- The viewer's Next and Previous go through everything the view holds. With
  fewer than three photos left on a side it reads the month beside it
  (`along.js`), and it stops at the end of the library, the album or the
  search. Another device's change leaves the photo shown where it is.
- Back to the grid, the photo last looked at is on the screen.
- Built.

**Taken back**

- Move to Trash and Hide in the viewer go on to the next photo and say so with
  Undo. So do Restore and Unhide. Undo is another change through the store's
  same calls; how deletion works is not touched.
- Keys: Delete, `f` for favourite, `e` for edit. A key held down is one press.
- A favourite is a heart: an outline, filled when on, white on its tile.
- Built.
- Undo is a request of its own. A change answers with a word, and that word,
  within a minute and once, takes back that change of those photos
  (`photos_undo.rs`). Unhiding asked for plainly needs Hidden open, as before.
- Threats, each with a test: Undo of Hide as a way round Hidden's check (only
  the word does it, for what was just hidden; a wrong one, a second use, a
  minute gone and a lock all end it).

**Many photos**

- On a computer a ring at a tile's corner shows under the mouse, and clicking
  it starts selecting; one beside a day takes the day. Shift takes a run, a
  drag paints, Ctrl and A takes all. On a phone a held finger or Select.
- What can be done stands in the head, on a phone at the foot: Add to album,
  Share, Favourite, Download, Hide, Move to Trash; in Trash Restore, in Hidden
  Unhide; in search as in the timeline. Each says what it did with one Undo,
  for just the photos it changed.
- One request does it (`photos_many.rs`), at most 1,000 photos each, through
  the store's calls for one. What was done before a failure is said and can be
  taken back.
- A program moves to Trash as before and marks favourites; hiding is asked
  for; it restores only what it put in Trash itself in the same sitting.
- Threats, each with a test: a hidden photo named among others while Hidden is
  locked (refused whole, and nothing changed); a list made long to hold the
  library (1,000); a program restoring or hiding what it may not see.
- Built, but for a day's ring (it comes with the days) and Share.
- Deleting chosen photos for good is not here: the store deletes what has
  expired or all of Trash, and that is not changed for this.

**Where one is in time**

- Days have headings, "Mon, Nov 24", with the town most of the day's photos
  are from. Days with few photos stand beside each other in a row, each under
  its own heading, so a quiet month does not become a column.
- The month at the top of the grid stands in the head.
- At the right edge the years, as a scroll bar: dragged, it says the month
  beside the hand; a click goes there. On a phone it shows while scrolling.
- Days are counted by the device with the months (`days.rs`), so the grid is
  laid out whole before any month is read.

**Dates in words**

- "yesterday", "last summer", "May 2019", "last Friday", "this month", a
  season with or without its year: one pure function from words to days
  (`when.rs`), which Photos' search asks. The one search (search.md) can ask it
  too.
- "last" is the latest that has ended, "this" the one now or the latest begun.
  Seasons are by whole months, the northern ones unless most of the photos with
  a place were taken south of the equator. A word that is also a name still
  finds the name.

**In and out**

- An empty library is three buttons: on a phone Back up this phone, Import
  from Google Photos, Add photos; on a computer Add photos, Import from Google
  Photos, Back up a folder.
- A phone has a bar at the foot: Photos, Albums, Search, More.
- Backup says first how much is backed up, and the timeline says it while it
  runs. How long Trash keeps photos is set in Trash.
- Share, first in the viewer and in the selecting head: a family's or a
  friend's shared album, new or there already. Links and Android's own sheet
  add their rows to the same list.

## Programs and services (the Photos API)

photos.restore { ids }                                                     only what this program itself moved to Trash since the unlock
photos.favourite { ids, on }
photos.hide    { ids }                                                     asks every time

  or to Hidden (how many), exporting the whole library, and each thousand originals more

# Photos, everyday use

Finding one's place in time, doing things with many photos, and getting photos
in and out. Photos' design is [photos.md](photos.md); this is what was chosen
and built for this part.

Chosen 2027-01-01 from a review of the real screens. What is built is said at
the end of each part; the rest is built in the order written. Nothing here
may slow opening or scrolling: `tests/window/photos-speed.mjs` measures both
with 20,000 made-up photos.

**Through the library**

- The viewer's Next and Previous go through everything the view holds. With
  fewer than three photos left on a side it reads the month beside it
  (`along.js`), and it stops at the end of the library, the album or the
  search. Another device's change leaves the photo shown where it is.
- Back to the grid, the photo last looked at is on the screen.
- Built.

**Taken back**

- Move to Trash and Hide in the viewer go on to the next photo and say so with
  Undo. So do Restore and Unhide. Undo is another change through the store's
  same calls; how deletion works is not touched.
- Keys: Delete, `f` for favourite, `e` for edit. A key held down is one press.
- A favourite is a heart: an outline, filled when on, white on its tile.
- Built.
- Undo is a request of its own. A change answers with a word, and that word,
  within a minute and once, takes back that change of those photos
  (`photos_undo.rs`). Unhiding asked for plainly needs Hidden open, as before.
- Threats, each with a test: Undo of Hide as a way round Hidden's check (only
  the word does it, for what was just hidden; a wrong one, a second use, a
  minute gone and a lock all end it).

**Many photos**

- On a computer a ring at a tile's corner shows under the mouse, and clicking
  it starts selecting; one beside a day takes the day. Shift takes a run, a
  drag paints, Ctrl and A takes all. On a phone a held finger or Select.
- What can be done stands in the head, on a phone at the foot: Add to album,
  Share, Favourite, Download, Hide, Move to Trash; in Trash Restore, in Hidden
  Unhide; in search as in the timeline. Each says what it did with one Undo,
  for just the photos it changed.
- One request does it (`photos_many.rs`), at most 1,000 photos each, through
  the store's calls for one. What was done before a failure is said and can be
  taken back.
- A program moves to Trash as before and marks favourites; hiding is asked
  for; it restores only what it put in Trash itself in the same sitting.
- Threats, each with a test: a hidden photo named among others while Hidden is
  locked (refused whole, and nothing changed); a list made long to hold the
  library (1,000); a program restoring or hiding what it may not see.
- Deleting chosen photos for good is not here: the store deletes what has
  expired or all of Trash, and that is not changed for this.

**Where one is in time**

- Days have headings, "Mon, Nov 24", with the town most of the day's photos
  are from. Days with few photos stand beside each other in a row, each under
  its own heading, so a quiet month does not become a column.
- The month at the top of the grid stands in the head.
- At the right edge the years, as a scroll bar: dragged, it says the month
  beside the hand; a click goes there. On a phone it shows while scrolling.
- Days are counted by the device with the months (`days.rs`), so the grid is
  laid out whole before any month is read.

**Dates in words**

- "yesterday", "last summer", "May 2019", "last Friday", "this month", a
  season with or without its year: one pure function from words to days
  (`when.rs`), which Photos' search asks. The one search (search.md) can ask it
  too.
- "last" is the latest that has ended, "this" the one now or the latest begun.
  Seasons are by whole months, the northern ones unless most of the photos with
  a place were taken south of the equator. A word that is also a name still
  finds the name.

**In and out**

- An empty library is three buttons: on a phone Back up this phone, Import
  from Google Photos, Add photos; on a computer Add photos, Import from Google
  Photos, Back up a folder.
- A phone has a bar at the foot: Photos, Albums, Search, More.
- Backup says first how much is backed up, and the timeline says it while it
  runs. How long Trash keeps photos is set in Trash.
- Share, first in the viewer and in the selecting head: a family's or a
  friend's shared album, new or there already. Links and Android's own sheet
  add their rows to the same list.
