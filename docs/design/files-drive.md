# Files as a drive

Status: designed 2026-12-20 from David's decisions below, with his answers
to the open questions from the same day; steps 1 to 5 built (Built and not
yet). What is still open for David (macOS signing) is listed near the end.

This page covers a Commonty folder in the system's own file manager
(Explorer, Finder, Nautilus and Dolphin, Android's Files), with files that
download when opened. It sits on storage (storage.md) for the bytes,
history and conflicts, on Photos (photos.md) for the Photos folder, on
accounts (accounts.md, Access) for who may change what, on the change feed
(feed.md) for news from other devices, and on the app (app.md), which
serves it.

## David's decisions (2026-12-20)

- A Commonty folder appears in the system file manager on Windows, macOS,
  Linux and Android, all four in version one, each with its native
  on-demand mechanism: Windows' Cloud Files API (placeholders, hydrated on
  open), macOS' File Provider (`NSFileProviderReplicatedExtension`), FUSE
  on Linux, and a Storage Access Framework `DocumentsProvider` on Android.
- Files on demand: placeholders show everything; a file downloads when it
  is opened; recently used files stay in a bounded cache and are evicted
  when room is needed; "Keep on this device" pins a file or folder for
  offline use.
- The top level has exactly two folders: Files (the person's own files,
  plus a folder for each family or organisation space they share, as in
  the app) and Photos.
- Photos is one flat folder of every photo and video. The file manager
  sorts and groups them from metadata the folder exposes (date taken,
  place, camera, dimensions), without downloading any photo. It is fully
  editable: renaming, deleting (to Trash), moving out and dropping new
  photos in (an import, as the app's import is) all work, and the Photos
  app follows.
- Conflicts: storage already keeps the other version beside the file,
  marked as a conflict. The drive shows that and decides nothing itself.

## David's answers (2026-12-20)

- Locked: unlock to open anything, on every system. On Windows and macOS,
  at the lock, every downloaded copy is dehydrated or evicted, pinned ones
  too. Pinned files are also kept in Commonty's own sealed cache on the
  device, so at the unlock they are put back into the folder at once, with
  no download, offline too. Linux and Android keep only sealed chunks
  anyway; opening while locked asks to unlock (Locked).
- The drive is on by default, with a switch in Settings, This device.
- Libraries approved: `fuser` on Linux (the .deb and .rpm depend on
  `fuse3`), `objc2-file-provider` on macOS, and the `windows` crate's extra
  features listed (Dependencies). Nothing else new without asking.
- macOS: before it is built, find out whether a File Provider extension
  truly needs a paid Apple developer account, or loads ad hoc or with free
  signing; that answer goes to David, and macOS waits for his decision.
- The rest as proposed: a photo another program rewrites gets a new
  original on the same entry, the old one kept as its earlier version; the
  cache's default is 5 GB or a tenth of the disk, whichever is smaller; the
  Photos folder shows only the person's own library; on Linux no plain
  thumbnails go to the shared cache, but the metadata exposed lets file
  managers sort without downloading; same-named photos show as
  "IMG_0001 (3fa2).JPG"; folders dropped into Photos are imported flat; an
  own folder with a space's name shows as "<name> (mine)".

## Rules it keeps

From app.md, photos.md and storage.md:

- Instant screens. Listing a folder answers from what the device holds;
  only a program reading a file's bytes waits, and only for those bytes.
  Neither the app's window nor a folder listing ever waits on a download,
  a sync or an upload.
- No library copies. A device keeps the catalog, the Photos records, a
  bounded cache of recently opened files, and what the person pinned.
  Nothing else.
- Nothing trusted. Every byte the drive hands out is checked against the
  signed manifest first; a box that sends something else is skipped, and
  if no box sends the right bytes the read fails. Wrong bytes are never
  served.
- The drive and the app's Files and Photos screens show the same thing:
  the drive reads the same lists the screens read (`Device::things`,
  the Photos library), with the same filters (mail and the app's own
  settings never appear).

## What it looks like

```
Commonty
├── Files
│   ├── <the person's own folders and files>
│   ├── Smith family        (a family space they belong to)
│   └── Acme                (an organisation space; only what they may read)
└── Photos                  (every photo and video of their own library, flat)
```

- Where it is: Windows, `%USERPROFILE%\Commonty`, in Explorer's navigation
  pane with the app's icon. macOS, under Locations in Finder's sidebar (the
  system puts the folder in `~/Library/CloudStorage/`). Linux, `~/Commonty`,
  with a bookmark added to the GTK and KDE places lists. Android, "Commonty"
  in the Files app's drawer and in every app's file picker.
- A space folder carries the space's name and changes name when the space
  does. It cannot be renamed, moved or deleted from the drive. When one of
  the person's own top-level folders has a space's name, the own one shows
  as "<name> (mine)", in the drive only; in storage and the app it keeps
  its name (David, 2026-12-20).
- Hidden photos and Trash never appear. Shared albums are not in the drive
  in version one.
- Status, where the system shows one: Explorer's and Finder's cloud marks
  (online only, on this device, kept on this device, syncing, an error);
  Linux and Android show the same states in the app's Files screen.

## Who serves it

```
 file manager ─► system ─► platform layer ─► drive core ─► storage read copy, plans
                          (per system)        (shared)     Photos library
                                                           staging (sealed), uploader
```

- The drive core is one shared crate, `core/drive`, with no system calls of
  its own: the tree built from the catalog and the Photos library, the
  mapping from storage names to names each system allows, the plan of
  placeholder changes after each sync, pins and eviction, staged writes,
  and the mapping of Photos edits to library changes. Everything in it is
  tested on every system the same way.
- Each system gets a thin platform layer in the app (`app/tauri/src/drive/`
  and, on Android and macOS, the code those systems require in their own
  form):

| System | Who serves | How the system reaches it |
| --- | --- | --- |
| Windows | The app's own process | The Cloud Files filter (`cldflt.sys`) calls back into the app on thread-pool threads; the app registers the sync root at its first unlock |
| macOS | A File Provider extension (`.appex`, its own process the system starts), forwarding every call to the app | XPC from the system to the extension; from the extension to the app, an XPC service the app offers, checked by code signature at both ends |
| Linux | The app's own process | `/dev/fuse`, mounted without root through the system's `fusermount3` |
| Android | The app's own process (the provider is part of the APK; Android starts the process when a file manager asks) | The `DocumentsProvider` binder calls, which only the system may make (`MANAGE_DOCUMENTS`) |

- Why the app itself: the device key and the unlocked session live in the
  app (app.md; the key in the TPM, keychain or Android keystore, opened
  with the PIN). A separate helper would need that session anyway, so it
  would only be a second process asking the app. macOS is the exception
  because the system requires an extension; the extension holds no key and
  decrypts nothing, and passes bytes the app already checked.
- When the app is not running (computers): the placeholders stay, and
  files already on the device open. Opening any other file gets the
  system's own "the provider is not running" error (Windows), or the
  extension says the app is needed and the system offers to open it
  (macOS). On Linux the folder is empty until the app runs. The app already
  starts with the computer and stays in the tray (app.md), so this is the
  rare case.

### Reading and writing without blocking

Reads and saves follow storage's Reading on the device (the local-first
rules: a read copy of the client, plans, the inbox while the client is
out). The drive adds no lock of its own on the window's path.

- Listing: answered from the drive core's tree, which is rebuilt from the
  client's read copy and the Photos records after each sync and each local
  change, and swapped in whole. A listing takes no lock but the swap's
  pointer, never the client, never the device's state.
