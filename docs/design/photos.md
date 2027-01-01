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
- Emptying Trash, the freeing pass and new thumbnails read what they need
  first, with the library held by nobody, so no change waits for a box then.
  A photo leaves Trash only if its entry and its months' packs were read as
  they are now, asked again right before each is deleted; one that was not
  stays, and the others go. An original is
  freed only if every entry was read: one that changes while the pass runs
  counts as last read in it, as an entry never refers to another original
  than its own; one that was never read stops the freeing.
- Emptied photos' thumbnails leave their packs at once.
- Checked by tests (a forced fingerprint collision keeps both, deleting one
  of two duplicates keeps the other, a crash anywhere in freeing keeps every
  original still referred to) and by the model `proofs/model/Photos/Dedup.lean`
  (dedup never loses an original).

## Backup

Version one backs up from Android and from computers. iPhone comes later.
Uploading while the phone's Commonty is locked is designed, not built
([add-key.md](add-key.md)).

- Android: the app watches the phone's photos and uploads new ones in the
  background, with the background service the app already has, while it is
  unlocked: after each unlock, every five minutes, and at once when the
  Backup page sees something new. A photo just taken needs no minute to
  settle on Android 10 and later, which lists none before it is whole. On
  Wi-Fi only is on by
  default, while charging only is off (both settings): while a locked app
  sends nothing, both at once would seldom let a photo up. Which folders are
  backed up is chosen per folder; the camera is on by default. A file is
  known by its place, size, time and bytes; after the app is installed anew,
  one whose bytes the library already holds, compared byte for byte, gets no
  second entry. A file of 48 MB and up is not compared and comes in again
  (`app/photos/src/photos_phone.rs`).
- Computers: watched folders (a camera import folder, a phone plugged in),
  chosen in Photos' settings, looked through after each unlock and every
  five minutes while unlocked. A file still being written (changed in the
  last minute) waits; a file touched, renamed or moved but with the same
  bytes is not sent again (`app/shared/take`, `app/photos/src/photos_backup.rs`).
- Backup goes one way. Deleting a photo on the phone never deletes it from
  Commonty.
- "Free up space" removes the phone's copies of photos already stored on at
  least two disks.
- Upload resumes where it stopped; nothing is half kept.

## Import

Photos picked with "Add photos" on a computer are listed until they are in,
sealed beside the library: what a lock or a stop left goes in after the next
unlock, and the page then names what is missing (photos_adding.rs).

A photo a person adds is in whether a box answers or not. It goes straight to
the boxes; where they do not take it, it is sealed on this device as any other
save is, shows at once, and goes with the next sync. For a minute after a send
that no box took, and while the services do not answer, the next ones are saved
here without a try. Such a photo is compared with none already there, as that
may read the boxes. A test adds pictures and a film with the box away, starts
the app again, and reads them on another device
(`a_photo_added_with_no_box_is_in_at_once_and_sent_later`).
An import and a watched folder wait for the boxes as before: a copy of all they
bring would fill the disk.

Version one imports:

- The old system's Ente library: its rescued originals and its database dump,
  so albums, dates and captions come across, not just files.
- Google Takeout: Takeout puts dates, places and descriptions in a JSON file
  beside each photo; the importer reads them and puts them back on the photo.
- Overlapping exports share stored bytes where they are identical
  (Duplicates); every photo imported stays in the library. The same file
  imported again, known by its name, size, source and bytes, gets no second
  entry, and comes out of Trash if it was there.
- Ente without its key: each file's title, dates and content hash come
  from the rescue's records, matched to the files by their bytes. With the
  owner's master key, typed into the import screen when the person wants
  it, also its albums, favourites, captions and places, opened from the
  database dump; the key is used once, in memory, and never kept or read
  from anywhere else (`core/photos/import`).
- What to import is picked in the system's dialog; a file the source has
  no record of still comes, with its own date. Files too large to hold in
  memory (48 MB and up) stream into storage, a video with its index moved
  first as a whole one is (`mp4::streamed`).
- No copy on the device (David, 2026-12-10): a file already on this disk
  never gets a second, encrypted one. Its original and screen pictures are
  sealed straight from the source file into a bundle held in memory, and
  each full bundle goes to the boxes at once (storage's `direct.rs`); a few
  files share one bundle. The import holds one file at a time, does its work
  (renditions, the lossless form) with nothing of the library held, reads
  the library only to place it and holds it only to commit a few files
  together. A program that is stopped, or a lock, stops it between steps.
- An import that did not finish goes on by itself: what it has not brought
  in is listed beside the library, sealed (each file's path, size, modified
  time and, once read, hash). When the boxes were away, or the app stopped,
  it reads each source again a few minutes later and refuses one that
  changed (the import screen lists it); nothing is stored half. An account
  with no boxes yet keeps files in the device's cache, as every save does.

## Browsing

David's requirement (2026-12-08): photos and videos load instantly, with no
lag when scrolling or opening anything, and no tricks: no placeholder tiles,
no blurry picture swapped for a sharp one. Every frame shows the real image
at the size it is shown. It is met by making loading and drawing fast:

- A device keeps no copy of the library (David, 2026-12-10). It keeps the
  library's small records (the timeline's index, entries, albums) and, in
  one recent cache, the pictures viewed lately: least recently used out
  first, 200 MB by default, set in Settings, Storage, Keep recently
  viewed (Nothing keeps none). The map's tiles, Movies' pictures and
  Games' covers share that budget. Everything else is fetched from the boxes when it is looked
  at, read with no client held while the boxes answer.
