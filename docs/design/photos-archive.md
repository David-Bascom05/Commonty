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
