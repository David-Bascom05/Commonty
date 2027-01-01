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
- Nothing finds faces for it yet.

## Closed series in the timeline

The rules are `core/photos/core/src/closed.rs`, the device's part `app/photos/src/photos_series.rs` and
`core/photos/store/src/closed.rs`, the page's `app/web/screens/photos/series.js`.

- Only **sure** series show as one. Of one that is not sure, only what the person put together.
- **An edited copy is over its original**, in its series or alone. The original is on top only when
  the person puts it there; a copy of a favourite counts as one. It is no shot of its own to the rules
  for series, so it is not in the series that Clean up and Compare are given.
- It is a way of showing: it changes no photo, and only the timeline is another by it. Favourites,
  albums, search, the map, Files, the TV and programs have each photo by itself.
- What shows as one is worked out behind the window after a change, kept sealed on this device and
  read at once when Photos opens. It may be older than the library, so **a photo is left out only while the
  one on top of it is in the timeline itself**: none can vanish by it.
- The month's answer has `of: [ids]` on the one on top, in the order taken; the months' counts have
  `under`, so that the title still says how many photos there are.
- Selected, a closed series is all its photos, in the number too. So is what Compare is given:
  several closed series are gone through one after another, each by itself.
- Opened, its shots are in a strip under the photo. **Put on top**, **Show by itself** and, for photos
  selected, **Show as one**, each with Undo. Taking out the one that others were put beside leaves
  those with the rest.
- The switch is Similar photos as one. Off, the timeline shows every photo and all that was worked out
  is deleted, on each of the person's devices. What the person said of a photo stays.

**Measured**, in a test build: of 100,000 photos in 20,000 groups, kept groups are read in 24 ms and
each look at the timeline takes 29 ms more.

**Open**
- A shot picked in the strip opens the viewer on that group alone: Next and Back stay in it, and Back to
  the grid leaves it.
- In the viewer, Archive and Trash take the one shown; from the grid they take the whole group.
- One press on Put on top works out all groups again: about 4 seconds of 100,000 photos in a test build.