- Opening a file: the platform callback asks the core for the file's plan
  (where each chunk is, in this device's cache or on the boxes, and its
  key: storage's `plan.rs`, taken from the read copy). It then reads chunk
  by chunk with no client held, nearest box first (storage's one-box rule),
  checks each chunk against its hash and the manifest's key commitment, and
  hands the bytes to the system as each arrives. Each callback has a
  deadline; past it the read fails with the system's "could not download"
  error, never a hang.
- Saving: a changed file is staged (on Windows and macOS the system's own
  copy in the folder; on Linux and Android a sealed staging file in the
  storage folder), and the callback returns at once. The commit to storage
  runs on the drive's worker: it takes the client between the sync's steps
  (at most one step's wait, which no callback sees). A file being committed
  reads from its staging until the new version is in the catalog.
- Photos changes (rename, Trash, import) run on the same worker through the
  Photos library's own writer (`photos::writer`), never inside a callback.
- Every platform callback runs off the window's thread. A test holds the
  client and the Photos writer for a minute while the walk lists, opens and
  saves through the drive (Tests).

### What storage needs for it

Changes in `core/storage`, each with its tests, before or with the first
platform:

- Rename and move as one catalog change: the new name points at the same
  chunks, the old name is deleted in the same commit, history follows the
  file. A folder's rename is one commit for all its files.
- Saving on top of a known version: `put` with the version the edit was
  based on. If the name moved on since (another device's version arrived
  after the file was opened), the new bytes are kept as a conflict beside
  it, as storage does for two devices now; nothing is overwritten unseen.
- Empty folders: a folder entry in the catalog, so a new empty folder made
  in the drive exists on every device.
- A file's original read by range from Photos: `mp4.rs` maps a range of the
  original to the kept streamable form (the media data shifted, the
  original's index rebuilt in memory); a Lepton JPEG is decoded whole (a
  few MB) and served from memory.
- A saving path for big files while the client is out: the inbox today is
  for small screen state; the drive's staging plays that part for files of
  any size, sealed, and is taken in like the inbox.

## Hydration

- A file downloads when a program reads it, not when it is listed,
  selected, previewed by name or has its properties shown.
- Windows: placeholders with the partial hydration policy. The filter asks
  for the range a program reads (and an optional range after it); the app
  sends at least that, read ahead to the end of the chunk and the next one
  while reading continues. Explorer's own progress shows in its status.
  Programs that would hydrate in bulk (an indexer, a virus scan) are shown
  by Windows' own "downloading" notice, where the person can block them.
- macOS: the system asks the extension for a file's contents before a
  program opens it. Where macOS offers partial fetching
  (`NSFileProviderPartialContentFetching`), only the ranges read are
  fetched; otherwise the whole file is fetched, with progress in Finder.
  Which macOS versions have it decides the drive's lowest supported macOS
  (checked in the macOS PR).
- Linux: FUSE asks for each read's offset and length; the app reads only
  the chunks covering it, plus read-ahead while a program reads in order.
  The kernel's page cache is kept while the file's version is unchanged.
- Android: `openDocument` answers with a proxy file descriptor
  (`StorageManager.openProxyFileDescriptor`), which is seekable; each
  `onRead` reads only the chunks covering it, on the drive's own handler
  thread, never the main one.
- Large files and streaming: a video opened in a player reads its index and
  then the ranges played; a seek fetches the ranges at the new place. The
  chunks read come from the nearest pieces, decoded from parity where that
  is nearer (storage, Range reads). A movie starts under a second anywhere,
  storage's own target, through the drive as in the app. A partly read
  file keeps the ranges read in the cache and counts by those.
- Integrity on partial reads: the unit checked is the chunk. A chunk is
  fetched whole and checked before any byte of it is handed out, so a
  range read never serves an unchecked byte.

## The cache, eviction and pinning

- What is kept: files opened lately, within the device's one budget for
  recent things ("Space for recent things", Settings, This device; 5 GB or
  a tenth of the disk, whichever is smaller, unless the person changes it),
  shared with Photos, Movies, the map and Git (David, 2026-12-20), and what
  the person pinned, outside the budget.
- Where the bytes are:
  - Windows and macOS keep hydrated bytes in the placeholder itself, as
    the systems require: plaintext on the disk while unlocked, protected by
    the user's account and the disk's encryption (Threats). Every one is
    dehydrated or evicted at the lock (Locked). Pinned files are kept a
    second time as sealed chunks in the app's storage folder, as on Linux,
    so the unlock puts them back without a download.
  - Linux and Android keep them as sealed chunks in the app's storage
    folder, encrypted at rest like storage's bundle cache, each chunk named
    by its hash so a kept copy can never be another version's. The only
    plaintext is in the kernel's page cache and the reading program.
- Eviction: least recently opened first, when the cache is over its budget
  or the disk's free space falls under 10%. On Windows a file is
  dehydrated (`CfDehydratePlaceholder`), on macOS evicted through the File
  Provider manager, on Linux and Android its chunks leave the sealed cache.
- Never evicted by the budget: a pinned file, a file with a change not yet
  committed and Stored on the boxes (storage, Stored), a file open now
  (Windows refuses, and it is tried again later; Linux and Android count
  open handles). The lock is not the budget: on Windows and macOS it
  dehydrates pinned files too, which come back from their sealed copy at
  the unlock (Locked).
- Pinning, "Keep on this device":
  - Windows: Explorer's own "Always keep on this device" (the pinned
    attribute) is the pin; "Free up space" is the unpin. The app reads and
    sets the same attribute.
  - macOS: Finder's own "Keep Downloaded" where the system has it (macOS
    15), else an action the extension adds to Finder's menu.
  - Linux: the app's Files screen, an action added to Nautilus and Dolphin
    menus (a service-menu file that asks the app), and a `user.commonty.keep`
    attribute set with `setfattr`.
  - Android: the app's Files screen.
  - Everywhere: the app's Files screen shows and sets pins, and lists
    what is kept on this device and how much room it takes.
- A pinned folder pins what is in it now and what comes later: a new file
  from another device is downloaded when it arrives.
- Pins are this device's alone, kept sealed in its storage folder (on
  Windows and macOS the system's pin state is the truth, read back after
  each change).
- A pin that does not fit says so: the person is told how much is pinned
  and how much room is left, and nothing already kept is evicted for it.

## Changes both ways

### From the folder to storage

| What happens in the folder | Windows | macOS | Linux | Android |
| --- | --- | --- | --- | --- |
| A file changed | the app watches the folder (`ReadDirectoryChangesW`); a file no longer in sync is committed, then marked in sync | `modifyItem` | `write`, then `release` or `fsync` | `openDocument` with `w` or `rw`, on close |
| A new file or folder | the watch; the file is made a placeholder after its commit | `createItem` | `create`, `mkdir` | `createDocument` |
| Renamed or moved inside | the rename callback | `modifyItem` (new parent or name) | `rename` | `renameDocument`, `moveDocument` |
| Deleted | the delete callback | `deleteItem` | `unlink`, `rmdir` | `deleteDocument` |

- A commit is a new version on top of the version the file was opened at
  (What storage needs). Each file's base version travels with it: in the
  placeholder's identity on Windows, in the item's version on macOS, in
  the open handle on Linux and Android.
- Editors that save by writing a temporary file and renaming it over the
  original: a rename over an existing file is a new version of that file,
  so its history continues, not a delete and a new file.
- Deleting in Files is storage's deletion: kept in history and restorable
  from the app (storage, History). Nothing done in the folder deletes for
  good; that needs the app's deliberate confirmation.
- Moving out of the drive (to the desktop): the system downloads the file
  first, then the move is a deletion here, restorable.
- Files never uploaded: the systems' own litter (`desktop.ini`,
  `Thumbs.db`, `.DS_Store`, `._*`), editors' lock and swap files (`~$*`,
  `.~lock.*#`, `*.swp`, `*.tmp` while open). They stay on this device only.
  Symbolic links, hard links and device files are refused in the folder
  (Linux and Android refuse them; Windows does not sync a reparse point and
  marks it with an error).
- Mass changes: when one program, or all programs together, delete more
  than 200 files in five minutes, the drive stops committing those
  deletions and asks in the app: "A program deleted 1,240 files in
  Commonty. Delete them / Put them back." A program is known by what it
  cannot change (on Linux its executable, that file's device and inode,
  and its user; never the name a process gives itself), and callers the
  drive cannot identify are counted together. A question covers the
  deletions up to the last one it shows, its count is exactly those, and
  its answer settles exactly those: any deletion after it stays held and
  is asked about anew, so no answer allows a program on. When one program rewrites more
  than 200, the rewrites go on (history keeps the old versions) but are
  shown in the same notice. Ransomware cannot delete for good either way.

### From other devices to the folder

