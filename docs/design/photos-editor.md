# Photos' editor: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Saving an edit: the spec

Decided with David 2027-01-01. It goes before what Editing says of an edit being
kept on the photo itself. Built: the copy, its write-out, the picture to share, the save menu for
the library and its own albums, `photos.edit` and the CLI. Not yet: shared albums in that menu,
both as one in the timeline, many photos at once.

Code: `core/photos/core/src/copies.rs` (which photo it is a copy of),
`core/photos/store/src/copies.rs` (the copy, what is shared of it, the write-out),
`app/photos/src/photos_saved.rs`.

## Programs and services (the Photos API)

photos.edit    { id, was?, preview?, to?, another?, <tool>: {...} }        its tools by name; saves a copy and gives its id; preview gives the picture and saves nothing

- Scope, chosen in the question: "Read" or "Read and add", with "Edit photos"
  or without, over "Whole