- Reads never wait for the client (2026-12-11: Photos went blank while a
  sync held it). Where each picture is, and the key that opens it, is taken
  from the client at an unlock (the grid's packs) and at each sync
  (everything), while it is in hand (app plans.rs, storage plan.rs). A
  picture is read from this device's storage cache when its bundle is not
  on the boxes yet, else from the boxes. Opening the timeline answers from
  the records alone; the newest month's tiles are fetched behind it.
- A picture leaves the recent cache only once storage says its other copy
  is Stored on the boxes; nothing leaves it before this version has opened
  and answered, so going back to an older version finds what it left.
- The timeline's index loads first, from the device's disk: the first screen
  is instant, offline too.
- Grid: real thumbnails at the grid's display size, and a 2x size for hi-dpi
  screens, made at upload and packed per month into a few encrypted pack
  files, never one object a picture. Packs are per space: each space's
  month's pack is sealed under its own random key, wrapped by the space's
  epoch key (storage.md, Key hierarchy). A device reads which photos each
  pack holds from its table alone, and a pack's pictures when the screen
  shows its month: the visible screen first, read ahead at most a screen.
  One read per pack, however many tiles ask at once. A pack is added to as
  storage has it, not as this device last saw it, and one two devices added
  to apart is joined (`joined::pack`): the pictures of both are in it. A
  photo whose grid picture is missing gets it again from its screen picture,
  after an unlock (photos_mend.rs). They are decoded
  (`createImageBitmap`, by the page: the engine decodes with SIMD or hardware
  decoders) and kept decoded in memory around the viewport, drawn once into a
  canvas that keeps its pixels, with a prefetch window that grows with scroll
  speed. A tile not decoded by the time it is on screen is a bug to fix,
  never something to mask.
  - The scroll bar dragged through a large library is the one exception: one
    of its pixels is a screen or more, and a screen of tiles, a read and a
    decode each, takes some 50 ms, so most of a drag showed empty places.
    While a frame moves more than a screen, only that screen is drawn, its
    photos small (96 pixels) from one JPEG the device makes of its tiles
    (`gs`, `commonty_photos_render::sheet`), and tiles scrolled past before
    they were begun are dropped. The tiles' own pictures take their place
    when no newer screen waits. Measured by the walk's PhotosBar steps (20,040
    photos; the share of the screen's photos drawn over the drag's frames, 4
    cores, llvmpipe, 3 walks each): slowly 31 to 35 % before and 48 to 61 %
    since, fast 3 to 5 % and 14 to 28 %, one jump 41 to 52 % and 81 to 94 %.
    PhotosBarJump fails under 65 %. In a drag the share follows the machine's
    speed too closely to have a limit; PhotosBarFast fails when more than a
    tenth of the photos passed are read one by one and not with their screen,
    or when a picture that came is not drawn by the next frame.
  - Under them all, every photo in 16 colours (`commonty_photos_render::glance`,
    photos_glance.rs): 48 bytes a photo, a whole view of them in the page, so a
    place shows its photo's colours in the frame it comes on screen, before
    its month is read. The device makes them once from each pack of tiles,
    behind the window and never while it asks for a picture. A computer reads
    the packs it never held for this, one at a time, and keeps them on its
    disk, the newest months first, while they fill less than half of what
    "Keep recently viewed" allows (`Photos::pack_ahead`): a month opened later
    has its tiles here, and nothing looked at goes for them. Packs
    are read from storage three at a time, the one asked for last first
    (`turns.rs`): a drag through the years asks for every month it passes.
    20,040 photos over a line of 50 Mbit/s and 40 ms, from a fast drag's stop
    to its pictures: 6.5 s before and 0.07 s with the tiles kept; 6.8 s and
    1.4 s on a computer that has none yet. A phone makes them only
    of what it looked at, so no data is spent on them, and a month never seen
    there comes as before. Kept sealed on the device (the local record
    `glances`), never in storage. The same drags: 98 to 100 % of the places
    filled at every speed, the pictures as before. The PhotosBar steps fail
    under 90 %.
  - Threats of the glances, each with a test: a hidden photo's (none is made,
    one made before is dropped here and from the disk as it is hidden, and
    the view Hidden is refused); an address kept from before a lock (the
    opening's token).
  - Threats of the sheet, each with a test: a hidden photo's tile in one
    while Hidden is locked (refused whole, by the check every picture has);
    an address kept from before a lock (the opening's token); a list made
    long to use up memory (at most 160 tiles).
  - Each canvas is kept in memory (`willReadFrequently`), not on the GPU:
    WebKitGTK paints nothing of a GPU canvas taken out of the page and put
    back, which is every tile after the viewer. Only a real GPU shows it.
  - A picture is one canvas, so a row already taken out of the grid fills
    nothing when its month comes late: it would take it from the tile shown.
  - Not in a worker: the page decodes the tiles itself, as it must keep doing
    in WebKitGTK's composited window. An `<img>` is not it either: WebKit
    decodes it again on the page's thread as it paints (2.6 ms a frame,
    2026-12-19). Measured by the walk's PhotosScrollLoad (300 frames of a
    fling, llvmpipe, the same machine, 3 walks each): the worker 6.3 to 6.9
    ms of the page's thread a frame and frame gaps p50 21 to 22, p95 40 to 42,
    max 47 to 51 ms; the page decoding in two bitmaps 8.4 to 8.7 ms, gaps p50
    25 to 26; the page decoding in one bitmap and one draw (what ships) 8.5 to
    8.9 ms, gaps p50 21, p95 35 to 37, max 42 to 66 ms; `<img>` 5.6 to 6.5 ms,
    gaps p50 20 to 23, p95 34 to 36. The fling is as smooth, the page's thread
    does 2 ms more a frame.
- Home readies Photos while it shows: the first screen's tiles, decoded, and,
  a moment later, the first video among them in a paused player. The window
  loads its video engine from disk the first time a video is readied, on the
  page's own thread, so it does that on Home, not as Photos opens.
