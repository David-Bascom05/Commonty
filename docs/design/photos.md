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
  learns nothing from it) finds possible duplicates. It lives only inside
  the space's sealed manifests, never in a name a box sees, and it is keyed
  per space: dedup never crosses spaces (storage.md, Key hierarchy), so it
  never tells one account, or a former member, that another has the photo.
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
- Several devices: every entry is its own object in storage, written only
  when that entry changes, so no device writes others' entries from a stale
  view. Emptying Trash re-reads each entry and only marks originals nothing
  refers to; a separate pass frees a marked original only a week after the
  mark, after reading the whole library from storage again, and uploads and
  restores never lean on a marked original. A device writes only when its
  view of storage is under a day old (`proofs/model/Photos/Devices.lean`).
- The freeing pass runs by itself on each device that uses Photos, at most
  once a week, after an unlock has taken storage's state: Trash entries
  whose time is up leave, then marked originals are freed. The week is
  waited twice, by the mark's date and by this device's own clock since it
  first saw the mark, so a clock running ahead frees nothing early; a mark
  dated in the device's future means the clocks disagree, and that pass
  frees nothing.
- Emptied photos' thumbnails leave their packs at once.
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
  chosen in Photos' settings, looked through after each unlock and every
  five minutes while unlocked. A file still being written (changed in the
  last minute) waits; a file touched but with the same bytes is not sent
  again (`app/tauri/src/photos_backup.rs`).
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
- Ente without its key: each file's title, dates and content hash come
  from the rescue's records, matched to the files by their bytes. With the
  owner's master key, typed into the import screen when the person wants
  it, also its albums, favourites, captions and places, opened from the
  database dump; the key is used once, in memory, and never kept or read
  from anywhere else (`core/photos/import`).
- What to import is picked in the system's dialog; a file the source has
  no record of still comes, with its own date. Files too large to hold in
  memory stream into storage as they came.

## Browsing

David's requirement (2026-12-08): photos and videos load instantly, with no
lag when scrolling or opening anything, and no tricks: no placeholder tiles,
no blurry picture swapped for a sharp one. Every frame shows the real image
at the size it is shown. It is met by making loading and drawing fast:

- The timeline's index loads first, from the device's disk: the first screen
  is instant, offline too.
- Grid: real thumbnails at the grid's display size, and a 2x size for hi-dpi
  screens, made at upload and packed per month into a few encrypted pack
  files, never one object a picture. Packs are per space: each space's
  month's pack is sealed under its own random key, wrapped by the space's
  epoch key (storage.md, Key hierarchy). Every device keeps the whole library's
  grid thumbnails (they are small). They are decoded off the main thread
  with SIMD or hardware decoders and kept decoded in memory around the
  viewport, with a prefetch window that grows with scroll speed. A tile not
  decoded by the time it is on screen is a bug to fix, never something to
  mask.
- Open: a screen-resolution rendition (2560 pixels on the long side, good
  quality, and the same at 1280 for viewers that fit within it, a quarter
  of the decoding) made at upload and stored beside the original. It is what opening
  a photo shows, not a preview. Computers keep all of them (tens of GB per
  100,000 photos); phones keep recent ones, favourites, albums and those
  near the scroll position, fetched ahead. The original is fetched only to
  zoom past screen resolution or to export. The device fits it to the
  viewer's size (a small, high-quality JPEG) ahead of time on its own
  threads for the photos on screen and near it, kept in memory within a
  budget, and the window decodes those on screen within its own budget, so
  a tap or click only draws (`app/tauri/src/photos_fit.rs`).
- Videos are kept streamable (the file's index first, `mp4.rs`, rebuilt to
  the original byte for byte), with their first seconds at full quality
  kept on the device for recent and visible videos. Playback starts from
  local data at full quality while the rest streams; seeks fetch ranges in
  parallel.
- One way to play on every system (David, 2026-12-08): the page reads a
  video's bytes by ranges from the app's own `photo:` address, mp4box.js
  (vendored and pinned in `app/web/vendor/mp4box`) cuts them into
  fragments as they arrive, nothing re-encoded, and a MediaSource plays
  them (`app/web/screens/photos/video.js`). A seek reads from the keyframe
  before it. A video the window cannot play (a codec it lacks, a file that
  is not one) says so and offers the original as a download; it never
  fails silently.
- H.264 and HEVC are covered by patents. On Linux, GStreamer decodes with
  the computer's hardware decoders first (VA-API, NVIDIA, which come with
  the system's licensed drivers). FFmpeg's software decoders in gst-libav
  are used only when none can. The .deb and .rpm packages depend on the
  system's GStreamer plugins; the AppImage carries its own, dynamically
  linked, with their LGPL and GPL notices (Settings, About, Licences, and
  in every package).
- Decoding, caching and drawing are profiled and made fast: the GPU draws,
  copies are avoided, and the UI thread only draws.
