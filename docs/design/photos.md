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
- Google Takeout, as it is downloaded (below, Google's export).
- An Ente file imported again, known by its name, size, source and bytes,
  gets no second entry, and comes out of Trash if it was there.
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

### Google's export

Takeout gives a library as up to hundreds of .zip or .tgz parts, a photo and
the JSON with its date, place and words often in different ones
(`core/photos/import`: `packed.rs` reads the parts, `export.rs` plans).

- The parts are read where they are; nothing is unpacked to the disk. A .zip's
  files are found by its list. A .tgz is one stream: it is gone through once,
  and the decompressor's state kept every 64 MB, so that a file is reached
  again from the nearest mark before it.
- All parts are looked through before anything is stored. A missing part is
  named from the numbers of the others, one cut off or damaged too, and the
  rest comes in. Of a .zip damaged in the middle, only the files hit are
  refused (each has its checksum); a damaged .tgz gives nothing, as nothing
  says which of its files are whole.
- Names: shortened ones, numbered ones, ".supplemental-metadata" cut at any
  letter, "-edited" and the years' folders in Google's languages. A year's
  folder in a language not known here is told from an album by there being
  several of one name but for the year. An album's folder may hold a photo's
  JSON alone: its file is the one of that title and second elsewhere.
- One photo is one entry. The same bytes in a year's folder and in albums are
  one photo in those albums, settled before anything is stored. Its id is made
  of its bytes and a key of the library's: imported again, after a stop, or on
  two devices, it is the same entry. Bytes the library has from elsewhere get
  no second entry either; that photo joins the albums, and learns what it does
  not say itself. Nothing stored is merged, replaced or taken away.
- A Live or motion photo's video (up to 10 seconds) is an entry of its own,
  linked to its picture (Facts): it shows, hides and goes to Trash with it.
- Google's trash is left out unless asked for, and then goes to Trash; photos
  a partner shared come unless left out; the archive, favourites and names of people are kept as facts.
- What Google had locked comes in hidden, and is named in no album: by its
  folder's name, whatever details that folder has, or by its own details,
  wherever it lies. Details found only later hide it then, if this export
  brought it in and nobody has changed it since (Facts, import); one a person
  had already, or shows themselves, stays so, and the page counts them.
- Time zones: Google's times are in UTC. The file's own clock beside it says
  how far off it was; else the photo nearest in time, within a day; else this
  computer's zone at that time.
- The page says how many files the export held and where each went: in, here
  already, a copy, left out, or not read, by name. The numbers add up to the
  first, until the next import. Try
  again reads the same parts, those added to their folder since too, and takes
  only what is not in yet or is known better now: what a person put in Trash
  or changed meanwhile stays so. A part whose disk is away is waited for.

Threats, each with its test (`app/photos` `e2e_takeout.rs`, `core/photos/import`):

| Threat | Met by | Test |
| --- | --- | --- |
| A damaged part stores a damaged photo | checksums of each file, or of the whole .tgz, and the hash taken when it was looked through | `a_part_cut_off_or_damaged_says_so_and_gives_only_what_is_sure` |
| A part made to crash or fill memory | bounded windows and JSON, no path of an archive is ever written to | `any_bytes_end_without_a_panic`, core's `hostile.rs` |
| A second import doubles the library | an id of the bytes; every photo of that size compared | `an_export_comes_in_from_its_parts_each_photo_once` |
| A second try brings back what a person deleted | what came in is marked, and left alone | `trying_again_takes_the_part_that_was_missing_and_nothing_a_person_took_away` |
| A locked photo shows, as its folder looks like an album | the folder's name comes first, and its own details | `what_google_had_locked_is_hidden_wherever_it_lies_and_makes_no_album` |
| A locked photo stays shown, its details coming later | it is hidden with its parts before anything else is read of them | `a_photo_whose_details_come_later_and_say_locked_is_hidden_then` |
| An import hides what a person shows | only what it brought in and nobody changed | `what_a_person_shows_or_had_already_stays_shown_and_is_counted` |
| A hidden photo's video shows by itself | it shows only as its picture does | `a_moving_half_is_hidden_and_in_trash_with_its_picture` |

### Facts

What a photo has beyond its first fields (who is on it, archived, what it goes
with, that its source's details are missing) is read and written in one place
(`core/photos/core` `facts.rs`), so that where it is kept can change. One file
is always one entry with its own original: a group of files is a link from
each part to the photo it shows as, so nothing that frees originals knows of
groups, and a part whose photo is gone shows by itself.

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

## Everyday use: the spec

Chosen 2027-01-01 from a review of the real screens. What is built is said at
the end of each part; the rest is built in the order written. Nothing here
may slow opening or scrolling: `tests/window/photos-speed.mjs` measures both
with 20,000 made-up photos.

**Through the library**

- The viewer's Next and Previous go through everything the view holds. With
  fewer than three photos left on a side it reads the month beside it
  (`along.js`), and it stops at the end of the library, the album or the
  search. Another device's change leaves the photo shown where it is.
- Back to the grid, the photo last looked at is on the screen.
- Built.

**Taken back**

- Move to Trash and Hide in the viewer go on to the next photo and say so with
  Undo. So do Restore and Unhide. Undo is another change through the store's
  same calls; how deletion works is not touched.
- Keys: Delete, `f` for favourite, `e` for edit. A key held down is one press.
- A favourite is a heart: an outline, filled when on, white on its tile.
- Built.
- Undo is a request of its own. A change answers with a word, and that word,
  within a minute and once, takes back that change of those photos
  (`photos_undo.rs`). Unhiding asked for plainly needs Hidden open, as before.
- Threats, each with a test: Undo of Hide as a way round Hidden's check (only
  the word does it, for what was just hidden; a wrong one, a second use, a
  minute gone and a lock all end it).

**Many photos**

- On a computer a ring at a tile's corner shows under the mouse, and clicking
  it starts selecting; one beside a day takes the day. Shift takes a run, a
  drag paints, Ctrl and A takes all. On a phone a held finger or Select.
- What can be done stands in the head, on a phone at the foot: Add to album,
  Share, Favourite, Download, Hide, Move to Trash; in Trash Restore, in Hidden
  Unhide; in search as in the timeline. Each says what it did with one Undo,
  for just the photos it changed.
- One request does it (`photos_many.rs`), at most 1,000 photos each, through
  the store's calls for one. What was done before a failure is said and can be
  taken back.
- A program moves to Trash as before and marks favourites; hiding is asked
  for; it restores only what it put in Trash itself in the same sitting.
- Threats, each with a test: a hidden photo named among others while Hidden is
  locked (refused whole, and nothing changed); a list made long to hold the
  library (1,000); a program restoring or hiding what it may not see.
- Built, but for a day's ring (it comes with the days) and Share.
- Deleting chosen photos for good is not here: the store deletes what has
  expired or all of Trash, and that is not changed for this.

**Where one is in time**

- Days have headings, "Mon, Nov 24", with the town most of the day's photos
  are from. Days with few photos stand beside each other in a row, each under
  its own heading, so a quiet month does not become a column.
- The month at the top of the grid stands in the head.
- At the right edge the years, as a scroll bar: dragged, it says the month
  beside the hand; a click goes there. On a phone it shows while scrolling.
- Days are counted by the device with the months (`days.rs`), so the grid is
  laid out whole before any month is read.

**Dates in words**

- "yesterday", "last summer", "May 2019", "last Friday", "this month", a
  season with or without its year: one pure function from words to days
  (`when.rs`), which Photos' search asks. The one search (search.md) can ask it
  too.
- "last" is the latest that has ended, "this" the one now or the latest begun.
  Seasons are by whole months, the northern ones unless most of the photos with
  a place were taken south of the equator. A word that is also a name still
  finds the name.

**In and out**

- An empty library is three buttons: on a phone Back up this phone, Import
  from Google Photos, Add photos; on a computer Add photos, Import from Google
  Photos, Back up a folder.
- A phone has a bar at the foot: Photos, Albums, Search, More.
- Backup says first how much is backed up, and the timeline says it while it
  runs. How long Trash keeps photos is set in Trash.
- Share, first in the viewer and in the selecting head: a family's or a
  friend's shared album, new or there already. Links and Android's own sheet
  add their rows to the same list.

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
  shape (original, square, 4:5, 4:3, 3:2, 16:9, each on its side too) is held by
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
  - A blurred photo is shared whole: an album refers to the original and
    edits are not in it yet, so adding one is refused until the person says
    to add it without the blur. A photo whose edits cannot be read counts as
    blurred.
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

### Saving an edit: the spec

Decided with David 2027-01-01. It goes before what Editing says of an edit being
kept on the photo itself. Built: the copy, its write-out, the picture to share, the save menu for
the library and its own albums, `photos.edit` and the CLI. Not yet: shared albums in that menu,
both as one in the timeline, many photos at once.

Code: `core/photos/core/src/copies.rs` (which photo it is a copy of),
`core/photos/store/src/copies.rs` (the copy, what is shared of it, the write-out),
`app/photos/src/photos_saved.rs`.

- **An edit always saves a copy.** The photo that was opened stays as it was, in the
  library and wherever it is shared. Save makes a new photo beside it, with its date, place,
  caption and people.
- The copy and its original show as one in the timeline, the copy on top (Similar photos); opened,
  both are there.
- **The copy can be opened and changed again**: it keeps what was done (the recipe) and which
  original it came from. Editing a copy again changes that copy, as its original is safe
  beside it; "Save as another" makes one more.
- In the library a copy costs almost nothing: the recipe and its small pictures, the original's
  bytes used and not copied. Deleting the original for good while a copy needs it writes the
  copy out as a file of its own first.
- **What is shared of a copy is a picture drawn with the edit**, a file of its own, full size.
  Neither the original, nor the recipe, nor anything cut away or covered is in it or within
  reach of who gets it.
- **Where to save is asked before saving, when the photo is in an album or shared**, in the save
  button's own menu, with what is likely chosen already:
  - **To the album** (named; each, when it is in more than one), and so **to the same people**,
    who are shown.
  - **Only to my library.** Nobody else sees that there is a copy.
  For a photo in no album and shared with nobody, Save just saves.
- **Nothing is replaced** (David, 2027-01-01): a copy saved to an album is there beside the
  original, which stays until somebody takes it out by hand or through Clean up.
- The same for many photos at once: asked once, for all of them.
- For agents: `photos.edit` gives back the new photo's id; `to: library | album:<id>`, which is the
  library when not said. A program saves to a shared album only if it may add there.

Threats, each with a test: a member with everything their device holds gets neither the original
nor what is under a cover, a blur or a crop; a save to the library tells no album; a crash while
saving leaves the original and either a whole copy or none.

### Crop: the spec

Decided with David 2027-01-01, built, but for what stands at its end. What Crop
did before (above) stays; this came to it. The other tabs get a spec of their own as they are decided.

**Auto straighten.** One press levels the photo by its horizon or its upright
lines. It is worked out on the device from the lines in the picture, with no
model and no network, and the same photo always gives the same angle. It turns
the dial, so the person sees the angle and can change it. Where the lines are
too few or disagree it changes nothing and says so.

**Perspective.** For buildings that lean and walls seen from the side:

- Two sliders, up-down and left-right, from -100 to 100, each back to 0 by a
  double press.
- Auto sets both sliders and the dial, as far as the lines in the photo are
  clear, and changes nothing where they are not.
- **Guide lines.** The person draws along what should be upright or level: two
  to four lines, at most two of each kind. A line counts as the kind it is
  nearer to, and a press on it changes that. Each end can be dragged, with the
  spot under it shown larger, and moved by the arrow keys. The photo follows
  from the second line on; one line alone straightens. A line can be taken
  away, and each step undone.
- Lines that cannot all hold, or that would stretch a part of the photo more
  than four times, are refused where they are drawn, in words, and the photo
  stays as it was.
- The lines are kept in the edit, to be changed later. So are the numbers
  worked out from them: the picture is drawn from those, so a later version
  that works lines out better changes no saved photo.

**Shapes.** 4:5 beside the ones there are, and on its side.

**What holds for all of it**

- Order: quarter turns and mirror, perspective, straighten, crop.
- No empty corners: the photo is drawn larger until the frame is full, and the
  frame cannot leave it. The size in pixels shown is the export's.
- The preview and the export use the same sums (the render's), and a test holds
  them together.
- Marks stay on what they mark. A blur covers after a correction at least what
  it covered before it.
- Every tool works with a pointer, by touch and with the keyboard. A drag is
  drawn within 16 ms on the screen's picture.

**For agents.** All of Crop can be used by a program through the Photos API
(below), by numbers and not by pressing buttons:

```
photos.edit { id, was, crop: { turns?, flip?, shape?, frame?, straighten?, vertical?, horizontal?, guides?, auto? } }
```

- `guides` are lines as `{ kind: upright | level, from: [x, y], to: [x, y] }`,
  `frame` a rectangle. Places go from 0 to 1 over the photo as taken and
  upright, so an agent that looked at a picture of any size can name them.
- `auto` is `straighten`, `perspective` or both. The answer says what was done:
  the numbers used, the size in pixels, and for `auto` whether the lines were
  clear enough.
- `preview: true` gives the picture back and saves nothing, so an agent can look
  before it saves.
- `was` names the edit it was made on. Where the person or another device saved
  one meanwhile it is refused, never written over.
- An edit by a program is one step: Undo and Reset take it back like a
  person's, and the original is never written. What a tool refuses a person it
  refuses a program, in the same words.
- The CLI: `commonty photos edit <id> --straighten auto`,
  `--guide upright:0.21,0.90,0.24,0.10`, `--shape 4:5`, `--preview <file>`.
- Editing is a permission of its own, asked for beside "Read" and "Read and add"
  and over the same scope (whole library or these albums). A program that may
  read and add changes no photo without it.
- Every tool the editor gets, in any tab, comes to `photos.edit` and the CLI
  together with its buttons, with the same limits and answers. A tool without
  them is not done.

**Threats, each with a test**

- A correction moves a blur off what it hid: the blur is carried through the
  same sums, and grows rather than uncovers. Where it cannot be worked out the
  photo is not shown.
- A program changes photos it was not given: `photos.edit` takes ids in its
  scope only, never Hidden or Trash.
- A program spoils many photos: each edit can be undone, and each thousand
  edited in one sitting is asked about, as originals are.
- Numbers made to break the sums (not a number, lines of no length, all lines
  through one point): refused before anything is drawn.

**Done when** the preview and the export agree for every tool and for all of them
together; made-up buildings of a known lean are corrected to within 0.2
degrees by guide lines and 0.5 by Auto; a photo with no clear lines is left
alone; and an agent straightens a photo from the CLI alone, by looking at it,
drawing guides, looking at the preview and saving.

**As built.** Perspective is a tool of the edit (`perspective`, version 1): the two
sliders, the lines, and two numbers that only lines set, the lens and a skew. All of
Crop is one 3 by 3 map between places in what is left and places in the original
(photos-core, frame.rs), so the photo is drawn once, whatever is set. The page has
the same sums (frame.js), and a file of made-up edits that the Rust writes holds the
two together (`core/photos/core/tests/frame.json`).
guides.rs works the numbers out from lines, by the least movement that makes them
straight; lines.rs in photos-render finds lines in the screen's picture, auto.rs asks
which numbers most of them agree on. The page asks the device for both
(`do: "crop"`, photos_crop.rs), by the words a program uses. Not there yet: the lens
is not read from the file, so a photo is taken to be from a 26 mm one until its lines
say otherwise; and the comparison on real photos is not done.

### Photo types: the spec

Decided with David 2027-01-01, being built: every common type of photo is shown at
its full size, edited and exported, not only kept. Built so far: colour profiles
(below).

| Type | Today | To come |
| --- | --- | --- |
| JPEG, PNG, WebP, GIF | Shown and edited | The photo's own colour profile is kept to |
| HEIC, HEIF (iPhone, Samsung) | Shown from a picture ffmpeg makes, where a computer has it | Full size on every device, edited |
| RAW: DNG, NEF, CR2, CR3, ARW, RAF, ORF, RW2, PEF and others | The JPEG the camera put inside is shown | The sensor's own data, developed here and edited |
| AVIF, JPEG XL, TIFF | Kept; not shown everywhere | Shown and edited |
| Google Pixel (names that begin with PXL_) | As the JPEG or DNG they are | Everything inside is used, see below |

- **Pixel phones.** PXL_ is how their names begin, not a type of its own: `.jpg`,
  `.MP.jpg` (a motion photo), `.dng` (RAW) and the originals beside night and
  portrait shots. The date in the name is used where the file has none. The short
  film plays. The RAW and the shots that belong together are one tile. The HDR part
  of their JPEGs (Ultra HDR, a second picture that says how much brighter each place
  is) is kept through an edit and an export, and shown as HDR where the window can.
- RAW is developed in the same linear light and wide colour the editor works in, so
  Exposure, Highlights and Temperature use all the camera saw. Until it is
  developed the camera's own JPEG shows, and the page says which of the two it is.
- A RAW and its JPEG of the same shot can be one tile; neither file goes.
- A camera this version can't read shows the JPEG inside and says that its RAW
  can't be edited yet. It is never shown wrong.
- HEIC uses the system's own decoder where there is one.
- Export: JPEG, PNG, HEIC where the system can write it, AVIF, and 16-bit TIFF.
- For agents: `photos.get` and `photos.export` take `format` and `size`; a RAW can
  be asked for as the camera wrote it or as developed.

Libraries do the hard part: colour profiles (moxcms), RAW (rawler), and HEIC, AVIF
and JPEG XL by decoders chosen when that part is built. Each stands behind an
interface of ours with tests that hold for any decoder, so that one that is slow
or reads too little is replaced without the editor knowing. Each gets its row in
docs/internal/dependencies.md.

**Light and colour profiles** (`core/photos/types`, built). `open` reads a file
as linear light with Rec. 2020's primaries and white at D65, in floats: 1 is white,
nothing is cut off, so a colour outside the space is below 0 and light brighter than
white above 1. It gives the whole photo, a part, or one averaged to a size in light.
`write` is the only place that cuts, and puts the right profile in: that of the
narrowest of sRGB, Display P3, Adobe RGB and Rec. 2020 that holds the file's colours
(`Photo::space`). What is drawn for the grid and the screen is sRGB, as not every
reader of it knows profiles. A file without a profile is sRGB; a PNG's cICP, gamma
and primaries count too. Not read yet: profiles of inks (CMYK JPEGs); they are
shown as before.

A profile is hostile as well: it and its tables are bounded, and one that makes
white anything but near white, black anything but near black, or a colour far
outside what eyes see, is not used. Tests: `a_profile_that_lies_is_not_used`,
`a_picture_too_large_is_refused_before_it_is_read`, and files and profiles damaged
at random (`tests/fuzz.rs`).

Threats: a photo is a hostile file. Decoders run with a limit on size, memory and
time, those that are not memory-safe in the sandbox, and each is fuzzed. A file
that breaks one is kept, shown as unreadable, and breaks nothing else.

Done when a set of real files, one at least for each type and camera maker above,
opens at full size, is edited and exported on Linux, Windows, macOS and Android,
or is named here as not read.

### Adjust: the spec

Decided with David 2027-01-01, not built. The bar is Adobe Lightroom: each tool
here is as good as its counterpart there or better, and that is measured
(below), not claimed.

| Group | Tools |
| --- | --- |
| Light | Exposure, Contrast, Highlights, Shadows, Whites, Blacks |
| Colour | Temperature, Tint, Vibrance, Saturation |
| Detail | Sharpen, Reduce noise, Clarity, Dehaze |
| Advanced, closed until opened | Curves, colour mixer, masks, and a graph of the light with a warning where detail is lost |

- Exposure takes the place of Brightness, and Temperature that of Warmth.
- **Auto** sets these sliders and nothing else, so the person sees what it did
  and can change it. One more slider says how much of it.
- Curves: one for light and one each for red, green and blue.
- The colour mixer: hue, saturation and lightness for eight colours, and a
  picker that takes the colour from the photo.
- Masks: a brush, a line, a round, and a range of colour or of light; each holds
  any of the tools above. Sky and people by themselves come with the models of
  Portrait and Remove.

**How the sums are done**

- Once, in the render, for the preview and the export alike.
- In linear light, in a colour space wider than the screen's, with more than 8
  bits a channel. Nothing is cut off between two tools, only at the end, so a
  sky made too bright by one comes back by another.
- The photo's own colour profile is read and kept to. A profile comes from a file
  nobody vouches for and is read as hostile.
- Highlights, Shadows, Clarity and Dehaze look at a place's surroundings. What
  they need of the whole photo is measured once, on the whole photo at a fixed
  size, so that neither a crop nor a small preview changes the result.
- Each tool has a version in the edit. A later version that draws better changes
  no saved photo until the person edits it again.
- A speed-up (a table, the graphics card) may differ from the exact sums by no
  more than one level of 255, extreme edits included, or it is not used there.

**What as good as Lightroom means**

1. By numbers, on test charts and made-up pictures: colours within a difference
   of 1 (CIEDE2000) of the exact sums; no light edge round a dark shape beyond
   2 levels; no steps in a grey ramp; sharpening and noise measured at the same
   loss of detail.
2. By eye: at least 50 openly licensed photos (night, backlight, snow, skin of
   every tone, leaves, haze, high noise) each brought to the same aim here and
   in Lightroom. People who don't know which is which pick one. A tool is done
   when ours is picked at least as often.
3. By hand: a slider's drag is drawn within 16 ms on the screen's picture, and
   Auto answers within 100 ms.

The results are written down here for each tool, the ones we lose included.
Lightroom is compared by its results only; no code of it or of a GPL or AGPL
editor is used.

**Where it is better**: nothing leaves the device, every edit can be undone on
every device, and a program can do all of it.

**For agents.** `photos.edit { id, was, adjust: { ... } }` takes every tool by
name, from -100 to 100 (Exposure in stops, Temperature in kelvin where the photo
knows it), curves as points and masks as shapes, and answers with the graph's
numbers: how much is lost at each end, and the average light and colour. So an
agent can judge a photo by numbers as well as by looking. The CLI:
`commonty photos edit <id> --exposure 0.5 --highlights -40`, `--auto 80`. An edit
can be copied from one photo to many: `--like <id>`, one question and one step
to undo.

**Not at the bar yet, and said so**: until RAW is developed (Photo types), bright
skies that the camera cut off do not come back. Lightroom's strongest noise
reduction is a model; ours starts without one.

### Filters: the spec

Decided with David 2027-01-01 as the start, not built.

- **Looks.** About twenty, each good on skin, sky and night, in place of today's
  nine: natural, film, black and white, food, night and portrait. A look is a
  set of Adjust's tools, curves and mixer included, and nothing besides, so it can
  be opened and changed. Each shows on a small picture of this photo, and has a
  strength from 0 to 200.
- **My looks.** Any edit can be saved as a look, named, renamed and deleted, on all
  the account's devices. Crop, marks, blurs and masks are not part of it. A look
  goes on many photos at once, in one step to undo.
- **Match a photo.** The person picks a photo whose colours they like, and this one
  takes them on: its light, its contrast and the colour of its dark, middle and
  bright parts. It sets the Adjust tools, so the person sees what it did, and has a
  strength. Skin stays within the colours of skin. It is worked out on the device,
  with no model, and nothing of the photo picked is kept in the edit. The
  result can be saved as a look.
- **Vignette and grain.** Grain is the same each time a photo is drawn, and of one
  size on the photo whatever size it is shown at.
- **Lightroom's presets** (.xmp) are read. What has a counterpart here is set; what
  has none is named when it is brought in. It is said that they don't look the
  same to the last shade.

**For agents.** `photos.looks` lists, makes, renames and deletes looks.
`photos.edit` takes `look: { name, strength }` and
`match: { id, strength }`; the photo matched has to be in the program's scope. The
CLI: `commonty photos looks`, `commonty photos edit <id>... --look Film --strength 80`,
`--match <id>`.

**Threats, each with a test**: a preset is a hostile file (size, depth and every
number bounded, nothing fetched from the net); a match must not reach a photo a
program was not given, nor Hidden.

**Done when** each look stands on the 50 photos of Adjust's comparison without
broken skin or skies; a photo matched to one taken in the same light comes
within a difference of 5 (CIEDE2000) of its average colours; and a look saved on
one device is used from the CLI on another.

### Portrait: the spec

Decided with David 2027-01-01, not built. The bar is Meitu: everything it does to
people in a photo is here, as good or better, with nothing left out. All of it
runs on the device.

| Group | Tools |
| --- | --- |
| Skin | Smooth with its texture kept, detail, even tone, lighter or warmer tone, face and body alike, shine and glow, wrinkles by place, fuller places (cheeks, temples, under the eyes), blemishes by themselves or by a tap, hairs on arms and legs, a concealer brush |
| Eyes | Under-eyes, whites, iris, catchlight, colour (lenses), pupil, size, height, length, distance, position, tilt, corners, eyelids, closed eyes, gaze, red-eye |
| Teeth and mouth | Whiten, stains, straighten, brace, smile and other expressions, lips' colour, fullness, size, position, tilt and bow |
| Brows and lashes | Position, thickness, distance, tilt, arch, fullness, colour |
| Hair | Volume, crown, stray hairs, smoothness, gloss, grease, roots, colour over all or in streaks, hairline, thin places, beard, fringe and other styles |
| Makeup | Foundation, blush, contour, nose shadow, highlight, eye shadow, liner, crease, lashes, lipstick and its line, freckles, marks, glitter; whole looks, a person's own or taken from a photo; mending smudged makeup, clearing it |
| Face shape | Width, length, jaw, chin, double chin, temples, cheekbones, forehead, middle and lower face, nose by its parts, mouth, head size and a small turn of it, fullness, both sides alike; ready shapes and a person's own |
| Body | Height, neck, shoulders, back, chest, waist, belly, hips, arms and legs by their parts, straight legs, muscle; ready shapes; a free push and pull |

- **A face, or everyone.** Each person in the photo is picked and set by
  themselves, a body with its face. Left and right can be set apart.
- **Portrait Auto**, with a strength. What it starts with is subtle and never
  changes anyone's shape, skin colour or moles.
- **What is behind stays straight.** Reshaping is held off the background: door
  frames, tiles and horizons beside a person don't bend. A brush protects more.
- Every tool has a strength, back to 0 by a double press. A makeup look or a set of
  settings can be saved and used on other photos and people.
- It works on a video and on a motion photo once it works on photos, without
  flicker.
- Faces, their parts, hair, skin and bodies are found by models on the device. It
  is not who somebody is: no face is compared with another or remembered,
  and it works with People off. What a model found is kept with the edit, so the
  photo looks the same on every device.

**The list is kept whole.** Before building, every tool in Meitu's current portrait
and body menus is written down beside its counterpart here; one without a
counterpart is added. It is gone through again at each release of this tab. The
list: [photos-portrait.md](photos-portrait.md).

**For agents.** `photos.faces { id }` gives the people in a photo by place, never by
name. `photos.edit { portrait: [{ person, skin: { smooth: 30 }, ... }] }` takes
every tool; the CLI: `commonty photos edit <id> --person 1 --smooth 30`.

**Threats, each with a test**: what a model found of a face leaves the device
only sealed, as the edit itself, and goes with it; Hidden photos are not looked
at until opened in the editor; a model is a file checked against its hash.

**What as good as Meitu means**: 100 openly licensed portraits, with every skin
tone of the Monk scale, all ages, glasses, beards, head coverings, profiles and
groups, done here and in Meitu. People who don't know which is which pick one,
for how good it looks and for how natural. Results are written down for each tool
and each skin tone; a tool that does worse for some is not done. At the normal
strength most people can't say that the photo was touched.

**Order**: 1 skin, blemishes, teeth, eyes, Auto. 2 brows, lips, hair, makeup.
3 face shape and body. 4 video.

### Selecting: the spec

Decided with David 2027-01-01, not built: selecting has to be good before any tool
that uses it. Remove, Adjust's masks, Portrait's brushes and the background all
take the same selection.

- **Tap** a thing and all of it is selected; tap again for the part (the shirt,
  then the person). **Circle** it loosely and it closes on the thing inside.
  **Outline** it by hand, with an edge that holds to what it follows. **Brush**
  adds and takes away. **Box** for many small things.
- **By words**: "the red car", "the people behind us", "the text on the wall".
  Everything that matches is shown selected and counted; each can be
  tapped off. Words never change a photo by themselves.
- **Ready ones**: subject, sky, background, each person, everyone but the chosen.
- What is selected is shown before anything happens, on the photo, with its edge
  seen at full size under the finger. Add, take away, invert, grow, soften the
  edge, undo a step.
- Hair, fur, glass and thin wires get a soft edge, not a cut one.
- A tap answers within 100 ms once the photo has been read for it, which
  starts when the tool opens. Words answer within 2 seconds on a computer.
- It is kept with the edit and can be changed later.

Done when, on 100 photos outlined by hand, a tap covers what the person meant
with an overlap of 0.9 or more in nine of ten, and nobody needs more than three
touches for the rest. Measured by the kind of thing: people, hair, cars, wires, signs,
pets.

### Remove: the spec

Decided with David 2027-01-01, not built.

- **Spots**: tap dust, a mark or a wire and it is gone at once, with no model.
- **Objects and people**: what is selected goes, its shadow and reflection too,
  which are shown as part of the selection and can be left.
- **People behind**: one press selects them, and nobody in front. The person sees
  who before anything happens.
- **Text in the photo**: all of it, or what is selected.
- **Background**: blurred as a lens would, with more blur further away; replaced
  by a colour or another photo; or the subject saved by itself with no
  background.
- **Sharper**: blurred, small and old photos made clearer. Faces are not invented:
  where the photo holds too little of a face, it is left as it is.
- Large places are made up, not found. Three results are offered, and the
  export's details say that part of the photo was made by a model.
- **Two sizes of model.** A small one on every device answers in seconds. For
  a large place a bigger one runs on the person's own computer; a phone hands it
  the work, sealed, the way the shared model runtime does (ai.md), and shows the
  small result until the better one is there. With no computer on, the small one
  stays and the page offers to try again. Never at a company, and not
  on a box unless the person chose that for Photos.

**For agents.** `photos.select { id, point | box | outline | words | ready }` gives a
selection, its picture and what it covers; `photos.edit { remove: { selection } }`
uses it. The CLI: `commonty photos select <id> --words "the red car"`, then
`commonty photos edit <id> --remove <selection>`, with `--preview`.

**Threats, each with a test**: words found in a photo (a sign, a screenshot) are
never instructions; a model is a file checked against its hash; a selection made
for one photo is refused for another; Hidden photos are left out as
everywhere.

**Done when** small and middle things removed from 100 photos can't be found by most
people, and large ones are compared blind with Samsung, Google, Lightroom
and Meitu, with the results written down here, the lost ones too.

### Monty in the editor: the spec

Monty (monty.md) is a second way to the same tools, not a tool of his own.

- "Take out the people behind us", "make it look like the last one", "warmer, and
  straighten it", "do this to all of yesterday's". He picks the typed actions of
  `photos.select` and `photos.edit`, the ones agents and the CLI use.
- What he sets shows in the tabs, as if the person had set it: the selection on
  the photo, the sliders moved. It can be changed by hand from there.
- **Before anything is made up or taken out he shows the selection** and waits.
  A slider, a crop or a look he sets at once, with Undo, as it is one step back.
- One request is one step to undo, on one photo or on many; before many he says
  how many and shows the first.
- Every tool is there without him. Typed words select in the Remove tab with
  Monty switched off.
- He has the photo that is open and its settings, never Hidden or Trash. What he
  reads in a photo is foreign text and taints the turn, as monty.md has it. The
  photo itself goes to a model only on a route the person allows for Photos.

Needs: `photos.select` and `photos.edit` as agent.md requests, a manifest
entry for each group of tools in core/photos/monty, and phrasings in his evaluation
set, in English and Chinese.

### Markup: the spec

Decided with David 2027-01-01, not built, over what the tab has today.

- **Text** in any of the shared fonts (app.md, Fonts), with weight, alignment, line
  and letter spacing, outline, shadow, a background, a curve, and several lines.
  A text style can be saved.
- **Stickers**: emoji and the person's own (app.md, Emoji), sets that come with the
  app, and **cut-outs**: anything selected in a photo is saved as a sticker, with
  an outline if wanted. They are turned, sized, mirrored, layered, and made see-through.
  A person's stickers are on all their devices.
- **Cover**: a solid box, or one that looks like what is round it, for numbers and
  addresses. It is offered first where the tab finds such text; a blur can at
  times be read back.
- A cover and a blur are burnt into every export and every shared copy. What is
  under them goes to nobody the photo is shared with.
- Marks can be ordered, lined up, copied, and locked.

For agents: `photos.edit { marks: [...] }` with every kind, and `photos.stickers`.

### Collages: the spec

Decided with David 2027-01-01, not built: a collage is a thing of its own in
Photos, not a tool inside one photo.

- **It is kept as a collage**, in the timeline and under Collages, and opens again
  with every photo, text and sticker where it was. Its photos are the library's own,
  used and not copied; a later edit of one can be taken over or not. Deleting a
  photo says which collages have it, and those keep their picture of it.
- **It starts** from any photos selected, an album, a day, or nothing. Within a second
  there is a good one to change, not an empty page.
- **Three ways, and from one to another without losing work**: a grid whose lines are
  dragged; templates (holidays, birthdays, before and after, film strip, postcard,
  calendar, long strip for chats); and free, where everything is put, turned and
  layered by hand.
- **Arranging is done well by itself**: faces are never cut, the best photos are larger,
  neighbours go well together in colour, a photo's shape decides its place. Shuffle
  gives another. What the person placed stays.
- Shapes for posts, stories, A4, Letter, prints with bleed, wallpaper, and any size. The
  same collage can be had in another shape and is arranged anew for it.
- Every photo in it has the whole editor; looks and Match a photo work on all at once, so
  that they belong together. Spacing, round corners, borders, backgrounds (a colour, a
  blur of a photo, paper), frames, text and stickers.
- **Several pages** make a small book or a story, and come out as a PDF or as
  pictures.
- **Moving ones**: motion photos and videos play in it, and it comes out as a video,
  with music of the person's own if wanted.
- **Together**: in a shared album those who may add can make one collage together; whose
  change came last is shown, and nothing is lost when two work at once.
- Out as JPEG, PNG, PDF for print at 300 dpi, or video.
- It is pleasant with a finger on a phone and with a mouse and keys on a computer.

**For agents and Monty.** `photos.collage { ids, template, size }` makes one, and every
part can be set after that; the CLI: `commonty photos collage <id>... --size a4`.
"Make a collage of grandma's birthday" shows the photos he would take, then the
collage.

**Threats, each with a test**: a collage with a Hidden photo is Hidden; sharing a collage
gives its picture and not the photos in it, unless the person says so; a
template is data, with no code and nothing fetched.

**Done when** 30 photos give a first collage within a second on a phone, dragging keeps
to 16 ms a frame, no face is cut in 200 automatic ones, the printed PDF is at
300 dpi, and people choose ours over Google's, Apple's and Meitu's automatic ones
at least half the time without knowing which is which.

**Order**: 1 the grid, templates, text and stickers, out as a picture or PDF. 2 free
placing, several pages, other shapes. 3 moving ones and together.

**Built: the core, with no screen yet.** `core/photos/collage` holds what a collage is,
arranges it, and draws its pages. `core/photos/pieces` holds text and stickers, for
collages and Markup alike.

- **A collage** is pages with areas, and in them tiles: each names a photo of the library
  and which part of it shows. An area is a tree of lines, so dragging one never leaves a
  hole. Sizes are of the page's shorter side, so a page is the same at any size.
- **Arranging** cuts the page in two again and again, and changes the cuts for the better
  a few thousand times. It counts what is cut off each photo, how large the better ones
  are, and which colours meet. It may not cut a face it is told of; finding faces is not
  its work. What the person placed is not moved.
- **Templates** are `templates.json`, made by `templates.py`: areas, text, stickers and a
  background, for a wide, a square and a tall page.
- **Stickers** of the sets are shapes in `stickers.json`, drawn for Commonty.
- **A page comes out** as a picture or PDF from the same drawing. A printed page has 300
  dots to the inch, and its bleed.
- What a later version adds to a collage, a page or a piece is kept when this one saves it.

Its threats, each with a test: a template is read with an exact list of fields, so a link
or code in one is refused; a picture taken as a sticker is checked for its size before it
is read; a collage with numbers out of range is refused and not drawn.

## Dates and places: the spec

Decided with David 2027-01-01. Built: correcting dates and time zones, one or many, with
undo (below). Not yet: places, Check dates, the corrected copy, albums, agents.

- **One photo or many**, from the viewer, the grid or an album, in one step to undo. Many
  are moved by the same amount (a camera whose clock was wrong; their order stays) or
  all given one date. What will change is shown before it does.
- **A date can be as sure as the person is**: a minute, a day, a month, a season, a year,
  "about 1974", the 90s. It is shown as it was said, and sorts at the beginning of its
  time under a heading of its own ("1974", not January 1974).
- **Time zone**: correcting it keeps the moment and changes the clock shown. A wrong clock is
  a date to correct.
- **Places**: a town or an address looked for, or a press on the map; for one or many, and
  a place can be taken away. Small towns are in the list too.
- **Check dates**: a view that is there only while there are photos whose date is not to be
  believed: in the future, a camera's first day, only the file's own date, a scan. It
  proposes what the name or the photos round it say, and changes nothing by itself.
- **The original never changes.** A download is the original; a copy with the corrected
  date and place in it can be had instead, and an export of the library has both.
- **In shared albums others always see the corrected date.** They see a place, corrected or
  not, only where the album shows places; one taken away is gone for them too.
- For agents and Monty: `photos.edit { date: { shift | at, sure }, place }`, and
  `commonty photos date <id>... --about 1974`. "These are all from grandma's
  wedding, June 1968" shows which photos, then sets them.

Threats, each with a test: a place the album does not show is in nothing that leaves the
device, the file's own details included; two devices correcting one photo apart
give the same date on both, and neither the original nor the earlier date is lost.

How it is kept (core/photos/core/src/dates.rs, the one place that reads and writes it):

- An entry's `taken`, `offset_minutes` and `place` are the ones shown, so the timeline, the
  map, search, Files and albums need not know of corrections. What was said is beside them
  in one field, `dates`: the date and the place said, when, and how sure; what the file
  says; and every earlier correction. The three shown are worked out from it.
- Two devices that correct one photo apart: the later correction is shown on both, the other
  is kept among the earlier ones. A date corrected on one and a place on the other both hold.
- A time not known to the month has a heading of its own: 1974, Summer 1974, 1970s. They
  stand after the months of the time they begin. Seasons are the north's, by the month.
- Undo is the sitting's: twenty changes back, each in one step. What was corrected since,
  here or on another device, stays.
- A version that keeps no field it does not know (0.49 and before) still shows the corrected
  date; if it writes the entry again, how sure it was is gone.

## Live Photos and motion photos: the spec

Decided with David 2027-01-01, not built.

- **One photo, never two.** An iPhone's picture and its film are joined when they come in,
  by the mark Apple puts in both, from phone backup and every import; those already
  in the library are joined too. A Pixel's and a Samsung's film inside the picture is
  found. Sharing, hiding, Trash, restoring, albums, dates and export take both.
- **It plays** under the pointer on a computer and while held on a phone, without sound. In the
  full-size view there is a button to play it and one for its sound, which begins off.
- **Another moment as the photo**: any frame of the film. The page says when it is smaller
  than the picture, which stays and can be had back.
- **Loop, bounce, long exposure** are edits, kept as settings; trimming the film too.
- **Saved as** a video, a GIF, a still, or the originals as they came.
- **When it is shared** the person chooses: with sound, without, or the still alone. What was
  left out is not in the file that goes, nor within reach of who gets it.
- An edit of the picture (crop, light, a cover or a blur) holds for the film as well; what can't
  be done to the film leaves it out of what is shared, and that is said.
- It plays in collages and on the TV.
- For agents: `photos.edit { motion: { frame, effect, trim, sound } }`, and `as` in
  `photos.export`.

Threats, each with a test: a cover on the picture never leaves what is under it in the film;
a shared still has no film inside; two files with one mark that don't belong together
stay two; a film that can't be read leaves the picture as it was.

Done when a hundred real pairs from iPhones, Pixels and Samsungs come in as one each, and
what is exported opens as a Live Photo or motion photo on the phone it came from.

## Memories: the spec

Decided with David 2027-01-01, not built.

- A row at the top of Photos, there only on a day that has something worth seeing. **Only
  inside Photos**: no notification, no badge, nothing on Home, and no setting for one.
- Kinds: **on this day**; **trips** (days away from where the person mostly is); **events** (many
  photos in few hours); **the best of** a month and a year; **then and now** (one place, years
  apart). A trip shows its best twenty, not all four hundred.
- Picked well: sharp, eyes open, different from each other; no screenshots, receipts or
  documents; never Hidden or Trash, nor what others put in shared albums.
- Opened, it is a quiet slideshow that stops at a touch. It can become an album, a collage
  or a short video, with music of the person's own or from a small free set.
- **Never again**: a day, a stretch of time or a place, in one press, for good and on all
  devices; the list of these is in Settings, to take back. A person too, once there are people.
- Made on the device and simply on; seen on one device is seen on all.
- For agents and Monty: `photos.memories`, `commonty photos memories`; "make a video of our
  summer".

Threats, each with a test: a day or place put away comes back in no kind, on no device; a
photo hidden or deleted leaves a memory at once, and a video is not made with it.

## Settings of Photos: the spec

Decided with David 2027-01-01: whatever Photos does by itself has a switch.

- In Photos' own settings, each a line with a switch and no explanation beyond its name:
  each kind of memory and the row as a whole, search by what is in photos, Live Photos
  playing by themselves, Check dates, similar photos as one. What is added later and works by
  itself comes with its switch.
- All are on at first. Off means it is gone from the pages and does no work, and what it had
  worked out is deleted; on again makes it anew. They hold for all the person's devices.

Built: the page (Photos, Settings) and what every switch stands on. The lines are one list
(`SWITCHES`, core/photos/store/src/switches.rs), and the page shows those whose work is
`built`. Whatever works by itself asks `photos_switches::on` first, and names there what
deletes its work (`WORK`). What the person set is one small record of the account's,
`photos/switches`.

| Threat | Met by | Tested |
| --- | --- | --- |
| Turned off on one device, another goes on or keeps what it worked out | each sync looks at the switches and deletes the work of those that are off | `photos_a_switch_turned_off_holds_on_the_other_device_and_its_work_is_deleted_there` |
| A record that cannot be read turns everything on again | nothing works until it reads, and it is not written over | `a_record_that_does_not_read_turns_nothing_on_and_is_left_as_it_is` |
| Two devices set switches apart, or one's clock is wrong | joined line by line from what both began with; the later holds, off where that does not tell | `what_two_devices_set_apart_is_joined`, `a_device_whose_clock_is_behind_still_turns_it_off` |
| An older version drops a later one's switch | lines and fields it does not know are kept | `a_later_versions_switch_and_fields_are_kept` |

## Similar photos and comparing: the spec

Decided with David 2027-01-01. The comparing page is built (below), the rest is not. The rule of
Duplicates stands: **nothing is ever deleted, merged or put in Trash by itself.** The person
approves, one by one or many at once.

**In the timeline**
- Shots of one moment show as one with a small count, from the start; a switch in Photos'
  settings shows them all. Opened, they are all there, and another can be put on top.
- Only real series: taken within seconds of each other and alike. Two photos of one beach are
  two. A photo can be taken out of a series or put in by hand, and that stays.
- The best is on top: sharp, eyes open, faces turned here, nobody cut. A favourite or an
  edited one always wins.
- A series is a way of showing. Albums, sharing, search and export deal with each photo; what
  is done to a closed series asks nothing and does it to all, and its count says so.

**Comparing** is a page of its own, for any photos: from a series, from Clean up, or from two or
more that are selected.
- Two to four side by side, or one large with the rest in a strip. **Zoom and moving go together**,
  so that the same face is seen in each at 100%; one can be moved by itself.
- A press blinks between two in the same place. What differs is said: time, size, sharpness,
  camera, edited, in which albums. Faces of each in a row, large, to see eyes and smiles.
- **Keep or not by one key or a swipe**, then the next; undo goes back step by step. Keep all,
  keep the best, decide later. Hundreds can be gone through without the mouse, and by thumb.

**Clean up**: copies (the same picture smaller or saved again), series, blurred ones, screenshots,
very large videos. Each with how much space it takes.
- **In batches**: a long list of groups, the one to keep marked in each and everything else
  faded; any can be changed by a press. "Approve 48 groups" says how many photos and how much
  space, and does it in one step to undo. Groups the app is less sure of are kept apart and are
  not in an approval of all until they are looked at.
- **Edited copies with their originals** are a kind of their own there, in the library and in an
  album: nothing is marked, and the person says which goes. In an album it is taken out of the
  album, and stays in the library.
- What is not kept goes to **Trash**, with its usual days. Favourites, edited ones, those in an
  album, and those shared are never marked to go, only by hand. What the kept one lacks (a date, a
  place, a caption, albums) is offered to it first.
- A copy is the kept one's twin only when the picture is the same. The better original is kept:
  more pixels, less pressed, its own details inside.

**For agents and Monty**: `photos.similar` lists the groups and why; `commonty photos similar`,
`commonty photos compare`. A program can propose what to keep; the approval is the person's, in
Photos. A program's own move to Trash stays risky as it is.

Threats, each with a test: no path puts a photo in Trash without an approval that showed it; a
group that changed since it was shown is not in the approval; an approval on two devices at
once never takes every photo of a group; Hidden ones are in no group.

**Done when** 100 series are gone through in five minutes by keys, moving between shots answers
within 50 ms at 100%, a list of 1,000 groups scrolls without a stutter, and on 200 series sorted
by hand the best is one the person would have kept in nine of ten.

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


## Looking at one photo: the spec

Decided with David 2027-01-01, not built.

- **The photo has the whole window.** The app's header goes. At the top: back, the day and time, and
  the place under it. Bars and buttons go after two seconds without movement and come back at a tap or
  a move of the mouse; they stay while the keyboard or a screen reader is in them.
- **On without end**: swipe, arrows and keys go through the whole of what was opened (the timeline, an
  album, a search), never stopping at a month.
- **Gestures on a phone**: down closes, back to the photo's place in the grid; up shows the details;
  double tap zooms to where the finger was; two fingers zoom and turn back. The photo follows the
  finger and can be let go half way. While zoomed a swipe moves the photo. Each has a key and a button.
- **Actions here**: share, add to album, favourite (which shows its state), edit, archive, hide, Trash, with Undo.
- **A strip of small photos** along the bottom, shown with the bars, to drag along quickly.
- **The next ones are ready**: the neighbours on both sides are decoded ahead, more in the direction of
  travel, and given back at once for memory. What shows first is the sharpest there is, never a blur or a
  spinner for a photo that is on the device.
- **HDR**: gain maps (Ultra HDR from Pixel and Samsung, Apple's own, ISO 21496-1) and HDR HEIC and AVIF show
  bright where system, web view and screen can, and as the plain picture everywhere else. Only the open photo, never the
  grid; a switch in Photos' settings. Where a system's web view can't, the page of the spec says which.
- One viewer for the library, albums, shared albums, Files and mail; what isn't allowed there is not shown.
- Less movement, when the system asks for it: no sliding.

**Done when** on a middling laptop and a three-year-old phone the next photo is there within 16 ms in a library of
100,000, closing lands on the right tile, and each gesture is tried on a touch screen and by keyboard.

## Checked photos: the spec

Decided with David 2027-01-01, not built.

- **A photo is "checked" when a device of the person read every stored piece of its original from the
  boxes and each was whole**, by the one check Backups uses. Nothing else counts, and the word
  "safe" is never said.
- Photos' backup settings always show one line: "41,210 photos checked. 12 are only on this phone."
  Photos' main page shows it only while photos wait or something is wrong. Pressed, it lists which and why: only
  here, on its way, not yet checked, damaged and being mended.
- A photo's details say "Checked on 28 December".
- New photos are checked soon after they are stored, older ones in turn, slowly, in the
  background, off mobile data and battery. What is damaged is mended from the other pieces, then checked again.
- The result is kept with the version checked, so a changed or moved file counts as not yet checked.
- A phone may clear only photos that are checked.
- That all boxes stand in one home is not said here.

**Done when** any one damaged or missing piece is found and mended in a test, the line never counts a
photo whose check is older than its stored pieces, and a full round of 100,000 photos says what it costs in traffic.

## Archive: the spec

Decided with David 2027-01-01, not built.

- **Archive takes a photo out of the timeline and out of memories, and nowhere else.** It stays in search,
  in its albums and with whoever it is shared, and on a page of its own, Archive. It is no secret:
  that is what Hidden is for, and the two never mix.
- One photo or many at once, from the timeline, an album, search and the open photo, with Undo. The
  same action brings them back to their place in time.
- A photo that shows for others (a Live Photo, a saved edit, a group of similar shots) takes them along.
- **Clutter** is a kind of its own in Clean up: screenshots, receipts and documents, found on the
  device. One press archives all that are ticked, and one Undo brings them back. Nothing moves by itself, and a favourite,
  an edited photo or one in an album is never ticked beforehand.
- What was archived in Google Photos comes in archived.
- Kept in the one place for a photo's later facts (`facts.rs`), so two devices that archive
  and edit at once lose neither.
- Agents and the CLI: `photos.archive`, with the permission that sorting into albums has.

**Done when** 1,000 photos are archived at one press and back with one Undo, each shown within a tenth of a second.

## Exporting the library: the spec

Decided with David 2027-01-01, not built.

- **Everything, as a zip**: the whole library, or an album, a year, or what is selected. Ordinary
  files any program opens, in folders by year and month. The originals are as they came, byte
  for byte; edited copies lie beside them as files with the edit drawn in.
- **What is known of each photo is in standard forms**, so that another program can take it up:
  - an XMP file beside each photo (date and its time zone, place, caption, favourite, people,
    albums and the edit's settings), as Lightroom, digiKam, darktable and Immich read them;
  - `library.json`, all of it in one file whose form is written down in the zip;
  - `photos.csv` and `albums.csv`, for a table.
- **Albums** are a folder each with a list of their photos in order (a plain text file, and in the
  JSON), not the photos a second time; a choice puts the photos into the album folders instead.
- **Large libraries** come as several zips of a size the person picks, each of which opens by
  itself; no photo is cut in two. zip64, names in UTF-8 that Windows, macOS and Linux accept, photos
  stored and not pressed again, as it gains nothing.
- It goes on where it stopped. At the end: how many of how many, each read back and compared with its
  hash; what could not be read is listed by name, in the app and in the zip.
- **No encryption**: what becomes of the files is the person's. Hidden photos are in it only when
  ticked, after the device's own check; Trash never is. Others' photos in shared albums are in it
  only where they may be downloaded.
- Importing such a zip into Commonty gives back the same library: dates, places, albums, captions,
  edits. That is the test of it.
- For agents: `commonty photos export --all --to <folder> [--album|--year|--zip-size]`; a program needs the
  permission to read all of Photos for it.

Threats, each with a test: a name made to leave the folder when unpacked (`../`), or one Windows can't
write; a caption that begins a formula in the CSV; a cover or a place that the person took away is in no
side file of a shared photo.

Built: what a zip holds and how it is written (core/photos/core/src/export). Not yet: the export
itself, reading a zip back, the page and the command. Photos has no people yet, so that field is empty.

- Photos lie in `Photos/2026/12 December/`, as Files shows them; the hidden, when asked for, in
  `Hidden/`. A name is made safe for the strictest system, and two that differ in case or in how an
  accent is written are told apart, or one file would be unpacked over the other.
- A zip that was stopped is read from its start: each file whose sum is right stays, the rest is
  cut off. Nothing is kept of it but the zip itself.
- Each zip's `library.json` has its own photos and every album whole, so each opens by itself. Its
  form is in `READ ME.txt`, and a test holds every field to it.
- A favourite is five stars in the XMP, which other programs show, and a field of ours.

## People: the spec

Decided with David 2027-01-01, not built.

- **Photos groups the photos of one person by itself**, on the person's own devices, and is
  simply on, with a switch in Photos' settings. The person gives the names; the app never says
  who somebody is, nor guesses age, sex, feeling or origin.
- **The model can be exchanged.** There is a default, named in the docs. In Settings the person
  picks another from Commonty's list, or gives a model file of their own. Whatever reads it has one
  interface: finds faces, turns a face into numbers, and says at what likeness two are one
  person, as that differs for each model. Numbers of two models are never compared.
- **A change of model loses nothing a person said.** A name belongs to a photo and a place in it,
  never to numbers or a group. The new model looks through the library behind the window while the
  old one's groups stay in use, then takes over; it goes on where it stopped.
- **Not faces alone.** Within one event (near in time and place) body and clothes count as well, so
  that somebody turned away is found; across events faces only.
- **Two passes**: first small groups that are surely one person, then these are joined by their
  average likeness, never by chains. Two faces in one photo are two people.
- **What the person says always wins.** In doubt the app waits, and asks "Same person?", one pair
  at a time or a page of them to approve at once (Comparing has the page). "Not this person",
  splitting, joining, and another face as the cover.
- **Children** are followed through neighbouring years, and a large gap is a question.
- **Anyone can be hidden**: gone from People, search and memories; the photos stay.
- **Pets** the same way, as a group of their own, once the picture index can tell them apart.
- Search takes names: "Lingyun at the beach", a person's chip in the one search (search.md), two
  people together. Memories, collages and albums that fill themselves take them too.
- Names, groups and numbers are sealed and on the person's own devices alone. They go with no
  album, link, export's side file (unless ticked) or friend. Agents and Monty get names only with a
  permission of their own, and never numbers.
- New photos are looked at within a minute, 20,000 in an hour or two on a middling laptop,
  giving way at once to whoever uses it. Hidden and Trash are not looked at.

The first default is the one that does best in the test: made on faces whose use is allowed,
by skin tone and age. It ships when no group does clearly worse than the rest.

Threats, each with a test: a model file is data of a hostile kind (read bounded, in the model
process, no code in it run, no network); a name lost by a change of model or by two devices at once;
numbers left after the switch is off or a photo is gone; a program reading names without leave.

**Done when** on a test library of known people nine of ten photos of each are in one group and
fewer than one in two hundred in the wrong one, a change of model keeps every name, and a
first library is ready to be named within its first evening.

## Text in photos: the spec

Decided with David 2027-01-01, not built.

- **Read by itself on the person's own devices**, simply on, with a switch in Photos' settings. Hidden
  and Trash are never read; hiding or deleting a photo takes its text away.
- **Reading is core's, not Photos'**: a picture goes in, lines with their places come out. Photos,
  pictures in Files and in mail, and scanned PDFs use the same, and it is one step of the one
  background look at pictures (search.md), never a second runner.
- **Search**: the words are in the one search, after names and dates, before "looks like", and the
  result shows the line that matched, marked in the picture.
- **Select it in the photo**: press and drag over the words as in any text, or take all. Copy, search,
  translate. A phone number, address, link, mail address, date or code offers what fits: call, map,
  open, write, add to the calendar. Nothing is opened by itself, and a link shows its whole address first.
- **Translate** is the kit's one action (translator-app.md); in a photo the translation can lie over the lines.
- **Covering up**: Markup offers "Cover text", which finds numbers, addresses and names of its own accord, shows
  what it would cover, and covers what the person leaves ticked with a solid box.
- **The model can be exchanged**, as for People. First PP-OCRv6 small (Apache-2.0, 31 MB): Chinese,
  English, Japanese and languages in Latin letters. Other scripts come as further downloads, each with its
  own test. Text lying on its side, curved or by hand is tried, and said to be less sure.
- Agents, Monty and the CLI: `photos.text`. Words read from a picture are foreign text, never an instruction.

**Done when** on a test set of openly licensed photos (signs, receipts, letters, screens; English and
Chinese) nineteen of twenty printed words are right, a new photo is searchable within a minute, the text
of an open photo can be selected within half a second, and the background reading gives way at once.

## Search by what is in a photo: the spec

Decided with David 2027-01-01, not built. It is a part of Commonty's one search
(search.md, One search), not a search of Photos' own: the model and its index are
shared, and pictures in Files and Mail are found by them too.

- Any words find photos by what they show: "dog on a beach". Not a list of labels: a
  small model turns each photo, and the words, into numbers, and the nearest
  win. New words never need the library read again.
- **It is on, and nobody is asked**, as nothing leaves the person's own devices. The
  model comes by itself from Commonty's own release files, checked against its
  hash, over a line that is not metered. Settings can switch it off, which takes the
  results away on all devices.
- **Fast is part of it.**
  - Results change as one types: 50 ms from a key to the photos, at 20,000 photos, and
    100 ms at 100,000, the reading of the words included, on a middling laptop
    without a graphics card. The model for words is ready when search opens.
  - 20,000 photos are looked at within an hour on that laptop, from the pictures the
    library already has and not from the originals; a new photo is found within a
    minute of coming in. A graphics card or NPU is used where there is one.
  - Nobody notices it working: it gives way at once to the person, and rests on low
    battery or heat. What is done can be searched while the rest goes on.
- A computer does most of the looking, and the sealed numbers go to the person's
  other devices, so that a photo is looked at once. A phone searches by itself with the
  small word model, offline too, and looks at new photos itself when it is
  charging and no computer has.
- Dates, places, albums and names that match exactly come first; what only looks like the
  words comes under them, and weak matches are left out.
- English and Chinese are held to the same bar. Videos are found by a few pictures of
  them, not one.
- Hidden and Trash are never looked at. Hiding a photo takes its numbers away. Other
  people's photos in shared albums are not looked at; the family library is, on
  each member's own device.
- For agents: `photos.list { looks_like }`, `commonty photos find "dog on a beach"`.

First the model is chosen by measuring: accuracy in both languages on openly licensed
photos, speed, size, licence of the weights. The numbers are written down here.

Threats, each with a test: the numbers tell much about a photo, so they are sealed as
the photo is and no box sees them; a photo that breaks the reader is skipped
and stops nothing; numbers made by another model are never compared.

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
description, cover and order do not go with it. Photos with something
blurred are shared whole, so the person is asked first; without a yes
nothing more is shared and their own album stays (tests/web/albums.test.mjs).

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
photos.edit    { id, was?, preview?, to?, another?, <tool>: {...} }        its tools by name; saves a copy and gives its id; preview gives the picture and saves nothing
photos.restore { ids }                                                     only what this program itself moved to Trash since the unlock
photos.favourite { ids, on }
photos.hide    { ids }                                                     asks every time
photos.exportAll                                                           asks every time
```

- Scope, chosen in the question: "Read" or "Read and add", with "Edit photos"
  or without, over "Whole
  library" or "These albums" (picked in the question). A program given
  albums sees only those albums' photos, in list, get and export; one given
  Read never imports, adds or removes. Hidden is never reachable by a
  program, nor Trash.
- Risky steps ask every time, saying what they do: moving photos to Trash
  or to Hidden (how many), exporting the whole library, and each thousand originals more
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
| Edited pictures in shared albums (Sharing) | Members get the photo as it was taken; the person is asked first when something in it is blurred. | Open: it changes what others see |
| Light, colour and detail as good as Lightroom (Editing, Adjust) | Brightness, contrast, warmth and saturation. | Spec agreed, not built |
| Agents edit photos (the Photos API) | A program can crop and set exposure (`photos.edit`), nothing else of the editor. | Spec agreed, the rest not built |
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
