# Photos

Status: designed 2026-12-07 (David, in conversation), nothing built. Open
questions are listed near the end.

This page covers Photos: backing up, browsing, searching, editing and sharing
a member's photos and videos, to replace Google Photos and the old system's
Ente. It sits on storage (storage.md) for the bytes, shared content
(shared-content.md) and accounts (accounts.md, organisations and grants) for
sharing, and the app (app.md) for the screens.

## Goals

- Every photo and video from a member's phones and computers is kept, byte
  for byte, without them thinking about it.
- No box sees a photo, a thumbnail, a place, a face, an album name or who
  shares with whom. Everything a photo app computes is computed on the
  member's devices.
- Scrolling years of photos is instant, on a phone and on a computer.
- Families share a library and albums as easily as Google Photos.

## Shape

- Photos is its own app (a service on Home and in the space switcher),
  separate from Files, on the same storage, keys, sharing and quota.
- Files and Photos meet only at a bridge: "Add to Photos" in Files and "Save
  to Files" in Photos copy a photo across (a copy is a reference to the same
  stored chunks, so it costs nothing).
- A library belongs to a space: the member's own, or an organisation's (the
  family library). The space switcher picks which one Photos shows.

## What is kept

- Originals, always: the file as the camera wrote it, HEIC, JPEG, PNG, WebP,
  GIF, RAW, Android motion photos and videos, with all their metadata.
- Made smaller only without loss:
  - JPEG is stored in Lepton's form (Microsoft's lossless JPEG
    recompression, its Rust implementation `lepton_jpeg`; about 22%
    smaller), decided by David 2026-12-08 over JPEG XL: pure Rust on every
    platform. The Lepton form is kept only if it decodes back to the exact
    original bytes; a JPEG Lepton refuses (progressive or unusual ones) is
    kept as it came.
  - PNG and other lossless images are recompressed losslessly.
  - RAW is stored with lossless compression where the format allows (DNG's
    lossless JPEG XL); otherwise as it is.
  - HEIC and video are kept as they are: they are already compressed and
    nothing worthwhile comes off them without loss.
  - Reading checks the rebuilt original against its hash; a mismatch is an
    error, never a near copy.
- Each original's fingerprint (a keyed hash of the original bytes, so a box
  learns nothing from it) finds possible duplicates. Never across accounts:
  that would tell one account that another has the same photo.
- No lossy "storage saver" for now. It can come later as a per-device
  option without changing anything stored.

## Duplicates

David's rule (2026-12-08): duplicates never delete anything. Nothing is to be
lost to a bug.

- Dedup only ever skips storing a new upload's bytes, and only when an
  original already stored is read back and compared byte for byte and found
  identical. A fingerprint alone never decides.
- Dedup never deletes, replaces or merges anything already stored and never
  removes a library entry. Two uploads of the same photo are two entries,
  each with its own dates, albums and edits, pointing at the same bytes.
- Near-duplicates (different bytes: a re-saved or resized copy) are never
  merged; at most they are suggested to the member.
- Stored bytes are freed only when no entry refers to them, after Trash's
  retention, with the references counted again from the library just before
  freeing, never from a kept counter alone. Any doubt keeps them.
- Imports and backup store a new copy whenever a check fails or is unsure:
  extra space is better than a lost photo.
- Checked by tests (a forced fingerprint collision keeps both, deleting one
  of two duplicates keeps the other, a crash anywhere in freeing keeps every
  original still referred to) and by the model `proofs/model/Photos/Dedup.lean`
  (dedup never loses an original).

## Backup

Version one backs up from Android and from computers. iPhone comes later.

- Android: the app watches the phone's photos and uploads new ones in the
  background, with the background service the app already has; it catches up
  while charging and on Wi-Fi by default (both settings). Which folders are
  backed up is chosen per folder; the camera is on by default.
- Computers: watched folders (a camera import folder, a phone plugged in),
  chosen in Photos' settings.
- Backup goes one way. Deleting a photo on the phone never deletes it from
  Commonty.
- "Free up space" removes the phone's copies of photos already stored on at
  least two disks.
- Upload resumes where it stopped; nothing is half kept.

## Import

Version one imports:

- The old system's Ente library: its rescued originals and its database dump,
  so albums, dates and captions come across, not just files.
- Google Takeout: Takeout puts dates, places and descriptions in a JSON file
  beside each photo; the importer reads them and puts them back on the photo.
- Overlapping exports share stored bytes where they are identical
  (Duplicates); every photo imported stays in the library.

## Browsing

David's requirement (2026-12-08): photos and videos load instantly, with no
lag when scrolling or opening anything. The storage is built for it from the
start:

- The timeline's index loads first, from the device's disk: the first screen
  is instant, offline too. Each entry carries a tiny placeholder (a 3 by 3
  grid of colours), so a tile is never a blank square.