- Hard, failing targets in the UI walk and on a real phone (Pixel 4a),
  with a slow, high-latency fake network: the first timeline paint under
  100 ms; no frame over 16 ms, and no undecoded tile flinging at 50 photos a
  second; opening a photo shows the screen-resolution image under 50 ms; a
  video starts under 300 ms.
- Full screen with swiping and pinch to zoom.
- Details: date, place, camera, size, albums.
- Favourites, albums and a map of photos with places.
- A hidden folder: photos kept out of the timeline, opened with the PIN or
  fingerprint.

## Map

David (2026-12-09): the map is ours, not a map company's. Protomaps' planet
file (OpenStreetMap data, PMTiles v3, full detail) is kept in the fleet's
storage as its one public file: public data the service ships, stored
unencrypted but signed by an admin key and checked chunk by chunk on every
read (storage.md, Public fleet files). No member's data is ever stored that
way.

- The device reads only the parts it draws: the PMTiles directories, then
  the tiles, each a range of 4 MiB chunks fetched from the boxes, checked
  against the signed record, and kept in a cache on the device sealed with
  its own key, so the places looked at are not readable from its disk. The
  tiles and glyphs share one cache within the device's recently viewed cap
  (Settings, Keep recently viewed: 200 MB unless the person changes it),
  least recently used first; nothing more of the map is kept.
- `photo:` serves the tiles to the page (`app/tauri/src/map.rs`,
  `core/photos/store/src/pmtiles.rs`); MapLibre GL JS, vendored and pinned,
  draws them with a Protomaps style in the app's palette, with no sprite
  sheet (no one-way arrows or road shields). Glyphs are Noto Sans: Latin,
  Greek and Cyrillic ship with the app; every other script, Chinese,
  Japanese and Korean included, is a second public file (`glyphs.pack`),
  fetched the same way when a label needs it.
  MapLibre's two scripts are held by the page audit (app/core/src/audit.rs,
  VENDORED, David 2026-12-10) to their pinned bytes and to the words their
  review found; the words that reach into a frame stay banned in them.
- The map says "© OpenStreetMap" (ODbL) on it, drawn by the page, not by
  MapLibre's attribution control (which writes markup); a tap opens its
  copyright page, the one address the page can ask the app to open.
- Map is its own place in Photos' list. Photos with places show as
  clusters, a green bubble with the count (the canvas); a tap zooms in or,
  once they no longer split, opens the photos there.
- Quarterly, one of the admin's boxes with room (never a phone or laptop,
  unless the admin names its devices as stagers) downloads the new planet
  and stages it with no key; the Map page on the admin's computer offers it,
  checks it is Protomaps' build of that date by Protomaps' own list, reads
  every chunk back, checks it and signs it. Weekly, any computer
  checks the published file and puts back what a box lost (storage.md,
  Public fleet files).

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
- An album points at its owner's copy (David, 2026-12-09): no photo is
  copied into it. An album entry references the owner's file, its chunks
  where they are in the owner's space, with that file's key wrapped under
  the album's epoch key. The box gate lets the album's members read exactly
  the objects the album's entries reference, and nothing else of the
  owner's space (shared-content.md, Who reads and writes, rule 8). Taking a
  photo out of the album, or a member out of it, ends that read at once.
  Accepted: boxes can see that an album and the owner's library share
  objects. A photo someone else adds to the album is referenced from their
  own space the same way. The one thing an album keeps of its own is each
  photo's grid tile (512 px), since a library's tiles are packed by month
  and a pack cannot be shared without its neighbours; a tile counts only as
  its photo's adder wrote it, with the hash their entry names.
- An album's thing is made from its maker's account, so its name counts
  only as its maker or a member who may manage it wrote it.
- A family library: a library in a family organisation's space, so everyone
  in the family sees it.
- Links for people without Commonty: "anyone with the link can view", with
  one photo's file key, or the album's epoch key, in the part of the link
  that never reaches a server (after `#`), and optionally an expiry date and
  a password.
- Removing a photo from a shared album does not delete it from anyone's
  library. Only the photo's owner deletes it everywhere; while an album
  still references a photo, freeing it waits for the reference to go
  (storage.md, proof 5).
- Removing someone from an album or the family library re-encrypts
  nothing: a new epoch they never get, and the boxes refuse them
  (storage.md, Key hierarchy, Revoking).
- Boxes do not learn who opens a shared album (shared-content.md, Who reads and writes). They
  can see that an album is busy, how much and when; hiding that is later.

## Programs and services (the Photos API)

Approved by David 2026-12-10. Photos is a service of Developer settings
(agent.md), like Git, Files and Mail: the same socket or pipe, the same
program identity from the kernel, the same lock rules, the same hard
allow-list at the edge. Nothing here reaches an account action.

What a program may ask:

