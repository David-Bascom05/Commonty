# Comparing: what is built

The spec is in [photos.md](photos.md). Each part below says which section of it it belongs to.

## Similar photos and comparing: the spec

Decided with David 2027-01-01. The comparing page is built (below), the rest is not. The rule of
Duplicates stands: **nothing is ever deleted, merged or put in Trash by itself.** The person
approves, one by one or many at once.

**The comparing page, as built** (`app/web/screens/photos/compare.js`, `app/photos/src/photos_compare.rs`)
- It is handed groups of photos; **Compare** in the timeline's selecting hands it one. The marks,
  what comes next and undo are pure (`choices.js`).
- All photos are looked at through one place in parts of the photo. The device measures on its own
  pictures how sharp each is beside the others and how far the hand moved between two shots
  (`core/photos/core/src/alike.rs`, no model), so that what is in the middle of one is in the
  middle of each. The originals of several are held decoded, 768 MB at most (256 on a phone), the
  shown ones first; the next photo's own pixels are in the page before it is asked for.
- Marks put nothing in Trash. The last page shows what goes; its button sends each group **as it was
  shown**: every photo of it with a stamp of all that was known of it. The device refuses a photo
  no group showed, leaves a group of which any photo has another stamp by now, and never takes a
  hidden one (`core/photos/core/src/approval.rs`).
- What went is marked with the ones kept for it. When approvals on two devices took all of a
  group between them, the kept ones come back once a device has read both, and until then none
  of them leaves Trash for good.
- Not there yet: the row of faces, which needs the parts of a face.

# Similar photos and comparing, as built

What is built of "Similar photos and comparing: the spec" ([photos.md](photos.md)), and what is open.

## The comparing page

`app/web/screens/photos/compare.js`, `app/photos/src/photos_compare.rs`

- It is handed groups of photos; **Compare** in the timeline's selecting hands it one. The marks,
  what comes next and undo are pure (`choices.js`).
- All photos are looked at through one place in parts of the photo. The device measures on its own
  pictures how sharp each is beside the others and how far the hand moved between two shots
  (`core/photos/core/src/alike.rs`, no model), so that what is in the middle of one is in the
  middle of each. The originals of several are held decoded, 768 MB at most (256 on a phone), the
  shown ones first; the next photo's own pixels are in the page before it is asked for.
- Marks put nothing in Trash. The last page shows what goes; its button sends each group **as it was
  shown**: every photo of it with a stamp of all that was known of it. The device refuses a photo
  no group showed, leaves a group of which any photo has another stamp by now, and never takes a
  hidden one (`core/photos/core/src/approval.rs`).
- What went is marked with the ones kept for it. When approvals on two devices took all of a
  group between them, the kept ones come back once a device has read both, and until then none
  of them leaves Trash for good.
- Open: the row of faces, which needs the parts of a face.
