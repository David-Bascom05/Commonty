# Archive, as built

What is built of "Archive: the spec" ([photos.md](photos.md)), and what is open.

- `Library::archive` sets the fact (`core/photos/core/src/facts.rs`). The timeline leaves archived
  photos out, and the view Archive has them alone. Everything else still counts them: search, the
  map, albums, Favourites, Files, and "All photos" kept on a device.
- A hidden photo is never archived; one that was archived and is hidden shows in Hidden alone.
- Many at once is `app/photos/src/photos_many.rs`, whose Undo takes back only those it changed.
  The page's part is `app/web/screens/photos/archive.js`: the action (`addAct`; a button of its own
  on a computer, under More on a phone), and with its like in the viewer, `one: true`). `leaves.js`
  takes photos out of the grid before the device has written them (`without`). Trash, Hide and Restore leave it the same way. The grid is drawn
  as the device has it once it is done.
- Programs: `photos.archive { ids, on }`, with the permission that sorting into albums has;
  `photos.list { view: "archive" }`. The command line: `commonty photos archive [--off] <id>...`
  and `commonty photos list --archived`.

**Measured** in Chromium with 1,001 made-up photos and a device that takes 0.3 s an answer: gone
from the grid 12 to 29 ms after the press, back 23 to 90 ms after Undo. Writing 1,000 on a real
store, in a test build without a box, takes 2.3 s.

**Open**: Clutter, which comes with Clean up; memories, once there are any; taking a saved edit or
a group of similar shots along, which comes with the timeline's closed series.