- Open: a screen-resolution rendition (2560 pixels on the long side, good
  quality, and the same at 1280 for viewers that fit within it, a quarter
  of the decoding) made at upload and stored beside the original. It is what opening
  a photo shows, not a preview. A device fetches the ones on screen and
  near it ahead, and keeps those viewed lately in the recent cache (a hidden
  photo's never). The original is fetched only to
  zoom past screen resolution or to export. The device fits it to the
  viewer's size (a small, high-quality JPEG) ahead of time on its own
  threads for the photos on screen and near it, kept in memory within a
  budget, and the window decodes those on screen within its own budget, so
  a tap or click only draws (`app/tauri/src/photos_fit.rs`).
- Videos are kept streamable (the file's index first, `mp4.rs`, rebuilt to
  the original byte for byte). Their first seconds at full quality are read
  ahead for the videos on screen and kept in the recent cache. Playback
  starts from them while the rest streams; seeks fetch ranges in parallel.
- WebKit keeps nothing of ours: every `photo:` answer says no-store (the
  app's own capped caches hold them). Before the window starts, WebKit's
  disk cache is cut back past 100 MB, and the old system's website data
  (CacheStorage, other origins' local storage) is let go (`webdata.rs`).
- One way to play on every system (David, 2026-12-08): the page reads a
  video's bytes by ranges from the app's own `photo:` address, mp4box.js
  (vendored and pinned in `app/web/vendor/mp4box`) cuts them into
  fragments as they arrive, nothing re-encoded, and a MediaSource plays
  them (`app/web/shared/video/video.js`). A seek reads from the keyframe
  before it. A video the window cannot play (a codec it lacks, a file that
  is not one) says so and offers the original as a download; it never
  fails silently.
- H.264 and HEVC are covered by patents. On Linux, GStreamer decodes with
  the computer's hardware decoders first (VA-API, NVIDIA, which come with
  the system's licensed drivers), VA-API before NVIDIA's NVDEC, whose start
  alone (a CUDA context per video) cost HEVC its 300 ms. FFmpeg's software decoders in gst-libav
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
- Viewer (`app/web/shared/photo/`, which knows no app and is handed what it
  shows): the photo fills the window. Arrows at its sides, and zoom buttons
  with the size ("Fit", or the percentage once zoomed). The arrows come as the
  pointer moves and go once it rests 2 seconds; there is none at the first and
  last photo. The zoom buttons stay for as long as the photo is zoomed or the
  pointer is anywhere on it, over whatever is drawn of the photo. Escape
  leaves the photo from every state, zoomed or not and whatever has the
  focus; an open menu or question, and a video's full screen, take it first. The arrow keys and a
  swipe go on too. The details are under the photo: scrolling down, the
  info button or "i" brings them up.
- Zoom: the wheel, or a pinch, around the pointer; + and -; a
  double click goes to 100 % (one of the photo's pixels to one of the
  screen's) at that point and back; 0 fits it again; at most 800 %. Zoomed,
  a drag or two fingers on a touchpad move the photo, never past its edges, and
  nothing goes to another photo. At 100 % the photo lies on the screen's own
  pixels, none of them mixed from two.
- A pinch or the wheel zooms the photo wherever it is made over it,
  its bar and buttons included, and never the app's window. WebKitGTK would
  magnify the window itself for a touchpad's pinch: `app/tauri/src/pinch.rs`
  gives it to the page instead, as the wheel with Ctrl. Over a photo that is
  not zoomed, the wheel turned down goes to its details and turned up comes
  back from them. One turn of the wheel does one thing: zooming out stops at
  "Fit" and runs on into the details only after a rest of a quarter second.
- A zoomed photo shows its original's own pixels. The device decodes the
  original (photos-render, `Deep`), turned upright, and cuts it and halves
  of it into pieces of 512 pixels; the window decodes only those in sight,
  over the picture already there, so it never holds a large photo whole.
  An original not on this device is read from the boxes meanwhile, and the
  viewer says "Loading the original".
- Threats, each with a test (app/photos `e2e.rs`, render `deep.rs`): a piece
  of a hidden photo is refused while Hidden is closed, and what was decoded
  of one goes as Hidden closes and at a lock; a piece of any photo but the
  one zoomed into is refused; a piece outside the photo is an error; no
  piece is kept by the window's cache.
- Details: when, the camera, its lens and exposure, the size in pixels and
  bytes, the place and the file's name. The lens and the exposure are read
  from the original as the details are looked at (`exif::shot`) and kept
  nowhere. The town near a place comes from the world built into the app
  (`map::near`), so no place is asked of a box; with none within 50 km the
  place stands as its coordinates.
- Favourites, albums and a map of photos with places.
- A hidden folder: photos kept out of the timeline, opened with the PIN or
  fingerprint.
- When a photo was taken comes from the file itself: a photo's EXIF (a
  JPEG's, a raw's, a HEIC's Exif item), a video's movie header (mvhd); the
  file's own time only when it says nothing. Versions before 0.14 read
  neither for videos and HEIC, so those fell in the month their files were
  copied. After an unlock, a computer reads
  each such entry once (`dated` in the entry, synced) and moves it to its
  own date when the one it had is more than a day later, never otherwise
  (`app/tauri/src/photos_mend.rs`).
- Videos and HEIC get grid pictures from a frame of their own, made by
  ffmpeg in its sandbox on a computer that has it (HEIC needs ffmpeg 7.1),
  stored as an upload's are. Until then the grid draws them as what they
  are, a play or photo mark on a tile of their own, never empty space.
- Camera raw files are their own tiles (a NEF beside its JPEG twin stays
  two photos, David 2026-12-17). Their grid and screen pictures are made
  from the largest JPEG the file carries, turned upright by the raw's
  orientation, and they are dated by the raw's own EXIF
  (`core/photos/core/src/raw.rs`): TIFF-based raw (NEF, CR2, ARW, DNG,
  PEF, ORF, RW2: IFDs, SubIFDs, single JPEG strips, and Nikon, Olympus and
  Pentax maker notes), CR3 (its PRVW box; date and camera from CMT1 and
  CMT2) and RAF (its header). The reader is our own and bounded (64 IFDs,
  512 entries each, every place checked against the file's length, at
  most 64 MB read for a preview) and never draws a lossless sensor JPEG. A
  preview is found from the file's first megabyte, so a raw too large to
  hold whole still gets its pictures. A raw an earlier version left without
  a grid picture gets one on the pass after an unlock: its original read in
  two parts from storage (its first megabyte, then the preview), never
  whole and never kept on the device; one with no preview this device draws
  is noted per device under the reader's version, and asked again when the
  reader changes.

**The device's record of the library** (entries, tiles' places, stamps: the
sealed `photos/state`, 17 MB for 20,000 photos) never makes anyone wait:

- It is brought up to date with the library let go (`Look`): storage is read
  and compared, and the result put in its place in a moment. Changed here
  meanwhile, it looks again. Nothing new, nothing is written.
- A photo's change writes that entry alone, at once, beside the record
  (`photos/state-since`), so a photo just hidden is hidden after a sudden
  stop too. The next whole record takes it in.
- It says which fields its writer knew (`form`). An older version on the same
  device writes it anew without a field it does not know (0.14 leaves out an
  edit's filter) and with every stamp as it was: the entries that may have had
  one are read from storage again at the next refresh. Until then an edit with
  nothing in it shows by the record beside the entry (`photos/marks`).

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
- The map is on screen within 300 ms of the first click, when the pointer
  or the keyboard came to its button before, and 100 ms of the next ones
  (the walk holds both). Its library and style are loaded, and the planet
  looked for, once the grid has readied what it shows. The map itself starts
  out of sight as its button is come to. The land is drawn first and waits
  for no names, the photos next, then how many are in each and the names.
  What draws each of these is built ahead, on a small map out of sight, a
  part at a time and only while the person does nothing. The photos are grouped while the land is on its way. The world built into the app always lies under the planet,
  so a tile still on its way shows the world and never a gap; a planet found
  late is laid over what is drawn. Left, the map is kept out of the page
  with its view for five minutes, its stylesheet off; a lock lets it go and
  forgets the view. The signed record last read is drawn from at once and a
  newer one looked for behind it. A chunk's third piece is asked for when
  a box of its first two has sent nothing within 150 ms, so a silent box
  holds nothing up and one that is sending is waited for.
- The map says "© OpenStreetMap" (ODbL) on it, drawn by the page, not by
  MapLibre's attribution control (which writes markup); a tap opens its
  copyright page, the one address the page can ask the app to open.
- Map is its own place in Photos' list. Photos with places show as
  clusters, a green bubble with the count (the canvas); a tap zooms in or,
  once they no longer split, opens the photos there.
- The map comes with the release (David, 2026-12-15): `commonty map`
  signs Protomaps' build, checked against Protomaps' own list, and the
  glyph pack; the box with the most room fetches them and puts their pieces
  on every box, a newer planet at most monthly, the old one kept until the
  new one is whole (storage.md, Public fleet files: Delivery). Weekly, any
  computer checks the published file and puts back what a box lost.
- The glyph pack is the app's Noto Sans with Noto Sans CJK 2.004 (Simplified
  Chinese, which carries kana and Hangul) added where Noto Sans has no
  glyph, from Hangul Jamo and U+2E80 up; made at build time by Stadia Maps'
  `build_pbf_glyphs` (core/photos/glyphs), which nothing in the app or on
  the boxes carries.

## Search

Everything is searched on the device; boxes only hold encrypted indexes.

- Version one: date, place, album, camera, file type, videos and
  screenshots, from the photos' own details. Built
  (`app/photos/src/photos_search.rs`):
  - The header's search on Photos' screens. What is typed is a view of the
    timeline, `search/<words>`, drawn by the same grid, so months, the viewer
    and the way back are the same. The app-wide search says how many there
    are and opens it.
  - It reads the library's records, in memory while unlocked. They are the
    index already, so there is no second one, nothing new on the disk, and
    no box is asked.
  - Every word is to hold: a year, a month's name, a day beside a month,
    `2025-12-24`, the beginning of a word of the town, an album, the camera,
    the caption or the file's name, a kind, or a file's type. Days are those
    where the photo was taken. A number of one or two digits is not looked
    for in a file's name.
  - The town is the nearest within 50 km that the built-in world names, as in
    a photo's details, so small towns are not found.
  - Suggestions finish the word being typed, with how many photos each
    leaves; the eight with the most.
  - Never Hidden, open or not, nor Trash (`photos_answer_only_unlocked_and_hidden_ones_ask_again`).
    Shared albums are not searched.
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
  photo is shown; Reset always works and an edit costs almost no storage.
- The device draws it (`with_edits`) on what the grid, a sheet and the viewer
  ask for, by the export's own render: fitted, on the screen's picture; in
  the grid, on that at half when it is here, else on the tile, so it needs no
  network; zoomed in, on the original. A part cut out that is larger in the
  original than in the screen's picture is sharpened from the original
  without zooming. Nothing drawn is stored. An address names which edits
  (`<id>.<when saved>`), so no picture kept from before is shown after. The
  editor's own picture (`s`) and pixels are as taken. A photo whose blur
  cannot be drawn is not shown rather than shown without it. The glances are of
  the photo as taken.
- Version one: rotate, crop and straighten, brightness, contrast, warmth and
  saturation, trimming videos, and markup: pen and highlighter drawing, text,
  arrows and shapes, kept as layers in the recipe. How solid
  each mark is, and the last whole edit, are kept beside the entry in a
  record of their own (`photos/marks/<id>`, the store's marks.rs), found by
  the mark's content: versions that know no opacity rewrite entries and never
  open it. A mark without one is solid. Where such a version saved other
  edits, the editor opens on those, says so, and Undo brings back the ones
  made here. It goes with the photo; one whose photo another version deleted
  for good goes at the weekly clean-up. If it cannot be read, the editor says
  so and does not open the marks as solid.
- Edits not saved yet are kept on this device, sealed with its other small
  records and never in storage, half a second after each change (at once
  while a save runs, and before a lock, a close or a quit), one draft a
  photo. After a lock that came by itself, or a stop, the editor opens on
  them with Save waiting, and Undo takes them away. If the saved edits
  changed since, it opens on those, and Redo brings the draft. Save and
  Discard end it (not one of something done while that save ran, which
  neither waits for the save nor goes with it); a photo deleted for good takes its draft along. A drafts
  file that cannot be read is neither used nor written over; a damaged one
  is put aside and a new one begins.
- When another device saved edits to the photo while it was open here, Save
  asks first: Use mine or Keep theirs. It compares with what is stored at that
  moment, edits put aside by an earlier join included. The ones not chosen are
  not lost: the other device's are kept in the marks' record, on every device,
  until a save by someone who was shown them, and one's own as the draft; Undo
  or Redo in the editor brings them.
  Two devices that save without having seen each other show the later, with
  the other kept the same way.
- No change waits for a box: it is made on the entry this device last read,
  kept here and shown at once. Where storage by then has another, that one
  is joined into it now if it is on this device, else once it has come. So
  Save asks about the edits this device has; the refresh brings them.
- Crop has handles at the frame's corners and sides; the photo is dragged and
  zoomed (wheel, pinch, + and -) under it, the rest of it dimmed round the
  frame. Let go, the frame grows to fill the room in a fifth of a second. A
  shape (original, square, 4:3, 3:2, 16:9, each on its side too) is held by
  every handle; it is a way of moving the frame and is not kept in the edit.
  The size in pixels is the one the export makes. The frame cannot leave the
  photo, at any angle, so an edit never has empty corners. Turning and
  mirroring take the crop with them, and straightening keeps its middle on
  what it was on. The sums are `crop.js`, the hands `cropper.js`.
- The editor opens on what was saved. Crop also turns by quarters, mirrors, and
  turns by a free angle of up to 45 degrees either way, by tenths, on a dial with a
  grid over the photo; the photo is drawn larger so no corner shows, and
  marks stay on what they mark. It zooms as the viewer does.
- A mark that the crop or an angle leaves outside keeps its place, after Save
  too: the record beside the entry has it as it was drawn, so undoing the crop
  brings it back, and a blur hides again what it hid. Drawing leaves out what
  is outside. The entry, which versions that know no record read, has only
  what of each mark is in the picture (`Mark::kept`): none of one wholly
  outside, lines cut at the edge. Two limits there: text that starts outside
  is left out though its end would show, and undoing the crop in such a
  version does not bring back what was cut, a blur included; the whole edit
  is then one Undo away in this one.
- The editor's tabs are symbols with their words (Crop, Adjust, Filters, Markup) over
  the photo, their tools one strip of symbols with tooltips under it, so the
  photo keeps the room. Cancel, Undo, Redo, Reset and Save are in the same
  places whatever the tab. Adjust shows one slider, that of the symbol picked;
  a dot marks each one that is not at 0.
- A filter is a name and a strength in the recipe, over the adjustments: a few
  of the same CSS filter functions, which the render works out alike
  (`FILTERS` in photos-core's recipe.rs and the page's filters.js, held to
  each other by a test). The tab shows each on a small picture of this photo
  as it is turned, cropped and adjusted. A version that knows no filter shows
  the photo without it, and leaves it out of an entry it writes for any
  reason, even a favourite; the whole edit beside the entry still has it, so
  it is not lost (marks.rs, `held`). A filter of a later version shows
  nothing rather than making the entry unreadable.
- Every step can be undone and done again until Save. Reset
  is a step too: it undoes every edit where it stands, and saving then takes
  the recipe off the photo, on every device.
- What each way out does to the stored photo, each with a test. **Save** writes
  the recipe: the photo's entry and the small record beside it, nothing else.
  **Cancel** writes nothing of the photo; with Discard the draft on this device
  goes as well. **Reset** (Revert to original) changes only what the editor
  shows; saved, it takes the recipe off the entry. The original's file is not
  written by any of them, not even with the same bytes (devices.rs,
  `save_and_revert_change_the_recipe_and_never_the_original`).
- Leaving the editor with something not saved asks first, on Cancel,
  Escape, a phone's back arrow or Android's own back, on another screen, and before a lock, a close or a quit the person asked for:
  Save, Discard or Keep editing (app/web/leaving.js).
- The eyedropper takes the colour of the original's own pixel under the
  pointer as it is seen, the adjustments in it and marks not: the device
  answers with squares of the photo's pixels at its full size
  (photos-render, `Deep::pixels`), under the same rules as a zoomed photo's
  pieces. A glass shows the pixels around it and the HEX. It is in Markup's
  strip (I) and in the colour menu; a press takes that pixel's colour for the
  marks and copies its HEX.
- Markup's tools are icons in one slim strip over the photo, each with a key:
  select, pen, highlighter, arrow, line, rectangle, ellipse, text, blur and
  eraser. A line is a pen's stroke of two points. The eraser cuts a pen's
  stroke where it goes and takes any other mark whole. A mark is
  picked, moved, resized and deleted after it is drawn, and its width (a
  text's size), colour and opacity changed. Text is typed where it will
  stand. Words being typed count as a change, for Save and for the question
  on leaving. The device draws each text once for where and how large it is;
  until a new drawing is here the last is shown in its place and size, and
  very large letters are one drawn smaller, so all of them together take
  64 MB at most. A mark without an opacity is solid, a highlighter 45 %.
- A blur is a mark on the photo itself, under every other. The render
  averages the photo in squares about as large as the blur and draws only
  those, so the pixels cannot be worked back; the editor shows the page's own
  blur of the same size. Threats, each with a test:
  - An older version shows what was blurred: the entry keeps a solid cover in
    its place, which every version draws; the blur itself is in the record
    beside it.
  - Straightening or turning moves the blur off what it hid: it grows to hold
    its turned corners, and is never moved.
  - Cropping it away loses it, and undoing the crop shows what it hid: it is
    kept whole beside the entry (above).
  - A blurred photo is shared whole: an album takes it only as drawn with its
    edit (An edited photo in an album). One whose edits cannot be read is not
    added.
  - Someone takes the blur for being everywhere: until shared albums
    draw edits, saving one says where it is not.
  - Not covered: a photo blurred after it was shared stays whole in the album.
- A colour is picked in a menu of the kit's (kit/colour.js): a field of
  saturation and brightness, hue, opacity, and the numbers as HEX, RGB or
  HSL. The twelve used last and the ones the person saved and named are one
  sealed record of the account's, `photos/colours`, so they are on every
  device; two devices' changes are joined (photos-store, colours.rs).
- Exporting gives the edited photo, or the original if asked. Download too: a
  photo with edits opens a menu, as edited first; the device gives the
  original only where that word came with it, and says so when the edits
  cannot be read or drawn now, instead of giving the original.
- Later: retouching, editing a motion photo's movement.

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
  in the family sees it. It is a shared album with a fixed thing made from the
  organisation's record (`photos_albums.rs`, `family`), so every device finds
  the same one and nobody has to make it; any organisation with Photos has one.
  A photo in it stays its adder's own, as in an album, and is shown by month.
  An app from before it lists it among the shared albums, as "Family
  library". The device keeps the entries it has read, sealed, each with the
  version of its file, and asks the boxes only for new and changed ones.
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

### Likes and comments

Members who may add photos can like and comment on a photo and on the album.
The code is core/photos/store/src/talk.rs and app/photos/src/photos_talk.rs.

- Each member has one file in the album, `talk/<account>`: all they like and
  say there. It is sealed under the album's keys as its entries are. A box
  sees one more small object of the album that changes now and then.
- It counts only if the account in its name signed it: the same signature, in
  the access record, by which an album's entry counts. Pages judges each
  change in one shared text by its writer; here each writer has a file, so the
  file's signature is enough.
- What a device has read it joins with what it reads next. The later change
  of a comment or a like wins, and one taken back stays so. A member who puts
  an older file back, or takes one away, changes nothing for those who read
  the newer; the writer's own devices put it back.
- Who manages the album can remove anybody's comment. Their removals are a file
  of their own, `talk-off/<account>`, and count only if its signer might manage
  the album when they signed it.
- What a person does is written down on the device first, sealed, and shown at
  once as waiting. It goes into the album behind the window, or after the next
  unlock or sync.
- Somebody taken out of the album can write nothing more: the boxes refuse
  them, and nobody reads a file signed after. What they said before stays until
  a manager removes it.
- Somebody who may only view reads all of it and writes none: writing in an
  album's space needs the right to add.
- What a manager removed is no longer shown, but lies sealed in its writer's
  own file until they delete it.

Records (records.md) merges these things the same way, but does not yet tell an
app who wrote a field or keep a member from changing another's record, and no
box holds its logs yet. So the form stays behind one door: the app hands in
what the person did (`Act`) and shows what counts (`Talk`).

| Threat | Met by | Tested |
| --- | --- | --- |
| A member writes, changes or deletes in another's name | a file counts only as its own account signed it | `only_a_members_own_file_speaks_for_them` |
| A member puts an older file back, or takes one away | joined with what was read before; its writer's devices put it back | `words_written_over_taken_away_or_put_back_to_older_ones_stay_as_they_were` |
| Somebody who does not manage the album removes another's comment | removals count by the signer's right when they signed | `who_manages_takes_any_comment_out_and_nobody_else_does` |
| Two devices at once, or one offline, lose a comment or bring one back | each thing is joined by itself, in any order | `two_devices_at_once_lose_nothing_and_what_was_taken_back_stays_so`, `joining_is_the_same_in_any_order` |
| A box that does not answer makes a device write over what was said | an own file that does not come or read is never written over | `a_box_that_does_not_answer_or_a_file_that_does_not_read_is_never_written_over` |
| A hostile file shows what it should not, or too much | ids, lengths, counts and direction marks are checked before anything shows | `a_hostile_file_shows_nothing_it_should_not` |
| An older app drops what a newer one wrote | fields it does not know are kept | `what_a_newer_app_keeps_in_a_file_stays` |
| Somebody taken out goes on writing | the boxes refuse; what waited on their device is dropped and they are told | `members_like_and_comment_offline_too_and_who_is_taken_out_writes_nothing_more` |

### News

What others add to a shared album or the family library, and what they write
there, is said through the app's own notices (notifications.md): "Anna added 12
photos", "Ben commented". The code is core/photos/store/src/news.rs and
app/photos/src/photos_news.rs.

- Gathered: an album's news is one notice, said when nothing more came for two
  minutes, or after fifteen at the latest, and an hour apart at least. The next
  takes the place of the one before.
- Not said: likes, one's own doings on another device, what was there when the
  album was first read on this device, what was taken back before it was said,
  and what the person looked at meanwhile.
- The bell on an album's page turns its news off on this device. Photos'
  settings turn all of it off.
- A locked phone hears through the previews it has (feed.md, Notify-only key).
  A comment's preview says who commented and in which album, never what they
  wrote, and one device sends one an hour at most for an album. An album whose
  bell is off is quiet on the locked phone too. A phone whose Photos previews
  are off says "Something new" and no more.
- What a device remembers of it is its own, sealed: a record for each album,
  `shared/news/<album>`. A device that lost it says nothing of what was there before.

| Threat | Met by | Tested |
| --- | --- | --- |
| Many small changes nag | gathered, and an hour apart | `photos_that_come_one_by_one_are_one_notice`, `what_never_stops_coming_is_said_all_the_same` |
| Something is said twice, or after it was looked at | each thing is known by its mark once said or looked at | `what_was_looked_at_or_taken_back_is_not_said`, `what_did_not_read_for_a_while_is_no_news_when_it_does` |
| A new device says all an old album has | the first reading is no news | `an_album_read_for_the_first_time_has_no_news` |
| A locked screen shows a comment's words | the preview has none; a notice is quiet where the computer's lock is not watched (notifications.md) | core/feed's `notify` tests, `a_computer_that_does_not_lock_the_app_is_shown_no_words` |
| An album turned off is still said, on a locked phone too | asked of the settings at each notice; the phone's store marks it quiet | `what_others_did_is_one_notice_unless_it_was_looked_at_or_turned_off`, `the_store_keeps_preview_keys_only_for_services_turned_on` |

### What is new

An album's card and its page show what others added and wrote since the person
last looked, on any of their devices. The code is
core/photos/store/src/looked.rs and app/photos/src/photos_looked.rs.

- Looked at is what was on the screen: opening an album marks what is new in
  it, for as long as the person stays, and it is new no more on any device.
- An album never opened is said to be new, with no count.
- A record for each album in the person's own storage,
  `photos/looked/<album>`, holds a short mark of each thing looked at and not
  the thing itself. Two devices' marks are joined; marks of what left the album go.
- How much is new is counted from what the device holds, when the album or
  the record changed, and kept for the list, so the list waits for nothing.

| Threat | Met by | Tested |
| --- | --- | --- |
| Looked at on one device, new on the other | the record is the account's | `what_is_new_is_new_until_it_was_looked_at_on_any_device` |
| Two devices that look at once lose each other's marks | joined | `what_two_devices_saw_apart_is_both_either_way_round` |
| A record that does not come makes everything new, and is then written over | it is an error, not an empty record | `a_record_that_does_not_come_is_not_an_empty_one`, `a_damaged_record_is_never_taken_for_an_empty_one` |

### A shared photo

A photo of a shared album or the family library opens in the viewer the
library has: zoomed to its original's pixels, its likes and comments and its
details under it, arrows through the whole album. The code is
screens/photos/sharedphoto.js and app/photos/src/photos_shared_view.rs.

- Who added it is in the bar. The details are its date, size, camera, lens and
  exposure, read from the original once they are looked at.
- Where it was taken is not shown to members. The original they download or
  save still says so if its adder's file did: it is given byte for byte.
- Save to my Photos makes a copy in the person's own library, which stays when
  the photo leaves the album. Its id is made with the library's own key from
  the album's and the photo's: saved twice, or on two devices, it is one
  photo, and a box cannot tell that it came from the album. One in
  Trash stays there, and the person is told.

| Threat | Met by | Tested |
| --- | --- | --- |
| A member is shown where a photo was taken | the device's answer has no place in it | `a_shared_photo_is_zoomed_and_saved_once_as_it_was_taken_and_says_nothing_of_where` |
| A box links a saved copy to the album | its id is made with a key no box has | the same test |
| Saved twice, two photos | the same id each time | the same test |

### Photos that go in by themselves

A member may let new photos of theirs go into the family library by
themselves: all taken from a day on, or those in albums of their own they pick.
It is off until they turn it on, and how many go in now is said before. The
code is core/photos/store/src/giving.rs and app/photos/src/photos_giving.rs.

- The choice is the member's: a record in their own storage,
  `photos/giving/<library>`, which nobody else in the family can write. It
  counts on all their devices; of two devices' choices the later counts, and
  of two at once the one that gives less.
- A device puts them in after a sync, fifty at a time, and asks for the choice
  again before each fifty. One whose view of storage is over an hour old puts
  none in: another device may have hidden one.
- Hidden photos and those in Trash never go in, and a photo hidden later is
  taken out of the family library. An edited one does not go by itself: it has
  its original's date and may be for the person alone. They can add it.
- A photo that was ever in the library does not go in by itself again, so what
  its adder or a manager took out stays out. Short marks of them are in
  `photos/given/<library>/<n>`, sixteen files for each library.
- The library's page says what goes in by itself and how many of the photos
  are the member's own, and shows those alone, to take out.
- Turned off, nothing more goes in, and what is there stays.

| Threat | Met by | Tested |
| --- | --- | --- |
| A photo goes in that its member did not choose, or a hidden one | the choice is their own; each photo is looked at again just before | `only_what_a_person_chose_goes_into_the_family_library_and_what_comes_out_stays_out`, `a_choice_lets_in_what_it_names_and_never_a_hidden_photo_or_one_in_trash` |
| One taken out comes back | marked once it was in | the first of them |
| Turned off on one device, on again by another | the later choice counts | `the_later_choice_counts_and_of_two_at_once_the_one_that_gives_nothing` |
| A record that does not read lets photos in | nothing goes in then | `a_choice_that_does_not_come_lets_nothing_in` |
| An older app drops what a newer one wrote | fields it does not know are kept | `what_a_later_version_keeps_in_a_choice_stays` |

### An edited photo in an album

A shared album takes an edited photo as a picture drawn with the edit, whole
size: a file of its own, an entry of its own. Nothing of the original is in the
album or within its members' reach. The code is core/photos/store/src/drawn.rs
and app/photos/src/photos_copies.rs.

- **One function puts it there**, whoever asks (Add photos, the editor's Save, a
  program): `photos_copies::save(device, album, copies, picture)`. `picture` gives
  each as a JPEG. All of them are in the album when it returns, or none. It says
  each one's entry, and the entries of earlier pictures of the same photo there.
- **Nothing is replaced.** The original, where it is in the album, stays, and so
  does an earlier picture, until somebody takes it out. An entry never changes:
  another edit is another entry. The same picture saved twice is one.
- Only the picture, its colour profile and when it was taken are in the file. What
  else an editor left in it (place, camera, a small picture, words, a second
  picture) is taken out.
- It is kept in its adder's storage like a photo's files, and
  `photos/drawn/<album>/<id>` says which photo it was drawn from. That record is
  the adder's alone. Taken out of the album by its adder, file and record go.
  Taken out by someone who manages the album, nobody can read it any more, and
  the file stays in the adder's storage.
- The photo in the library can go: what was drawn of it stays in the album.

| Threat | Met by | Tested |
| --- | --- | --- |
| A member with all their device holds gets the original, or what a blur or a crop took away | the entry has the drawn file's keys alone, and the boxes grant that file's bundles alone; an edited photo's own files are refused at the one way in | `a_member_gets_the_drawn_picture_and_nothing_of_the_original` |
| The file itself tells more than the picture | only what draws it is copied | `a_shared_picture_says_nothing_but_the_picture` |
| A copy saved to the library alone is seen by others | no album is written; it does not go into the family library by itself | `a_member_gets_the_drawn_picture_and_nothing_of_the_original`, `an_edited_photo_goes_into_the_family_library_by_hand_alone_and_out_when_it_is_hidden` |
| A save stops half way | files first, then the record, then all entries in one change; tried again it uses what is there | `a_save_that_stops_leaves_the_album_with_all_of_it_or_none` |
| An entry tells that two albums have one photo, or its id in the library | its id is made with a key only the account has | `the_same_picture_is_one_entry_and_two_albums_cannot_tell_it_is_one_photo` |
| An older app drops what a newer one keeps with it | fields it does not know are kept | `what_a_later_version_keeps_with_a_drawn_picture_stays_and_damage_is_an_error` |

### A large shared album

An album of 5,000 photos, 20 members and 2,000 comments shows its first
photos, with their likes and comments, in under 100 ms from what the device
holds. The code is screens/photos/squares.js.

- Only the rows near the window are in the page. Those left out are room above
  and under them, so the page is as long as with all of them.
- The device answers from its sealed copy, with no box asked; the album is read
  again from the boxes behind, and drawn again only if something changed.

| Held to | Tested |
| --- | --- |
| The window: first photos and counts within 60 ms of the answers, under 200 squares in the page, the last photo at its end, back at the photo one came from | tests/window/photos.mjs |
| The device: the album and the counts on its photos within 40 ms | `an_album_of_5000_photos_and_2000_comments_is_answered_at_once_from_this_device` |

### A person's own albums

An album has a name and its photos (`photos/a/<id>`), and beside them, in a
file of its own (`photos/ad/<id>`), a description, the chosen cover and
whether the person ordered it by hand: an app that does not know these
rewrites the album and leaves them. Both are saved through core's saves:
on the device when the change is made, with a sync running or no box in
reach, and sent later. Two devices' changes are joined: a photo either added
is in, one either took out is out. They are joined on the version the unsent
change was made on, and a description, cover or order is joined field by
field with what is stored. An album past a save's 1 MiB (about
15,000 photos) is written as other files are, and waits for a sync.

In the app (screens/photos): the plus in Albums makes one at once and opens
its page; photos are picked by click, shift-click, drag, a day's circle or a
held finger. In the timeline, selected photos go to an album from "Add to
album", and a photo dragged with the mouse can be dropped on one. An album
is ordered by date or by dragging. Delete can be undone. Sharing one from
its page moves its photos into a new shared album of the family or
organisation picked, and only then removes the person's own; its
description, cover and order do not go with it. Edited photos go in as drawn
with their edits. Where one cannot be added the person's own album stays
(tests/web/albums.test.mjs).

Download saves an album's photos, or those selected, into a folder the person
picks: each as Download saves one alone, with its edits. One whose edits
cannot be read or drawn is named as not saved, never saved without them
(`photos_an_album_is_downloaded_with_its_edits`).

Threats, each with its test:

- A change lost because storage was busy or out of reach: made, named,
  filled, ordered and deleted with the client away, then read again from a
  closed library (`photos_albums_never_wait_for_a_sync_and_reach_the_other_device`).
  While a change here waits, a photo another device adds is shown as soon as it
  arrives (`a_photo_the_other_device_adds_is_shown_while_a_change_here_waits`).
- A deleted album coming back from what storage still lists: the same test.
- An album page deleting on what it last read: the device deletes a new
  album left alone only if it is empty and untouched, and one that was shared
  only if nothing would stay behind
  (`photos_an_album_is_discarded_only_empty_and_untouched`,
  `photos_an_album_is_given_up_only_if_nothing_would_stay_behind`; the page,
  tests/web/albums.test.mjs).
- A change refused because another device's newer one is beside this
  device's unsent one: both are taken in
  (`photos_an_album_changed_on_two_devices_is_never_refused`).
- A change made here and not yet sent undone by the other device's older
  text, or a removed photo coming back
  (`a_rename_not_yet_sent_stays_when_the_other_device_adds_a_photo`,
  `a_photo_removed_and_not_yet_sent_stays_out_when_the_other_device_adds_one`,
  `a_cover_set_here_keeps_the_description_another_device_wrote_and_this_one_has_not_read`).
- A very large album left unchangeable
  (`an_album_past_what_one_save_holds_can_still_be_changed`), or an Undo lost
  to a failed write (`an_undo_that_failed_can_be_tried_again`).
- An older app rewriting an album dropping its description, cover or order
  (`an_older_app_rewriting_an_album_leaves_its_details`, core/photos/store).
- A box that does not answer holding up the library while originals are
  downloaded: the library is held only to look each one up; what was not
  saved is named, and a download can be stopped
  (`photos_a_download_holds_nothing_up_and_says_what_it_did_not_save`).
- A photo's name writing outside the folder an album is downloaded to, or
  over a file there (names come from imports and other devices): only the
  name's last part, always a new file, Windows' device names marked
  (`a_saved_original_stays_in_the_folder_and_writes_over_nothing`).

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
- A hidden photo in Trash shows in Hidden's own Trash, behind the same lock.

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
3. Import: Ente and Google Takeout; then an existing library.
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
- No copy on the device (What a device keeps): imports go from their
  source straight to the boxes and go on by themselves after a restart;
  pictures are fetched when looked at and kept within the recent cache's
  cap; Stored bundles leave storage's cache. Walk steps with targets:
  PhotosManyOpen (20,000 photos: opened from Home, from Trash and back from a
  photo, every place on the screen with its picture under 100 ms, the grid
  where it was left), PhotosFirstPaint (first paint under 100 ms), PhotosFirstPaintCold (the
  same with nothing kept, each month's tiles read from the boxes),
  PhotosImportPaint (during an import), SettingsKeepNothing.
Not yet, set against what people have in other photo apps (2026-12-26):

| Gap | Today | State |
| --- | --- | --- |
| A phone's new photos upload by themselves (Backup) | On a phone, photos are picked by hand. Only a computer watches folders. | Next |
| The same while the app is locked | A locked device can seal a save for itself but reach no box: the key it signs in with is only there while it is unlocked. | Needs a key that can only add; its design is written and agreed first |
| Free up space on the phone (Backup) | Nothing. Photos never deletes a phone's own copy. | After uploads; only for photos read back whole from storage |
| A family library (Sharing) | Shared albums only: each is made and filled by hand. | After the phone |
| Faces (Search) | Nothing. | After the family library |
| Search by what is in a picture (Search) | Nothing. | With faces |
| Search by date, place, album and camera in the window (Search, version one) | The map finds by place; there is no search field. | Not begun |
| Links for people without Commonty (Sharing) | A photo or album is shared with members only. | The shared part for every app is being built (#1672); then Photos |
| iPhone | Nothing. | Later (Open) |

## Kept on this device

"Keep on this device" is the shared piece (storage.md, Kept on this device);
Photos only says which stored files a thing is (`app/photos/src/photos_here.rs`,
`Photos::files_of`).

- What can be kept, by ids that outlive a rename: one photo (`p/<id>`), an album
  (`a/<album>`), all photos (`timeline`) and the favourites (`favourites`). What
  is added to an album or a view later comes by itself.
- A photo is its original, its two pictures for the screen and the packs its
  tiles are in. So it opens, zooms, is edited and downloads with no box, on a
  phone too. A pack brings its month's other tiles with it.
- The viewer has the button. All photos and the favourites are on Photos' own
  page. An album is kept by the device already; its button comes with the page
  of an album. A shared album is another account's to give, and not kept yet.

| Threat | Met by | Tested |
| --- | --- | --- |
| A hidden photo lies on the device, or is named in Settings | it is no file of any album or view, and cannot be kept itself; one kept before is let go of once hidden; the name kept is the day alone | `an_album_follows_and_a_hidden_photo_is_not_kept` |
| A library not read yet looks empty, and what is kept is thrown out | an error, on which nothing goes | `a_library_not_read_yet_lets_go_of_nothing` |
| A photo in Trash stays on the disk | it is no file of what is kept until it is back | `all_photos_kept_are_those_added_later_too` |

## What a device keeps

The rule (David, 2026-12-10): a device keeps no copy of data beyond small
catalogs and the capped recent cache, unless the person chooses to keep
something offline (Kept on this device, Movies' downloads). Per service, as built:

```
Photos      records (index, entries, albums, the import's list)   small
            packs, screen pictures, video openings, shared        recent cache
            albums' tiles, screens and openings
            in memory: tiles 96 MB, screens 64 MB, openings 32 MB,
            fitted pictures 64 MB, shared tiles 32 MB
Movies      records                                               small
            posters, backdrops, stills, video openings            recent cache
            downloads                                             the person's choice
            in memory: art 64 MB, openings 64 MB
Map         tiles and glyphs                                      recent cache
Games       covers fetched from Steam                             recent cache
Storage     sealed bundles until they are Stored on the boxes     no other copy
            and checked there piece by piece, then gone
WebKit      disk cache                                            cut past 100 MB
Files, Mail read through storage; nothing kept beside it          none
Git         mirrors of the person's own repositories opened here  not capped yet
```

The recent cache is one budget, "Keep recently viewed" (200 MB by default,
0 allowed), shared by Photos, Movies, the map and Games' covers. Storage's cache keeps a
bundle only until every piece of it is on a box that holds it now
(`Cached::stored_safely`); the uploader lets it go then, and a one-time
pass does the same for bundles stored before. A bundle not
Stored is never let go.

Git's mirrors are the one gap: whether a mirror can be let go safely
(nothing in it not yet in storage) is David's question.
