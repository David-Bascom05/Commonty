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

## Finding series and copies

The rules are `core/photos/core/src/similar.rs`, the work on the device `app/photos/src/photos_similar.rs`.

- A **look** is kept of each photo, 612 bytes made from its tile: 576 greys, 16 tints, how sharp it
  is. It is made behind the window while that asks for no pictures, the newest first; sealed on this
  device, never in storage. Those of a hidden photo, or one in Trash, are deleted.
- **Series**: at most 10 seconds from one shot to the next and two minutes in all, one camera, and
  alike when one is moved over the other as a hand moves. The mean of each row is left out of it, as
  sky over land is every view's. Less alike, the series is not sure.
- **Copies**: entries over one stored original are. Others are first paired by their looks, and the
  pairs looked at closer on their screen pictures, in every part of eight pixels at the size of the
  smaller. Two that say when and with what they were taken, and not at once, are never copies.
- **Best**: what the person put on top, then a favourite, an edited one, then the better faces
  (once something finds them) and the sharper picture.
- What the person said, taken out, put in or on top, is kept in `facts.rs` (`Stands`).
- A computer reads the tiles and screen pictures it lacks. A phone goes by what it has: no data is
  spent on it.
- The window asks `{ do: "similar" }`: the groups, which one is on top, whether each is sure, and how
  many photos were not looked at yet.

**Measured**
- Series, on 17 openly licensed pictures moved, turned and made lighter as between two shots: of 90
  second shots 83 are found, 80 of them sure; of 12,312 pairs of different pictures none is. These
  are made from one photo each. Real series, with people who move, were not measured.
- Copies, on the same pictures: saved again or smaller, a part differs by at most 8.7 of 255, mostly
  under 4.5; with something the size of an eye changed, by 4.7 or more. So under 4.5 is a copy, over
  9 is none, and between the two is for the person to look at.
- 100,000 made-up photos in a test build: paired in 11 seconds, sorted into series in 4.

**Open**
- It does nothing by itself until its switch is on the settings page (`built` in `switches.rs`).
- Nothing finds faces for it yet.
