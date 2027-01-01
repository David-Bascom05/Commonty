# Archive: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Archive: the spec

Decided with David 2027-01-01. Built, but for Clutter and what waits for memories (below).

**As built**: `Library::archive` sets the fact; the timeline leaves archived ones out, and the view
Archive has them alone. Everything else still counts them: search, the map, albums, Favourites,
Files, and "All photos" kept on a device. A hidden photo is never archived; one that was archived
and is hidden shows in Hidden alone. Many at once is `photos_many.rs`, whose Undo takes back only
those it changed. The page takes the photos out of the grid before the device has written them
(`photos.js`, `without`), and draws the grid as the device has it once it is done.
`photos.list { view: "archive" }` and `commonty photos list --archived` list them.

## Programs and services (the Photos API)

photos.archive { ids, on }

# Archive, as built

What is built of "Archive: the spec" ([photos.md](photos.md)), and what is open.

- `Library::archive` sets the fact (`core/photos/core/src/facts.rs`). The timeline leaves archived
  photos out, and the view Archive has them alone. Everything else still counts them: search, the
  map, albums, Favourites, Files, and "All photos" kept on a device.
- A hidden photo is never archived; one that was archived and is hidden shows in Hidden alone.
- Many at once is `app/photos/src/photos_many.rs`, whose Undo takes back only those it changed.
  The page takes the photos out of the grid before the device has written them (`photos.js`,
  `without`), and draws the grid as the device has it once it is done.
- Programs: `photos.archive { ids, on }`, with the permission that sorting into albums has;
  `photos.list { view: "archive" }`. The command line: `commonty photos archive [--off] <id>...`
  and `commonty photos list --archived`.

**Measured** in Chromium with 1,001 made-up photos and a device that takes 0.3 s an answer: gone
from the grid 12 to 29 ms after the press, back 23 to 90 ms after Undo. Writing 1,000 on a real
store, in a test build without a box, takes 2.3 s.

**Open**: Clutter, which comes with Clean up; memories, once there are any; taking a saved edit or
a group of similar shots along, which comes with the timeline's closed series.