- A feed signal with the files topic (feed.md) makes the app sync what
  changed (`sync_on_signal`); the Photos library reloads the same way.
  Then the drive core compares the new tree with the one it last told the
  system and sends only the difference, in batches:
  - Windows: new placeholders (`CfCreatePlaceholders`, a thousand at a
    time), changed ones updated (`CfUpdatePlaceholder`; a hydrated file
    whose content changed is dehydrated, or downloaded again at once when
    pinned), removed ones deleted.
  - macOS: the extension signals the working set; the system asks for the
    changes since its last sync anchor (the tree's change number), and the
    extension lists what changed and what went.
  - Linux: the kernel is told to forget the changed entries and their
    cached pages (`notify_inval_entry`, `notify_inval_inode`).
  - Android: `notifyChange` on each changed folder's children.
- A change to a file open in a program here: the open program keeps the
  version it has; a save from it lands on top of that version, so if the
  other device's version is newer the save becomes a conflict beside it.
- Conflicts: storage names the second version "report (conflict from
  phone).pdf" beside the file; the drive shows it as an ordinary file with
  the conflict mark where the system has one (Explorer and Finder status;
  the app's Files screen everywhere). Resolving is deleting or renaming one
  of the two, which syncs like any change.
- Folder listings already open in the file manager refresh by the systems'
  own means above; nothing polls.

## Photos

The Photos folder shows the person's own library, flat: every entry not
hidden and not in Trash, each as its original file.

### Names

- A file's name is the entry's name (the camera's or the import's file
  name).
- Two entries with the same name: the later one shows with a short part of
  its id, "IMG_0001 (3fa2).JPG", so names never change when other photos
  come or go (David, 2026-12-20).
- Names a system does not allow are mapped (Names across systems, below).

### Metadata without downloading

The Photos records on the device already hold each entry's date taken,
place, camera, dimensions, kind and caption, and the grid's tiles. The
drive exposes them without reading the original:

- On every system: the file's modified and created times are the date
  taken, so "sort by date" in any file manager is by date taken. The size
  is the original's.
- Windows: the file's times only (David, 2026-12-21): the date taken is
  each placeholder's created and modified time, so sorting by date works
  on photos never downloaded; no columns of the drive's own
  (`StorageProviderItemProperty`). Explorer's Date taken, Dimensions,
  Camera model and GPS show once a photo is downloaded, read by Explorer
  from its bytes. Tried 2026-12-21 on GitHub's windows-latest (run
  50813194600): the shell never hydrates a placeholder to read its
  properties, but shows none of them for one never downloaded, a property
  store opened for writing on one fails (E_FAIL), and nothing read while
  hydrated is kept once dehydrated. Thumbnails from the app's own
  thumbnail handler (registered with the sync root), served from the
  grid's tiles.
- macOS: the item's times as above; thumbnails through the extension's
  thumbnail call, from the grid's tiles; the rest as Spotlight attributes
  in the item's extended attributes (`com.apple.metadata:kMDItemPixelWidth`,
  `kMDItemAcquisitionModel`, `kMDItemLatitude` and so on), which Finder's
  info and search read. That Spotlight takes them for a file not
  downloaded is proved in the macOS PR.
- Linux: extended attributes, read only: `user.commonty.taken` (ISO 8601),
  `user.commonty.place` (latitude,longitude), `user.commonty.camera`,
  `user.commonty.width`, `user.commonty.height`, `user.commonty.kind`, and
  the caption as `user.xdg.comment`, which Dolphin shows. The times, size
  and name (above) are what Nautilus and Dolphin sort by, so sorting by
  date taken, name, size or type reads no photo. No thumbnails are written
  to the shared thumbnail cache, which is plaintext (David, 2026-12-20). A
  file manager that makes thumbnails of its own reads each photo it draws;
  that is its own setting (Nautilus and Dolphin both let it be limited),
  and the Linux PR measures what each does on the mount by default.
- Android: the document's last-modified time as above; a summary line
  (date, camera, dimensions); thumbnails (`openDocumentThumbnail`) from the
  grid's tiles; and from Android 10 the full set through
  `getDocumentMetadata` (EXIF date, GPS, model, width and height), which
  the Files app's info shows.
- A program that reads only a file's first bytes (an indexer looking for
  EXIF) gets only the first chunk downloaded, not the file (Hydration).

### Edits and how Photos follows

| In the folder | In the Photos library |
| --- | --- |
| Rename | the entry's name changes; nothing else |
| Delete | the entry goes to Trash, kept for Trash's time (30 days by default) and restorable in Photos. On Windows, putting it back from the Recycle Bin restores it from Trash (the placeholder's identity names the entry) |
| Move out of the drive | downloaded, then to Trash as a delete |
| Move from Photos into Files | "Save to Files" (a reference to the same chunks, no bytes copied), then the entry to Trash |
| Move or copy from Files into Photos | an import from storage's copy, as "Add to Photos" |
| Drop a new photo or video in | an import, as the app's: dates and places read from the file, the lossless forms and renditions made, deduplicated by Photos' rules (Duplicates), sent from the dropped file straight to the boxes with no second copy kept |
| A program rewrites a photo's bytes (a tool that edits EXIF, rotates, retouches) | the same entry gets the new bytes as its original, the old original kept as the entry's earlier version (as storage's history), its albums, favourite and edits kept, and its date, place and camera read again from the new bytes (David, 2026-12-20) |
| A file that is not a photo or video | refused where the system lets the drive refuse (macOS, Linux, Android); on Windows it stays on this device with an error mark ("Not a photo or video, kept on this computer only") |
| A folder dropped in | its photos and videos imported flat, from any depth; no folder is kept, and anything else in it is left where it was and listed in the app's notice (David, 2026-12-20) |

- Every change is a library write on the drive's worker; the Photos window
  is told (`commonty-changed`) and redraws from the records.
- Changes made in Photos (on this device or another) reach the folder as
  any change does: the records sync, the tree is rebuilt, the difference is
  sent to the system.
- Dedup never deletes (photos.md, Duplicates): a dropped photo already in
  the library is a second entry pointing at the same bytes, and shows as a
  second file.

## Spaces and permissions

- A space folder shows what the person's rung reaches there (accounts.md,
  Access), from the newest access record the device holds:
  - Read or Comment: read only. Windows: the placeholders carry the read-only
    attribute, and rename and delete callbacks are refused. macOS: the
    items allow reading only (no writing, renaming, deleting or adding).
    Linux: modes 0444 and 0555, and every change answers "read-only file
    system". Android: no write, delete, rename or create flags.
  - Write and above: create, edit, rename, move and delete files and
    folders inside the space.
  - A file or folder granted on its own (a grant on one thing) shows with
    its path; the folders above it show only as the way to it, read only.
- Every write is checked again where it lands (storage and the shared gate
  check the signer against Write at that position), so the drive's marks
  are a convenience, not the check. A change the edge refuses (the
  read-only attribute cleared by hand on Windows, a grant taken back
  meanwhile) stays on this device with an error mark ("You can only view
  this. Your copy is kept on this device."), and the app offers to save it
  in the person's own Files.
- A grant taken back: the folder or files go from the tree at the next
  sync; kept bytes of them leave the cache at once, pinned or not, and on
  Windows and macOS are dehydrated.
- Moving between spaces is a copy into the target and a delete in the
  source, each checked against its own rung; a move out of a read-only
  space is a copy only.
- An organisation hiding Files in its space (app.md, Apps) removes its
  folder from the drive; turning Files off in Settings, Apps removes the
  Files folder, and Photos off removes the Photos folder. Nothing is
  deleted.

## Locked

David (2026-12-20): unlock to open anything, on every system. Names stay
listed while locked; no file's bytes are handed out until the unlock.

- Opening any file while locked asks to unlock:
  - Windows: every file is a dehydrated placeholder while locked (below),
    so each open is a fetch: it shows the app's unlock window and waits for
    the PIN for up to the callback's time (60 s), then fails with the
    system's "authentication required" error.
  - macOS: every item is evicted while locked; the extension answers "not
    authenticated" to a fetch; Finder shows the sign-in prompt, which opens
    the app's unlock; after the unlock the extension tells the system the
    error is resolved and the open goes on.
  - Linux: the open waits up to 30 s while the app's unlock window shows,
    then fails with "permission denied". Kept chunks are sealed under the
    unlocked session's key, so nothing is read before the unlock.
  - Android: the provider throws `AuthenticationRequiredException` with the
    unlock screen's intent; the Files app shows an Unlock button.
- At the lock, on Windows and macOS, every downloaded copy leaves the disk,
  pinned ones too: each hydrated placeholder is dehydrated
  (`CfDehydratePlaceholder`), each item evicted (`evictItem`). Dehydrating
  only rewrites the placeholder, so it is quick even for many files. A file
  open in a program at the lock is dehydrated as soon as it is closed
  (Windows refuses meanwhile; the app tries again every 10 seconds), and
  the app's notice says which files are still open. A file with a change
  not yet committed is sealed into the staging first (Saving while locked,
  below), then dehydrated.
- Pins survive the lock: each pinned file is also kept as sealed chunks in
  the app's storage folder (the sealed cache Linux and Android use),
  checked by hash like any chunk. At the unlock the app hydrates every
  pinned placeholder from those chunks before anything else, with no
  download, offline too. The pin itself stays on the placeholder
  throughout, so Explorer and Finder keep showing the file as kept.
- What is left on the disk while locked: names (placeholders, Windows and
  macOS), sealed chunks and sealed staging. No file's bytes in plaintext.
- Names while locked. Windows and macOS keep the placeholders, so names are
  on the disk whether locked or not (Threats). On Linux the tree is held in
  the app's memory only and stays listed while locked; after the app
  restarts it lists nothing until the first unlock. On Android, if the
  process was ended, the root shows "Unlock Commonty" and lists nothing
  until then. Nothing new is written to disk unsealed for this.
- Saving while locked: a file changed or dropped in while locked is staged
  and taken in at the next unlock, sealed to the account as saving while
  locked already is (app.md); Photos imports wait for the unlock. On
  Windows and macOS such a file is moved into the sealed staging and its
  placeholder dehydrated, so it does not stay in plaintext either.

## Offline

- Listing works offline: everything comes from the device.
- Kept and pinned files open offline. Any other file fails at once with the
  system's "offline" error (Windows' network-unavailable status, macOS'
  server-unreachable error, Linux's "input/output error", Android's
  `FileNotFoundException` with the reason), and the app's notice says it
  needs the boxes. Nothing hangs.