```
photos.list    { view?, album?, from?, to?, text?, kind?, limit?, after? }  entries: id, taken, kind, size, place, albums
photos.get     { id, what: original | edited | screen | grid }            the bytes
photos.import  { name, size, taken?, place?, caption?, album? }           + the file's bytes; dedup as backup does
photos.export  { ids | album | from+to | text, what: original | edited }  one file at a time, each with its details
photos.albums                                                              the person's albums and shared albums it reaches
photos.albumAdd    { album, ids }
photos.albumRemove { album, ids }
photos.trash   { ids }                                                     asks every time
photos.exportAll                                                           asks every time
```

- Scope, chosen in the question: "Read" or "Read and add", over "Whole
  library" or "These albums" (picked in the question). A program given
  albums sees only those albums' photos, in list, get and export; one given
  Read never imports, adds or removes. Hidden is never reachable by a
  program, nor Trash.
- Risky steps ask every time, saying what they do: moving photos to Trash
  (how many), exporting the whole library, and each thousand originals more
  in one sitting.
- Albums here are the person's own; shared albums come to programs later.
- Checks at the edge: ids as the library makes them; dates as seconds;
  text bounded; an import's size at most a video's largest (storage's
  file limit); details from the program never override what the file says
  unless the file says nothing (as Takeout's sidecars do).
- "Edited" is the recipe applied on the device as the editor shows it
  (photos-render's `edited`): turns, flip, straightening, crop, the four
  adjustments, drawn marks and words. Words are filled in the editor's own
  font, the app's Public Sans unpacked to TrueType and pinned by its hash
  (core/photos/render/fonts), at weight 700, shaped by HarfBuzz's rules
  (rustybuzz) and filled by ab_glyph, so an export matches what the editor
  showed; the walk compares the two (PhotoEditText).
- The CLI on top: `commonty photos list|get|import|export|albums|album-add|
  album-remove|trash`, with `--album`, `--from`, `--to`, `--search`,
  `--edited`; importing a folder reads Google Takeout's details beside each
  file.

Other Commonty services (a hosted site, a member VM) reach photos only
through a scoped grant that boxes enforce, never the app's socket (to build
with hosting and member VMs, compute.md):

- A site or VM given an album gets the album's reader key for one epoch,
  sealed to that site's or VM's own key, as an album member's device does.
  It reads the album's entries and the photos they reference through the
  album's grant (shared-content.md, rule 8) and nothing else.
- Taking the grant back is taking a member out: a new epoch it never gets,
  and the boxes refuse its old reader key within 10 seconds.
- Read only: a service never writes to an album or to anyone's library.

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

- Shared albums' core (core/photos/store/src/album.rs, storage's shared.rs):
  an entry points at its adder's copy with that copy's chunk keys and
  hashes, sealed in the album; the adder grants exactly the bundles of its
  own photos in the album, worked out from its own library, never from an
  entry; an entry counts only when its `by` is the member who signed it; a
  member reads from the boxes through the grant alone, every stripe checked
  against the adder's signing keys and every size checked before it sizes
  anything (hostile files and stripes are property-tested). Tested end to
  end against the gate (accounts keys tests): only referenced photos read,
  a planted entry opens nothing, taking a photo out, losing Write or leaving
  ends the read.