- Thumbnails are made at upload in two sizes (small for the grid, large for
  opening), and packed per month into a few encrypted pack files, never one
  object a thumbnail. Packs are fetched ahead of the scroll position in both
  directions, decoded off the main thread, kept in a disk cache sized for
  the whole library's small thumbnails (a few hundred MB for 100,000
  photos), and in memory around what is on screen. Scrolling never waits on
  the network or on decryption.
- Opening a photo shows its cached large thumbnail at once, then the full
  image when it is ready. The neighbours of what is open are fetched ahead.
- Videos are stored streamable (the index of the file first, in chunks, so
  a seek fetches only what it needs). A poster frame and the first seconds
  of recent and visible videos are kept on the device, so playback starts
  from local data while the rest streams; seeks fetch ranges in parallel.
- Targets, held by the UI walk and a performance test on a slow,
  high-latency fake network, and checked on a real phone (Pixel 4a): the
  first timeline paint under 100 ms from the cache; no scroll frame over
  16 ms, and no blank tile flinging at 50 photos a second; a photo shown
  under 50 ms after opening it; a video started under 300 ms.
- Full screen with swiping and pinch to zoom.
- Details: date, place, camera, size, albums.
- Favourites, albums and a map of photos with places.
- A hidden folder: photos kept out of the timeline, opened with the PIN or
  fingerprint.

## Search

Everything is searched on the device; boxes only hold encrypted indexes.

- Version one: date, place, album, camera, file type, videos and
  screenshots, from the photos' own details.
- Version two:
  - Faces, automatically: faces are found and grouped into unnamed people
    without anything to do; the member names a group if they want, and the
    app suggests "Is this the same person?" for groups that look alike. Groups
    and names sync encrypted between the member's devices.
  - What is in a photo ("beach", "dog", "receipt") with a small on-device
    model.
  - Both run first on computers, which are faster, and share their results
    encrypted with the member's phones.

## Editing

- Edits never touch the original. An edit is a small recipe applied when the
  photo is shown; "Revert" always works and an edit costs almost no storage.
- Version one: rotate, crop and straighten, brightness, contrast, warmth and
  saturation, trimming videos, and markup: pen and highlighter drawing, text,
  arrows and shapes, kept as layers in the recipe.
- Exporting gives the edited photo, or the original if asked.
- Later: filters, retouching, editing a motion photo's movement.

## Sharing

All three in version one:

- Albums shared with members, to view or to add photos too. An album is a
  shared-content namespace (shared-content.md); its members' devices get its
  key.
- A family library: a library in a family organisation's space, so everyone
  in the family sees it.
- Links for people without Commonty: "anyone with the link can view", with
  the album's key in the part of the link that never reaches a server (after
  `#`), and optionally an expiry date and a password.
- Removing a photo from a shared album does not delete it from anyone's
  library. Only the photo's owner deletes it everywhere.
- Boxes do not learn who opens a shared album (shared-content.md, Who reads and writes). They
  can see that an album is busy, how much and when; hiding that is later.

## Deleting

- Deleting in Commonty moves a photo to Trash. Trash keeps it for a time the
  member sets (30 days by default), then it is gone. Trash can be emptied at
  any time.
- Trash counts against storage until it is emptied.

## Built on

- storage.md: chunks, 2+1, the space's keys.
- shared-content.md: albums, the family library, links' keys; its change so
  boxes do not learn who reads (below) comes first.
- accounts.md: organisations, grants, the space switcher.
- app.md: the app and its kit; the Android background service.

## Prerequisite: boxes do not learn who

Decided with Photos, for all shared content: a box serving a shared
namespace must not learn which account reads or writes it.

- Reads are allowed with a token made from the namespace's current key, not
  an account proof. Anyone who holds the key can make it; a member removed
  cannot after the key changes.
- Writes are accepted on the users Worker's ordering receipt, which says the
  change was accepted in order without naming the writer. Devices still check
  the writer's signature inside the encrypted change.
- Cloudflare's users Worker still learns who, as it does today.
- Organisations stayed switched off until this was built (on since
  2026-12-07).

## Order

1. Shared content: boxes do not learn who; then organisations switched on.
2. The library: what is kept, fingerprints, thumbnails, the timeline index.
3. Import: Ente and Google Takeout; then David's 4,748 rescued photos.
4. Backup: computers, then Android.
5. The app: timeline, viewer, details, albums, favourites, map, hidden,
   Trash, search (version one), editing and markup.
6. Sharing: albums, the family library, links.
7. Version two: faces, search by what is in a photo, iPhone.

## Open

- Memories ("On this day") and other suggestions: later.
- The iPhone app: later, with an Apple developer account.
- A lossy storage saver: later, if anyone needs it.

## Built and not yet

Built:

- Boxes do not learn who reads or writes shared content: reader keys, write
  tickets and the gate (shared-content.md, Who reads and writes).

- Organisations switched on (shared-content.md, Completion checks).

Not yet: everything from the library on.