- Changes made offline are staged and committed when the boxes are back;
  if another device changed the same file meanwhile, the second version is
  kept beside it as a conflict.
- Status shows what waits to upload, in the app and where the system shows
  sync state.

## Names across systems

Storage names are bytes with `/` between folders; each system forbids
different things. The core maps them, reversibly, the same way on every
device:

- Windows: `< > : " | ? *`, control characters, trailing dots and spaces,
  and the reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`,
  `LPT1`-`LPT9`, with any extension) are shown with the character replaced
  by its full-width form, or a trailing `_`, and mapped back on the way in.
  Names over 255 UTF-16 units are shortened with a short hash.
- Two names that differ only by case on a system that ignores case
  (Windows, macOS by default): the later shows with "(2)"-style suffix,
  as Photos' duplicates do.
- Not valid UTF-8: shown with replacement characters and a short hash,
  read only until renamed.
- Never a path that climbs out: `.`, `..`, empty parts and backslashes in a
  stored name are refused when the tree is built (a hostile member of a
  shared space cannot plant one).

## Speed

Each a test, against the slow fake network the walk uses.

| Measure | Target |
| --- | --- |
| Listing a folder of 10,000 files, the drive's own answer | under 100 ms |
| Listing the Photos folder of 50,000 entries | under 500 ms for the drive's answer, with no chunk read |
| Properties and thumbnails of a listed folder | no original read; thumbnails from the device's tiles or one pack read a month |
| First byte of a file not on the device, boxes in the house | under 200 ms |
| A video opened from the folder starting | under a second anywhere (storage's target) |
| A save returning to the program | as fast as the disk; the upload follows |
| The app's window while 50 files download through the drive | no frame over 16 ms |
| A device back after a week away | placeholders caught up within seconds of the sync |

## Threats

| Threat | Met by |
| --- | --- |
| Other programs of the same user read the folder | Inherent to a drive: what is in it is the person's files, as in any folder. Only that user: Windows ACLs on the sync root to the user alone; FUSE mounted without `allow_other` and 0700; macOS' per-program prompt for another program's File Provider folder where the system gives one; on Android only the system can call the provider and each app gets only what the person picks. Unlike Developer settings there is no per-program question. The drive is on by default, with a switch in Settings, This device (David, 2026-12-20) |
| Hydrated or pinned files read from a stolen laptop | Locked: on Windows and macOS every downloaded copy, pinned ones too, is dehydrated or evicted at the lock, and pins are kept as sealed chunks only. Unlocked: Windows and macOS hold opened and pinned files in plaintext (the systems require it), protected by the user account and BitLocker or FileVault; the app's status warns when the disk is not encrypted. Linux and Android keep only sealed chunks |
| A file opened while the app is locked | Every system asks to unlock first; no system hands out a byte while locked (Locked) |
| Names readable on disk | Windows and macOS placeholders hold names (never keys or content). Linux and Android write no names unsealed |
| A box serves altered or old data | Every chunk checked against the signed manifest's hash and key commitment before a byte is served; heads and epochs never go back (storage, Anti-rollback); a bad box goes to the back and the next is tried; none good, the read fails |
| A placeholder made from a lie | Placeholders come only from the signed catalog and the Photos records the device checked, never from what a box says outside them |
| Kept chunks changed on the device's disk (Linux, Android) | Named by their hash and checked on every read, as any chunk from a box |
| A hostile name in a shared space (`..`, reserved names, case clashes) | Refused or mapped when the tree is built (Names across systems) |
| A hostile file in a shared space or dropped into Photos | Served as bytes only; the import's readers are the bounded ones Photos already has |
| A program pretends to be the macOS extension, or the app | The XPC connection is checked by code signature at both ends; the extension holds no key |
| Another app calls the Android provider | Only the system may (`MANAGE_DOCUMENTS`); apps get documents the person picked, through the system; a document's id is its own, never a path, never used again, bound to what it stands for (an own file's line of saves, a space file's version, a folder's files, a new file's own commit) and failing closed, and grants on it are revoked when the file or folder goes or another takes its name |
| Ransomware deletes or encrypts through the folder | History keeps every version and deletions are restorable; nothing from the folder deletes for good; mass deletions stop and ask (Changes both ways) |
| An indexer or scanner downloads everything | Hydration only on read; metadata and thumbnails without downloads; Windows' own notice lets the person block a program; head reads fetch one chunk |
| A view-only member changes a file anyway | The edge refuses the write; the change stays local and marked |
| A revoked device keeps kept files | Same as today for anything it held (storage, Revoking); the app clears the drive's cache and placeholders when the device finds it was revoked |

## Dependencies

David's rule: libraries only where security-critical or unavoidable, and
each new one goes to David before it is added. Each row lands in
`docs/internal/dependencies.md` with its PR.

- Windows, approved (David, 2026-12-20): no new crate. The `windows` crate already in the tree (0.62)
  gains features: `Win32_Storage_CloudFilters`,
  `Win32_System_CorrelationVector` (the callbacks' types),
  `Win32_Storage_FileSystem`, `Win32_Security` (the sync root's ACL),
  `Win32_UI_Shell_PropertiesSystem` and `Win32_System_Com` (the thumbnail
  handler as a COM server in the app),
  `Storage_Provider` (registering the sync root with Explorer) and
  `implement` (COM objects; `windows-implement` and `windows-interface`
  are already in `Cargo.lock`). Approved with step 4 (David, 2026-12-21):
  `Win32_System_IO` (every Cloud Files call that dehydrates, hydrates,
  pins, updates or converts, and the folder's watch),
  `Win32_System_Threading` (a caller's user for the mass-change guard, the
  watch's event), `Storage_Search` (the folder as a `StorageFolder`, which
  registering takes) and `Storage_Streams` (the sync root's context).
- macOS, approved (David, 2026-12-20):
  - `objc2-file-provider`, the File Provider bindings from the same objc2
    family the app uses already (block2, objc2-foundation), for the
    extension and the app's side. The alternative is writing the extension
    in Swift (no crate, a second language and toolchain in the Mac build).
  - Not a crate: a team-signed extension may be required (Open, 1).
- Linux, approved (David, 2026-12-20):
  - `fuser`, pure-Rust FUSE (MIT), mounting through the system's
    `fusermount3` without libfuse. The alternative is our own FUSE protocol
    code over `/dev/fuse` (about 25 operations of a stable kernel ABI, with
    `libc`, already in the tree): more code of ours on the path where a bug
    loses writes. Its tree is listed in the PR.
  - Not a crate: the `fuse3` package at run time (for `fusermount3`), added
    to the .deb and .rpm dependencies; the AppImage cannot carry a setuid
    helper, so it uses the system's and says so when it is missing.
- Android: no new library. The provider is Kotlin in `app/android`
  (platform API only, no AndroidX), calling Rust through `jni`, already in
  the tree.
- Shared: none. Metadata comes from the Photos records (`core/photos`'s
  own readers), names and plans from storage.

## Tests

Most of the drive is the shared core, tested the same on every system; the
platform layers are tested on GitHub's Windows and Mac runners, in a Linux
VM test, and on the Android emulator the app's tests already start.

The core (`core/drive`, unit and property tests):

- Eviction respects pins: random sequences of opens, pins, unpins, budget
  changes, commits and failed uploads never evict a pinned file, a file
  with a change not yet Stored, or an open file, and stay within the
  budget whenever what is pinned fits.
- The tree from a catalog and a library matches the app's Files and Photos
  screens exactly (same filter, same names).
- The difference between two trees, applied to the first, gives the
  second; any order of signals ends at the same tree.
- Name mapping is reversible on each system's rules, and no stored name
  yields a path outside the folder (property test with hostile names).
- A save on top of an old version becomes a conflict beside the file;
  never an overwrite.
- Photos mapping: each folder action gives exactly the library change in
  the table, and never a deletion of bytes (Dedup's rules).

Through the app, on each system:

- Opening a placeholder never blocks the UI: with the network slowed to
  3 s a chunk, 50 files opened at once through the drive while the walk
  draws Files and Photos: every frame under 16 ms, Files answering under
  100 ms. The same with the client held by a sync and the Photos writer
  held: listings still answer within their targets.
- No callback takes the client or the device's state lock (checked by an
  instrumented lock in test builds).
- Listing the folder and reading all exposed metadata reads zero chunks
  from the boxes (requests counted per box).
- A partial read fetches only the chunks covering it; a video seek fetches
  only ranges near the new place.
- A box serving a changed chunk: the read falls back to the next box; with
  every box bad, the read fails and no wrong byte reaches the program.
- Offline: kept and pinned files open; others fail at once with the
  system's offline error.
- Locked: listing works; opening any file, kept or pinned, asks to unlock
  (each system's way) and succeeds after it; at the lock every hydrated
  file leaves the disk, pinned ones included (Windows, macOS), and at the
  unlock the pinned ones are back with the network off and no chunk read
  from the boxes.
- A file changed on another device updates the placeholder (dehydrated, or
  downloaded again when pinned) within seconds of the signal; a file
  changed both here and there ends as two files, one marked as a conflict.
- Read-only space: every write path refused by the system's own means; a
  forced change kept local and marked.
- Photos: rename, delete (to Trash, then put back), move out, move into
  Files, drop in (an import, deduplicated), each reflected in the Photos
  window; a rename on another device renames the file here.
- Mass delete: 300 deletions in a minute stop and ask; "Put them back"
  restores them.
- Editors' save by rename keeps one file with its history (LibreOffice,
  vim, Word's pattern scripted).

## Build plan

One PR each, in this order. Each updates this page's Built and not yet,
`docs/internal/dependencies.md` where it adds anything, and photos.md's
"What a device keeps" table (the drive's cache is a new line there).

1. Storage for the drive: rename and move as one change, saving on top of
   a known version (conflict otherwise), empty folders, range reads of a
   Photos original, staging for big saves while the client is out.
2. The drive core (`core/drive`): tree, names, differences, pins and
   eviction, staging, Photos mapping, mass-change guard, with its tests.
   Settings, This device: the drive on or off (on by default), "Keep
   recently opened files"; the Files screen's "Keep on this device" and
   what is kept.
3. Linux (FUSE): first, since it runs in the VM tests and exercises the
   whole core with the fewest system rules.
4. Windows (Cloud Files): first, the proof that Explorer reads photo
   properties from a placeholder never hydrated; then the sync root,
   placeholders, partial hydration, pins and their sealed copies, the
   lock's dehydration, the watch for changes, read-only spaces, the
   thumbnail handler.
5. Android (DocumentsProvider): proxy file descriptors, thumbnails,
   unlock by intent, notifications of changes.
6. Photos folder on Linux, Windows and Android: names, metadata per system
   (Windows' property store, xattrs, document metadata), the edits table,
   imports by drop.
7. macOS (File Provider), last, and only once David has decided on signing
   (Open, 1): first, the proof that Spotlight takes photo attributes from
   an item never downloaded; then the extension, XPC to the app,
   thumbnails, Keep Downloaded, eviction at the lock, the Photos folder's
   Spotlight attributes.

## Open

For David:

1. macOS signing. File Provider extensions may load only when signed in a
   way that needs a paid Apple developer account (the app is signed ad hoc
   today). Checked before macOS is built (David, 2026-12-20); the answer
   goes to David, and macOS waits for his decision: pay, the nonprofit
   waiver, or macOS without the drive in version one.

## Built and not yet

Built:

- Step 1, storage for the drive (What storage needs for it):
  - Renames and moves as one change (`Client::rename`, `rename_folder`):
    the new name points at the same chunks, the old one is deleted in the
    same log record, and a folder with everything in it is one record. The
    new name's history reaches back through the old one; a rename onto an
    existing file is a new version of it, so editors' saves by rename keep
    one history.
  - Saves on a known version (`put_on`, `put_reader_on`, `rename_on`): a
    name that moved on gets the new bytes beside it as a conflict.
  - Empty folders (`make_folder`, `folders`, `delete_folder`): an entry of
    their own that syncs, merges and deletes like a file, restorable.
  - Names with `..`, `.`, empty parts, backslashes or NUL refused by every
    drive write (`safe_name`, for the tree too).
  - A Photos original read by range from its kept form (`kept::Original`):
    a streamable video's index rebuilt in memory and only the media covering
    the range read; Lepton decoded whole once.
  - Big saves staged while the client is out (`staging.rs`): sealed to the
    account's inbox key segment by segment, never plaintext on the disk,
    whole only once finished, taken in with the inbox as a save on their
    base (`take_staged`).
  - Tests: core/storage/store/tests/drive.rs (a crash at every step of a
    rename, conflicts across two devices, the hostile-name threat, staging
    across a quit), core/photos/core/tests/range.rs and the Lepton test
    (property tests against the original's bytes).

- Step 2, the drive core (`core/drive`), with no system calls of its own
  and tested the same on every system:
  - `tree`: the folder from the catalog's listing and folder entries, the
    spaces' listings and the Photos records (the person's own library, not
    hidden, not in Trash), with the Files screen's own filter
    (`tree::shows`, which the app's Files listing now uses too). A space's
    folder read only at Read and Comment, and fixed; an own folder with a
    space's name shown as "<name> (mine)"; same-named photos as
    "IMG_0001 (3fa2).JPG", the first taken keeping the name; the date taken
    as both times, and each photo's metadata on its node. Swapped in whole
    (`Shared`): a listing takes the pointer only.
  - `names`: each system's rules (Windows' forbidden characters to their
    full-width forms, trailing dots and spaces, reserved names; 255 UTF-16
    units on Windows and macOS, 255 bytes on Linux and Android, shortened
    with a short hash; names not UTF-8 marked and read only), clashes
    settled with "(2)" in stored order, every shown name mapped back
    through its folder; climbing parts refused when the tree is built.
  - `diff`: what to tell the system, in batches: deletions deepest first,
    then changes, then creations shallowest first.
  - `cache`: least recently opened first within the budget, or while the
    disk has under a tenth free; never a pinned, unsaved or open file; the
    budget shared with the other recent caches (`set_others`), pinned files
    counting against neither; a pin that does not fit says how much is
    pinned and free; a pinned folder pins what comes later; what leaves the
    tree leaves the device, pinned or not; the lock's plan on Windows and
    macOS and the pins to put back at the unlock.
  - `stage`: changes recorded as the platform layer sees them, committed
    from their net effect once the folder is quiet (2 s): saves on the
    version they began from, renames and folder renames as one change, an
    editor's save by a temporary file (LibreOffice, vim, Word) as a new
    version of the original, cross-space moves as a copy and a delete (a
    copy only out of a read-only space). Litter stays on this device; links
    are refused; every write in a Read or Comment space is refused, at
    recording and again before any call.
  - `store` and `client`: the `DriveStore` trait, on the storage client for
    the person's own files (`put_reader_on`, `rename_on`, `rename_folder`,
    `make_folder`, `delete_folder`, `restore`); `MemStore` with storage's
    rules for the tests.
  - `photos`: each edit in the Photos folder as the one library change in
    the table above; none deletes bytes.
  - `guard`: over 200 deletions by one program, or by all programs
    together, in five minutes holds them and asks; deletions wait 60 s before committing, so
    a fast burst is held whole, and those committed before the question are
    restored by "Put them back"; rewrites go on and are reported.
  - The app keeps the settings ("Files in the file manager", on by default)
    and the pins, sealed in the device's folder (`drive/pins`, under a key
    sealed to the device key), held while unlocked and dropped at the lock;
    the `drive` command answers what is kept and "Keep on this device".
  - Tests: core/drive/tests (the tree against the Files screen's filter,
    spaces and Photos; names reversible with hostile names, a property
    test; differences applied and any order of signals, property tests;
    eviction against pins, a property test; the editors' saves; conflicts
    on an old version; read-only spaces; mass deletions held and put back;
    the Photos edits; the same plans on the real client; listing 10,000
    files under 100 ms and the Photos folder of 50,000 under 500 ms with
    nothing asked of storage).

- Step 3, Linux (`app/tauri/src/drive/`, `fuser` with no libfuse):
  - ~/Commonty mounted through the system's `fusermount3` for this user
    only (no `allow_other`, the top 0700), auto-unmounted where
    fusermount3 can; a dead mount from a crash undone first; refused with a
    reason when ~/Commonty holds files of its own or fusermount3 is
    missing (the `drive` command's `status`: `no-fuse`, `not-empty`). On
    while the switch is (on by default); added once to GTK's bookmarks and
    KDE's places (only when KDE's file exists) and taken off when turned
    off. The .deb and .rpm depend on `fuse3`.
  - Names and attributes answered on the session's thread from the tree
    (swapped in whole after each sync and unlock, with every own file's
    plan) and the stage's overlay (`Stage::staged`, `staged_in`), never the
    client or the device's state; opens, reads and writes on threads of
    their own.
  - Reads by plan (storage's `FilePlan::chunks`, `sealed_chunk`,
    `open_chunk`), only the chunks covering each read, each held to its
    name before a byte is served; fetched once for all who ask, two chunks
    read ahead while a program reads in order; a 20 s deadline a call. The
    kernel keeps its pages while the version is unchanged. What is fetched
    is kept as sealed chunks by name in the storage folder, found again
    after a restart by the plans, evicted within the budget, which is
    shared with Photos', Movies', the map's and Git's recent caches.
  - Writes to a sealed scratch (blocks sealed under a key in memory, what
    was not written read from the stored version), recorded with the stage
    on the version the handle opened at (`Stage::wrote_on`), held from
    committing while open (`hold`, `unhold`). Each closed file is sealed as
    a staged save (storage's staging) so a quit loses nothing; staged saves
    from before a quit are taken in at the first unlock
    (`take_staged_named`). The worker commits with the client lent, the
    stage held only to take the calls and to settle them (`Stage::take`,
    `Batch::run`, `Stage::finish`); a change recorded meanwhile stays.
  - Read-only spaces and nodes 0444/0555 and EROFS on every change; links,
    hard links and device files refused; litter local; the mass-change
    question told to the window and answered with the `drive` command.
    `user.commonty.keep` sets and clears "Keep on this device"; every other
    attribute is read only.
  - Locked: listing from memory; an open waits up to 30 s while the unlock
    window shows (event `commonty-drive`, `{unlock: true}`), then EACCES;
    a new file may be written while locked and is staged sealed. After a
    restart the folder is empty until the first unlock. Offline: kept files
    open, others fail at once with EIO and an `offline` notice. After each
    sync the kernel is told only what changed (`inval_entry`,
    `inval_inode`). A revoked device's kept chunks go.
  - Tests: app/tauri/src/drive/fs_tests.rs (handlers called directly on
    the real storage client with boxes in memory: listing and metadata
    read no chunk, partial reads, a bad box and all bad, kept chunks
    changed on disk, offline, locked, a change elsewhere invalidating only
    it, a conflict on a moved version, view-only spaces, mass deletion put
    back, vim's and LibreOffice's saves, hostile names, no call waits on a
    held client, 10,000 names under 100 ms, no plaintext or names on disk,
    a save while locked taken in after a quit, the bookmarks, and a real
    mount where /dev/fuse is).

  - Spaces: each family or organisation the person is in shows under Files
    at their rung on its Files (Write and above writable, else 0444/0555
    and EROFS), read again on the worker every two minutes (the users
    service, each shared namespace opened): a reader per file, read by
    range through its shared file chunk by chunk, kept sealed and pinned
    like the person's own (a grant taken back takes its pins and chunks);
    each file carries its version (its length and chunks), so a save over
    another member's newer one goes beside it as a conflict; writes, renames and
    deletions through the space's own content, a move between a space and
    the person's own files as a copy and a deletion. A name two of a
    space's shared folders hold is shown by neither. The calls keep the
    batch's order across the two stores (`Batch::run_where`): one put off
    puts off every later call touching its roots, so a space away or
    refusing never holds up the own files, and a refusal stays on this
    device, marked. The readers go at the lock and a revocation and come
    back only from a reading of the new sitting.
  - The real mount in CI: the app workflow's linux job runs the drive's
    tests on an Ubuntu runner with FUSE, the kernel mount required: a
    round trip through the kernel (listing, reading, writing, truncating and appending, renaming,
    a folder made, a deletion, links refused), the unmount, the commit,
    and the mount again. It found the kernel's O_TRUNC sent as an open and
    a size set apart: a handle's first write now goes over the file as it
    is then, never as it was at the open.
  - The space store (`space.rs` in the core, the app's namespaces opened
    through its shared-content session) tested on real shared content
    (core/accounts/keys tests, drive_space): a Write member's files made,
    renamed and deleted land and the owner reads them; saves on an old
    version land beside as "(conflict)" and "(conflict 2)"; a Read
    member's save and deletion are refused by the content itself.
  - Saves made while locked: the unlock's own pass takes the inbox and the
    staged saves left from before (`take_inbox_items`, then the drive's
    leftovers); the drive commits its own in order with the renames around
    them, so a stored file changed and renamed while locked is one file
    with one history.
  - The walk's DriveDownloads step: 50 files read through the drive's
    handlers at once, the boxes answering 3 s a chunk, while the window
    draws on the Files screen; judged on the drive's listing (all 50, under
    100 ms) with the reads still waiting, the frame gaps said (as the walk
    does for PhotosScrollLoad: they are the machine's).

- The screens, to David's mockup (2026-12-20, "B Quiet" and "Settings one
  column"):
  - Files has a sidebar (the kit's `c-sidebar`, for other apps' sidebars
    later): New (a folder), My files, Recent, Shared with me, the spaces,
    Kept on this device with its size, Trash, the sync errors ("1 sync
    error · Show"), Files settings, and the account's storage meter. No
    status column: a file here shows nothing, one online only is greyed, a
    kept one carries a pin, and only syncing (a thin bar and its percent),
    "Waiting to upload" and "Sync error" with Retry speak on the row;
    Conflict and View only stay pills. A right-click menu (Open, Keep on
    this device or Free up space, Retry, Rename, Delete) and the pane beside
    the list (Keep on this device, size, changed, a sync error with Retry, a
    pin that does not fit, a view-only copy with Save to my Files, a
    conflict's two versions each renamed or deleted). Renames, deletions
    asked in the row, new folders, and Trash with Put back, on storage's
    own (`Client::deleted`, `restore`).
  - Settings is one column with its own sidebar, "Back to <app>" at its
    top. This device starts with Files: the drive's switch (turning it off
    asks in its row), "Space for recent things", the room kept and recent
    things take, and what is kept, each with Free up space.
  - One budget for recent things (`recent.rs`): "Space for recent things"
    drives the drive's cache and Photos', Movies', the map's and Git's; the
    old "Keep recently viewed" is read once as its value unless it was
    still the old default (200 MB).
  - The drive's notes (`drive_notes.rs`), said by each platform layer and
    drawn by the page: the first run (in the file manager; needs fuse3;
    allow in System Settings), a mass deletion held (a banner on every
    screen: Put them back, Delete them asked again in place), syncing,
    waiting and failing files, a file opened offline ("needs the boxes"),
    a change refused in a view-only space, a file that is not a photo, files
    still open at the lock, and a file opened while locked (the locked
    screen names it: Unlock and open). Linux's notices (`Notice`) go
    through them: Unlock, Offline, Refused (a sync error with its reason),
    the mass-change Question (answered with its `upto`); its status gives
    the first run (`no-fuse`, `not-empty`, or mounted and not said before on
    this device). Answers go to the layer (`mass_answer`, a kick of the
    worker for Try again and Retry, the folder opened for Open folder) and
    to any other layer's hook (`drive_notes::on_answer`).
  - Tests: the app walk (Files' sidebar, the quiet states, Retry, right-click
    Keep and Free up space, the pane's switch, a pin too big, rename,
    delete, Trash and Put back, a new folder, the mass deletion both ways,
    the first run, the other notes, Settings in one column with Back to
    Files, the one budget, Free up space there, the locked screen naming a
    file; Files and This device drawn under 100 ms on an 800 ms network);
    the settings' move to one budget; Trash in storage.
  - Finished for PR 388: the Linux layer says syncing (a staged file's
    upload by how much of it the store has read, a pinned file's download
    by chunk), waiting to upload (each closed change not committed) and
    view only (a change refused at once in a space the person may only
    view, and one the edge or a rung taken back refused, kept here) through
    `drive_notes`. "Free up space" (the Files screen, Settings, or the
    `user.commonty.keep` attribute off) takes the file's kept chunks off the
    disk at once; a file open or with a change not committed keeps them
    until that ends, and the worker's next turn takes them (`Fs::free_up`,
    `freed_later`, `Cache::freed`). Settings' and Files' "Kept on this
    device" list every space's kept files and one's own together, each
    freed in its own root. The Files screen renames, deletes and makes
    folders in a space the person may write in, through the drive's space
    store (`commonty_drive::space`, the same the folder commits through,
    opened on the app's shared content by `drive/content.rs`), and in a
    space they may only view is refused with the view-only note. A move out
    of a view-only space in the folder is the copy the stage plans; only a
    move within it is refused at once. Inside Files the header searches
    files ("Search files"). Tests: free_up_space_takes_kept_chunks_off_now_or_when_closed_and_committed,
    rows_say_waiting_syncing_and_view_only, a_pinned_download_says_its_percent,
    the_files_screens_space_changes_go_through_the_space_store,
    a_move_out_of_a_view_only_space_is_a_copy,
    kept_lists_every_space_and_ones_own, and the walk's FilesSpace* steps,
    FilesSettings with both roots, SettingsFreeUpSpaceSpace and FilesSearch.
  - A store saying "not now" (a first device's log: the users service busy,
    a recovery commitment pending, a shared file still being protected,
    767 times in a row) is asked again after growing pauses (`retry.rs`:
    2 s doubling up to 5 minutes, half to all of each by chance), each root
    on its own (`Batch::hold`), at once only when something changed (a
    sync, an unlock, the network back); its changes stay staged and show as
    waiting. The three refusals are the same "not now" to the drive: a
    shared file still being protected is not told apart from a busy service.
    Tests: a_store_saying_not_now_is_asked_after_growing_pauses (each of the
    three over a simulated hour), a_space_in_its_pause_holds_up_only_itself.
  - A change made in a space while it could not commit is staged like one's
    own (staging.rs `space_path`): the client passes it over, and after a
    restart the drive finds it by its space, path and base
    (`Client::staged_spaces`, `read_staged`). Test:
    a_spaces_staged_save_is_the_drives_after_a_restart.
  - Linux: the worker holds each root in its pause and does no pass while
    only paused roots have changes (no snapshot, so nothing kicks it again);
    a sync or the boxes answering again ends the pauses. A space's closed
    change is staged like one's own while it waits; after a restart and
    the unlock it is read back (`Fs::restore`) and in the folder again once
    the space is listed (`record_restored`), committed as before. Locked
    since the app started, a folder of files is never listed empty: the
    unlock window shows and the call waits as an open does, then EACCES.
    The Files screen lists the files changed here and not sent yet, as
    waiting, and says "No files yet" only once the list is read. Tests:
    a_file_put_in_a_space_with_its_boxes_away_waits_and_outlives_a_restart
    (each of the three refusals over a simulated hour), the walk's
    FilesQuietStatus and FilesErrorPane (an unsent file listed, then gone
    once sent) and FilesEmpty (a new account, unlocked: "No files yet").

- Step 4, Windows (Cloud Files; `app/tauri/src/drive/windows.rs` the layer
  and its `Surface`, `cf.rs` the Cloud Files calls, `win.rs` what needs no
  system call; what every layer holds the same way is `local.rs`, and the
  worker is the one Linux and Android use, `worker.rs`):
  - %USERPROFILE%\Commonty registered with Explorer
    (`StorageProviderSyncRootManager`: the navigation pane, the app's icon,
    partial hydration, every placeholder made by the app, pins allowed) at
    the first turn with the switch on, and taken off when it is turned off;
    the folder's ACL one entry, the user's, inherited by everything in it
    and nothing inherited from above.
  - Placeholders from the core's tree, a thousand a call, only what changed
    since they were last made (`win::placeholder_ops`); each carries its
    node and version as its identity, the base a save from it goes on. A
    place with a change of this device's not committed is left alone until
    its commit marks it.
  - Fetches answered from the tree and plans in memory, never the client:
    from the requested block to the end of the chunk it ends in, rounded to
    whole 4 KiB blocks, each chunk checked before any byte of it is handed
    out and handed to the filter as it arrives; the next chunks read ahead
    while a program reads in order; a 20 s deadline; a placeholder behind
    the tree serves no byte of another version. Offline fails at once with
    the network-unavailable status, every box bad with the unsuccessful
    status, locked waits 60 s for the unlock window and then fails with
    authentication-required.
  - Pins: Explorer's "Always keep on this device" is "Keep on this device"
    (the watch sees the attribute), its "Free up space" unpins and
    dehydrates; "Keep on this device" from the app sets the attribute and
    reads it back. Pinned files are fetched whole into the placeholder and
    kept whole as sealed chunks too; other files keep no sealed chunks (the
    system holds them). Eviction by the budget dehydrates
    (`CfDehydratePlaceholder`), a file open now later.
  - The lock: plans and keys go at once; on the worker every hydrated
    placeholder is dehydrated, pinned ones too (the pin set aside for it and
    put back), a change not committed sealed into the staging first and its
    placeholder dehydrated back to the version it carries (a new file made a
    dehydrated placeholder of no version), files open named on the locked
    screen (`StillOpen`) and tried again every 10 s and when one closes. The
    unlock puts every pinned file back from its sealed chunks before
    anything else, with no box asked.
  - Changes from the folder: `ReadDirectoryChangesW` on the folder, the
    delete and rename callbacks (which refuse the top folders, a space's
    folder and a read-only space, and note the caller), a full rescan when
    the watch overflows. A changed file is copied into a sealed scratch
    once no program writes it and recorded on the version its placeholder
    carries (or the one the drive last put there, when a program replaced
    the file whole); a file made and moved before the watch was read (an
    editor's temporary file put in place) is recorded where it was made,
    then the move. The worker commits through the shared commit and marks
    each committed copy in sync with its new version, or, when the save met
    a newer version and became a conflict beside it, makes it that newer
    version. Litter stays local; links and other reparse points are refused
    and told; a forced change in a read-only space stays on this device,
    told as view only.
  - The mass-change guard is the core's, with callers known by the image
    the kernel started them from and their user's SID (never a name the
    process sets); callers the filter shows no process for are counted
    together. "Put them back" makes the placeholders again.
  - Changes from other devices: a changed file's placeholder updated with
    its new identity, its bytes dehydrated if hydrated, downloaded again at
    once when pinned; removed ones deleted when in sync.
  - A file deleted and made again at the same place is a new file: it
    carries no identity until its own commit converts it, and once the
    deletion is committed it goes on no version of the old one (the version
    last put at a place goes when the place leaves the tree) and its pin is
    gone with the path.
  - A revoked device: the sealed chunks and the placeholders in sync go.
  - Found on the way: the filter tells the provider of no delete or rename
    the provider's own process makes (the app never deletes in the folder
    but its own placeholders), and a write to a read-only placeholder is not
    refused by its attribute, so a read-only space's guarantee is the delete
    and rename callbacks plus every change kept local. Names: two names are
    one on Windows when each character's one simple capital matches
    (`names::upcase`, Unicode's simple mappings); checked against NTFS on
    the runner for every character with a case, NTFS keeps some apart that
    this rule joins (µ, ı, ſ, ς, ǅ, newer Georgian and Cherokee small
    letters and others), which then show with a "(2)" — never two names NTFS
    would take for one.
  - Tests: app/tauri/src/drive/win_tests.rs on a real sync root on GitHub's
    windows-latest (listing and Explorer's columns read no chunk; a partial
    read fetches the covering chunks only; a bad box falls back and all bad
    fail with no byte on the disk; offline; locked waits then fails and goes
    on after the unlock; the lock dehydrates everything, pins included, and
    the unlock restores pins with the boxes offline and no read; a change
    elsewhere updates the placeholder; a new file committed and marked in
    sync; a conflict on a moved version; Word's save by rename; litter; a
    read-only space refuses delete and rename and keeps any change local,
    told as view only; a mass delete held and put back; hostile names
    mapped;
    no call waits on a held client; the ACL; links refused; Explorer's pin
    and Free up space; a file made again where one was deleted takes no
    identity or pin of it; a revoked device; 2,500 placeholders in batches;
    a photo never downloaded carries its date taken as its times, sorting
    by date reads no chunk and Explorer shows no Date taken for it, and a
    downloaded JPEG's Date taken and Camera model come from its bytes) and
    win.rs's own (identities, fetch ranges, whole blocks, batches, places
    both ways, read-only refusals, programs), which run everywhere.
  - The worker's notices go through the drive's notes (`drive_notes.rs`)
    as Linux's and Android's do: files still open at the lock (the locked
    screen's "Still open"), the unlock putting pinned files back ("Putting
    kept files back: 3 of 12"), syncing, waiting, sync errors and view only
    on the Files rows, the mass-change question.

- Step 5, Android (`app/tauri/src/drive/android.rs` and `provider.rs`,
  `app/android`'s `DriveProvider.kt` and `Drive.kt`; platform API only,
  through `jni`):
  - The worker shared with Linux and Windows (`worker.rs`: commits, staged
    saves, spaces, pins and eviction, the questions); each system shows the
    folder its own way (a `Surface`: the FUSE mount on Linux, the Cloud
    Files sync root on Windows, the provider on Android). The drive's
    answers (`fs.rs`) are the same on Linux and Android.
  - A `DocumentsProvider` in the app's own process, declared with
    `MANAGE_DOCUMENTS`, so only the system calls it. Documents have ids of
    their own (`d:` and 128 random bits; only the top, Files, Photos, a
    space's folder and a Photos entry are fixed), never a path or an inode:
    an id follows its file through renames and moves made through the
    provider, a folder's with everything in it; it goes with the file (a
    deletion through the provider, a file gone after a sync, a revoked
    device) and every app's grant on it is revoked
    (`revokeDocumentPermission`); it is never used again, so a grant never
    passes to a new file that takes a deleted one's name. Each id is bound
    to what it stands for, not its path, and fails closed where nothing can
    be bound:
    - an own file by its line of saves (a save or a rename goes on from the
      version before it; a file made where another was deleted begins anew,
      and a file moved onto the name brings its own line);
    - a space's file by its version, which is its content (shared content
      keeps no line, so another member's save there is another file to a
      grant; this device's own saves carry their ids);
    - a file made through the provider and not saved yet is pending: it
      binds only to this device's own commit of that file, never to a file
      a sync brings to its name;
    - a folder by some of the saved files under it (up to 64). Storage keeps
      nothing of a folder of its own (an own folder is a path its files share,
      plus an empty-folder marker while empty; a space's is only its files'
      paths), so a folder is the same folder while one of those files, or a
      later save of it, is still under it. Emptied of all of them, deleted and
      made again, or with another folder moved onto its name, it is another
      folder. Bound while empty, it takes in only files this device saved
      into it; a file synced into it first makes it another folder;
    - an id kept with no binding (by an older version) is revoked when the
      ids are read in.
    Every lookup checks the id, and every prune after a sync: an id whose
    name holds something else now is refused at once and its grants
    revoked, even between syncs. A file reached through a folder grant has
    its own id, held to the same rule. A rename or move made here keeps every
    id in it. What stays possible: a folder emptied to one file, deleted, made
    again elsewhere and given that file back between two syncs is still the
    same folder to its grant (the grant already reached that file). The ids are kept
    sealed under the drive's key (`drive/docs`) and read in at the first
    unlocked turn; until then the provider lists nothing, so none is made
    twice. A rename made elsewhere (another device, the Files screen) is a
    deletion and a new file here. Rows from what
    the device holds; no write, delete, rename, move or create flag below
    Write, and each refused there anyway.
  - Opening answers a proxy file descriptor
    (`StorageManager.openProxyFileDescriptor`) on the drive's own handler
    thread; each `onRead` reads only the chunks covering it. `rw` and `w`
    write to the sealed scratch on the version the handle opened at, and
    the save commits on close once quiet (a conflict beside it when the
    version moved on). `createDocument` (a free name, "report (1).pdf"),
    `renameDocument`, `moveDocument` and `deleteDocument` (a folder with
    all in it, each file counted by the guard) go through the stage.
  - Locked: listing from memory; any open throws
    `AuthenticationRequiredException` with the unlock screen's intent at
    once. Android starting the process for the provider alone: the root
    says "Unlock Commonty", and its listing asks to unlock. Offline: a file
    not wholly kept fails at once with `FileNotFoundException` and the
    reason. After each sync and at the lock, `notifyChange` on the roots
    and each folder whose listing changed.
  - The guard knows a caller by its uid (`Binder.getCallingUid`), named by
    the packages the system gives for it; a uid with none counts with every
    other such caller.
  - Hooks for the Photos folder: `getDocumentMetadata` answers EXIF date,
    camera, size and place from the Photos records, the summary line shows
    date, camera and size; `openDocumentThumbnail` waits for the tiles.
  - Tests: app/tauri/src/drive/provider_tests.rs (ids of their own, a
    grant never passing to a new file at a deleted one's name nor
    surviving its folder's deletion
    (threat_another_app_a_grant_never_passes_to_a_new_file_at_the_same_name),
    nor reaching a file deleted and made again, or moved onto its name,
    elsewhere (threat_another_app_a_grant_never_reaches_a_file_deleted_and_made_again_elsewhere,
    threat_another_app_a_grant_never_reaches_a_file_moved_onto_its_name),
    a space's file by its version
    (threat_another_app_a_space_files_grant_follows_its_version), ids kept
    with no binding revoked when read in
    (threat_another_app_ids_kept_without_a_binding_are_revoked_when_read_in),
    a pending id never binding to a file synced onto its name
    (threat_another_app_a_pending_id_never_binds_to_a_file_synced_onto_its_name,
    a_file_made_through_the_provider_binds_to_its_own_commit), a folder grant
    never passing to a folder made again or moved onto its name, nor a file
    through it (threat_another_app_a_folder_grant_never_passes_to_a_folder_made_again_or_moved_onto_it),
    a folder kept through a rename and changes inside it
    (a_folder_keeps_its_grant_through_a_rename_and_changes_inside_it), an empty
    folder taking in only this device's files
    (threat_another_app_an_empty_folders_grant_takes_in_only_this_devices_files), a grant
    kept through a rename and new versions saved here or elsewhere
    (a_renamed_or_saved_again_file_keeps_its_grant), ids kept through a
    rename or move and across a restart, listing reads no
    chunk, range reads, rw saves and conflicts, create, rename, move and
    delete, view-only spaces, locked and after the process ended, offline,
    the guard by uid and the shared unknown count, the manifest's
    `MANAGE_DOCUMENTS`), and the emulator walk (tests/android/walk.sh,
    DriveCheck.kt): the same steps through the system's ContentResolver
    and real proxy file descriptors, the root in the Files app, the shell
    refused by the system, nothing listed after the process ended, ids
    following a renamed folder's files and a deleted file's id refused on
    the new file at its name.

Not yet:

- A copy within one store reads and saves the bytes again.
- Windows: the Photos folder's files and the thumbnail handler from the
  grid's tiles come with step 6 (the Photos folder is listed empty and read
  only). Explorer's error mark on a change kept local (a refused write, a
  link) would need the sync root's own item states
  (`StorageProviderItemProperty`), which David decided against for now
  (2026-12-21): the refusal shows in Files as a sync error or view only.
  Files left on the disk in plain because they were open when the drive
  was turned off are logged, with no note of their own on the page yet.
- Android: the switch's state is not known in a process started for the
  provider alone (the root shows "Unlock Commonty" even with the drive
  off, until the app runs); thumbnails wait for the Photos folder (step 6).
- The Photos folder's files on Linux (step 6): it is listed empty and read
  only; the xattrs for photo metadata are written but have no files yet.
- `drive_notes::not_photo` has no caller yet: it is the Photos folder's
  (step 6).
- A folder made from the Files screen in a space shows for the sitting
  only until a file is in it: a space keeps no empty folders.
- macOS compares names without Unicode normalization; two names APFS takes
  for one only by their normalization are not told apart yet.
- Steps 6 and 7.