- Shared albums in the app (photos_albums.rs, photos.js photoShared):
  Albums lists them beside the person's own; sharing one picks a family or
  organisation; an album shows its photos, adds and takes out the person's
  own, and lists who sees it, where a manager adds or takes out people (a
  grant on the album, Settings' rules and PIN). Lists, entries and tiles are
  kept in the sealed cache and shown at once, then read again. Walk steps
  with targets: covers and an album painted under 100 ms, a photo opened
  under 100 ms, People under 100 ms.
- Shared videos play as the library's do: the page reads
  "a/<album>/m/<id>" by ranges, and the device reads only the stored
  chunks covering each range from the adder's kept original
  (storage's `RefReader::range`, every chunk held to its hash and every
  stripe to the adder's keys); a streamable kept form is itself the
  playable file, so nothing is rebuilt. Its opening seconds are kept on
  the device, sealed, like a library video's; the album's first videos
  are held ready to play. A video that cannot play offers its original.
  Walk step SharedVideo: starts under 300 ms.
- Not yet: links for people without Commonty.

Not yet: everything from the library on.

## Internal notes: PR 2 handoff (2026-12-11)

PR 1 shipped in #213 and #221. Uploads run as their own steps
(`core/storage/store/src/upload.rs`, `Device::upload_loop`). Photos reads
never wait on the client (`Device::unlocked_here`, keys kept from the
unlock). The page never goes blank; months are read again when their count
changes; the scroll bar is at the window edge; an import's progress shows
in the head; a killed CLI is stopped at its next step (the agent's
`Watcher`). Settings, Storage shows how many uploads wait and the last
error (`upload.log` beside the device's files).

PR 2, decided by David on 2026-12-10. Bring any architecture question to
him first.

1. Import from source, no local copy.
   - Today an import goes `lib.add` / `add_big`, then `Blobs::put` or
     `put_reader`, then `Client::put`. That appends sealed chunks to
     `commonty/cache/<bundle>` (David's 21 GB). A file already on this disk
     must not get a second encrypted copy there.
   - New storage path: chunks are cut and sealed straight from the source
     reader into a bundle held in memory (at most `BUNDLE_TARGET`, 16 MB,
     per bundle). Each full bundle goes out at once through the upload
     steps (`Prepared::send`, then `finish_upload`), and its chunk
     locations are recorded as Stored. No cache file.
   - Keep a small sealed "pending" list beside the catalog: source path,
     size, mtime, content hash. After a restart, or when the boxes were
     away, the import resumes by reading the source again and checking the
     hash. A source that changed is refused and reported, never stored
     half.
   - The local cache stays only for content with no other copy (new camera
     photos, edits).
   - The import also moves off the library lock. Renditions and the
     Lepton form are made with no `Photos` lock (they are pure; only
     `fp_key` is needed). Dedup and puts run under a writers-only mutex
     with no client held. `RwLock` write is taken only for the in-memory
     commit and `save`.
   - Memory: one file in flight per import. `WHOLE` is 256 MB in
     `photos_agent.rs` and `BIG` is 512 MB in the store: lower both, so
     anything over a few tens of MB streams. Check RSS with the walk's
     import (`walk_import`); David saw 3 GB.
   - Check `commonty_agent::server::require_authorized()` between files and
     between the steps of one file, so a killed CLI stops within a file.
2. On-demand tiles and screens.
   - Today every grid pack and every screen picture is kept on disk
     (`photos/cache`, 948 MB for David), with in-memory budgets of tiles
     512 MB, screens 256 MB, video heads 128 MB and fitted 192 MB
     (`Photos::open`, `MOST_FITTED`).
   - Change: fetch tiles and screens from the boxes on demand, batched a
     screen at a time, with the visible screen first and prefetch at most
     one screen ahead.
   - Locally there is one LRU recent-view cache, 200 MB by default, under
     Settings > Storage "Keep recently viewed". `Settings::cache_mb` and
     its control already exist (default 200) but nothing reads them yet;
     0 means keep nothing.
   - Lower the memory budgets to match. First paint stays under 100 ms:
     tiles in the cache first, then the rest of the visible screen.
     `PhotosFirstPaint` and `PhotosImportPaint` hold it.
   - Do the same wherever Photos or Movies keeps large data on the device
     by default. Movies keeps downloads only when the person chooses to.
   - Update this page's Browsing section. It still says every device keeps
     the whole library's grid thumbnails, and computers keep all screen
     pictures.
3. Reclaim Stored bundles.
   - `commonty/cache/<bundle>` is kept after a bundle is Stored. Only gc
     deletes it (client.rs, the gc pass), so the cache never shrinks.
   - After `finish_upload` records a stripe, and the pieces are checked on
     the boxes, the cache file can go (reads then go through
     `bundle_bytes` / `fetch_bundle`). Keep within the same recent-view
     budget, or drop at once for import bundles.
   - Run a one-time pass over existing Stored bundles for David's 21 GB.
     Never delete a bundle that is not Stored.
   - Add a storage test: after the pass, every file still reads from the
     boxes alone.
4. WebKit cache.
   - `photo:` responses are sent `private, max-age=31536000, immutable`
     (lib.rs, the `photo` scheme), so WebKit's disk cache holds them too:
     WebKitCache 436 MB on David's laptop.
   - Send `no-store` for anything our own capped cache already holds.
   - Cap WebKit's disk cache at about 100 MB. That needs WebKitGTK's
     website-data-manager settings, which means the `webkit2gtk` crate:
     a new dependency, to ask David first.
   - Separately, CacheStorage (566 MB) is the old system's: origins
     photos.commonty.org and 127.0.0.1 (Ente's "thumbs", Jellyfin's
     "embydata"), from September. Clear website data for every origin
     that is not the app's own (no old-system support).
5. Per-service storage audit.
   - Rule: a device keeps no copy of data beyond small catalogs and the
     capped recent-view cache, unless the person chooses offline (Movies
     downloads).
   - Go through Files, Mail, Git (repository copies), Movies, Photos
     (packs, screens, video heads, fitted pictures, `local/`), shared
     albums (`photos_albums.rs` cache) and the storage cache. For each,
     list what it keeps, how big it grows, and its cap, then fix any
     that has none.
   - The walk's `PhotosImportGaps` (no gaps between months during an
     import) and `PhotosEdge` (scroll bar at the window's edge) stay.
