# Pages

Status: designed 2026-12-20 from David's product decisions (below). David
approved Loro as the merge engine and quick-xml as a direct dependency the
same day. Only one crate depends on the engine. What is built is listed at
the end; open questions are near the end.

This page covers Pages: a member's notes, documents, wikis and databases,
written alone or together, on any device, online or not, to replace Notion.
It sits on storage (storage.md) for the bytes and keys, shared content
(shared-content.md) and accounts (accounts.md, Access) for sharing, the live
change feed (feed.md) for co-editing, and the app (app.md) for the screens.

## Decided (David, 2026-12-20)

- The name is Pages. Full Notion-style: a block editor with slash commands
  and drag handles; nested pages; databases with table, board, calendar,
  gallery, timeline and list views, relations, rollups and formulas in a
  small formula language of our own; templates; comments; page history.
- Members create pages. Guests see only pages shared with them.
- Permissions are per page and inherited by sub-pages; a page can be shared
  further or restricted. Levels: view, comment, edit, full. Restricting a
  sub-page must really hide it under end-to-end encryption.
- The sidebar's top level: Private, one section per family or organisation
  space, and Shared.
- A page (optionally with its sub-pages) can be published to the public web
  through Commonty's public links.
- Embeds of Commonty Files and Photos. @mentions and assigning notify
  people.
- Not in version one: calendar sync, reminders, AI.
- Export to Markdown, HTML and PDF. Pages do not appear in the Files drive.
- Import from a Notion export, Markdown folders (Obsidian, Logseq), .docx,
  Apple Notes, Evernote and OneNote.
- Android and desktop from the start.

## Goals

- No box, relay or Worker reads a page, a title, a property, a comment or
  who mentioned whom. Every merge happens on the members' devices.
- Typing, opening a page and switching views are instant (app.md; David's
  rule for every front end): a page opens from what the device holds, the
  network behind it.
- Two people typing in one paragraph see each other within a second on one
  network and two across homes (feed.md, What it must show).
- Editing offline for weeks merges without losing a keystroke, and without
  "conflicted copy" pages.
- A 10,000-row database scrolls, sorts and filters without a stutter on a
  mid-range Android phone.

## Merge engine

Every merge happens on devices: boxes store sealed blobs and cannot merge,
so the engine has to be a CRDT whose updates merge in any order, any number
of times, with no server deciding anything. This is security- and
data-loss-critical code (a merge bug loses or corrupts what people wrote,
and every update is parsed from another device), so it is one of the few
places David's rule allows a library (feedback: libraries only for security
or data-loss-critical code; each one approved by David).

### Candidates

Measured or read on 2026-12-20; commit counts are the last twelve months on
the main repository.

```
                 yrs (Yjs in Rust)     Loro                   Automerge
version          0.28.2 (2026-11-19)   1.21.2 (2026-12-19)    0.13.0 (Rust; JS 3.x)
licence          MIT                   MIT                    MIT
crates.io dl     5.9 M (2.6 M recent)  1.7 M (1.0 M recent)   1.0 M (0.4 M recent)
stars            2.2 k (Yjs 23 k)      6.4 k                  6.8 k
commits / 12 mo  ~180, 166 by one      ~350, 231 by one       ~530, spread over
                 person (Horusiath)    person (zxch3n)        4-5 people (Ink & Switch)
bus factor       1 (Yjs JS: 1)         1, a funded company    best: a lab with staff
users            AppFlowy, Proton      Marimo, Latch.bio and  Ink & Switch's own tools,
                 Docs (Yjs, E2EE),     smaller apps; fewest   Patchwork, several
                 JupyterLab, AFFiNE    in production          local-first apps
                 (y-octo); the most
text CRDT        YATA                  Fugue / Event Graph    RGA
                                       Walker
rich text        format items in the   Peritext-style marks   Peritext marks with
                 sequence; Quill-like  with expand rules per  expand rules; block
                 deltas                key                    markers in text
movable list     no (removed)          yes (MovableList)      no (delete + insert)
movable tree     no                    yes (Kleppmann move,   no
                                       fractional order)
out of order,    yes (pending store)   yes (pending)          yes (queued changes)
repeated
history          gc drops deleted      full history,          full history always,
                 text; versions need   checkout any version,  no garbage collection
                 gc off                shallow snapshots
                                       trim it
undo             UndoManager           UndoManager            none built in
signed changes   no                    no                     Ed25519 per change
                                                              (new, keyhive work)
editor bindings  ProseMirror, TipTap,  ProseMirror, CodeMirror ProseMirror, CodeMirror
                 Lexical, Quill,       (loro-prosemirror)
                 BlockNote, Monaco
web side         Yjs (JS) or ywasm     loro-crdt (WASM)       @automerge/automerge
                                                              (WASM)
```

Looked at and ruled out:

- diamond-types: the fastest text CRDT (the Event Graph Walker paper's own
  code), but text only, its last release is 1.0.0 from 2022, ISC, one
  author. Its ideas are already in Loro.
- cola: positions only (we would store the text ourselves), text only, last
  release 2023, one author.
- json-joy: a good JSON CRDT with Peritext, but TypeScript only (no Rust;
  merging would move into the window) and one author with 1,400 of the
  year's commits.
- y-octo: AFFiNE's Yjs-compatible Rust engine, MIT, in production at
  AFFiNE, 0.5. Same model and limits as yrs (no moves), fewer users of the
  crate itself; a fallback if yrs stalled, not a better choice.
- Collabs, cr-sqlite, Electric, Triplit, Ditto: TypeScript only, stalled,
  server-centred or proprietary.

### Benchmarks

Throwaway Rust programs (kept outside the repository), one process per
engine and test, release build, on the laptop (AMD Ryzen 7 8745HX, Linux, through
`lapcap`'s 6 GB scope); memory is live heap from a counting allocator. The
text is the automerge-paper editing trace (josephg/editing-traces: 259,778
single edits that write a 104,852-character LaTeX paper), applied one edit
per transaction or commit, as an editor would. Phones are about 3 to 5 times
slower single-threaded than this laptop; divide time budgets accordingly.

Text: the 104,852-character paper typed edit by edit.

```
                                   Loro         yrs              Automerge
apply 259,778 edits                176-179 ms   3.6-3.8 s        2.4-2.5 s
heap after                         1.2 MB       2.1 MB           38.6 MB
snapshot, full history             223 KB       294 KB (gc off)  126 KB
snapshot, state only               62 KB        218 KB (gc on)   (none: always
                                   (shallow)    156 KB v2         full history)
load snapshot and read the text    0.3 ms       2.9 ms           310 ms, 238 MB peak
  ... one change per 100 edits     -            -                96 ms, 29 MB peak
replay every update from nothing   4.8 ms       -                -
one edit's update                  95 B         16 B             131 B
1,000 edits as one update          10.0 KB      11.0 KB merged   128.9 KB
```

Concurrent offline editing: the finished paper on two devices, 5,000
random edits on each (70% inserts of 1 to 8 letters, 30% deletes), then
each takes the other's.

```
                                   Loro         yrs              Automerge
merge 5,000 remote edits           16.8 ms      16.2 ms          129.9 ms
size of those 5,000 edits          49.7 KB      68.5 KB          561.7 KB
converged                          yes          yes              yes
```

Delivery through storage: the first 20,000 edits cut into 200 updates,
delivered shuffled with every update twice.

```
                                   Loro         yrs              Automerge
400 deliveries applied             2.5 ms       5.5 ms           1,136 ms
same text as the writer            yes          yes, none        yes, no missing
                                                pending          dependencies
```

A database: 10,000 rows of 8 properties; row order as Loro's movable list,
and as a fractional order key per row for yrs and Automerge (they have no
move). Then 500 moves and 500 property edits on each of two devices, and
the same row moved to two places at once.

```
                                   Loro         yrs              Automerge
create                             77-86 ms     59-70 ms         899-927 ms
snapshot                           1,391 KB     9,956 KB         203 KB
                                   (892 KB      (9,432 KB v2)
                                   shallow)
load and read the order            2.4 ms*      62-72 ms         90-96 ms
heap after load                    2.3 MB*      53.6 MB          19.3 MB
merge the other device's 1,000     43-53 ms     12-15 ms         51-53 ms
size of those 1,000                11.4 KB      415.6 KB         481.7 KB
rows in order afterwards           10,000       10,000           10,000
                                   unique       unique           unique
```

\* Loro loads lazily: the rows' maps are decoded when first read.

Pages as a tree: 910 pages three deep. Device A moves page X under Y
while device B moves Y under X; then 300 random moves on each device.

```
                                   Loro                 yrs / Automerge
                                   (movable tree)       (parent per page in a map)
the two-way move                   910 of 910 pages     728 of 910 still reach the
                                   under the root       root: X, Y and their 180
                                                        sub-pages form a loop and
                                                        vanish from the sidebar
300 + 300 random moves             910 of 910, 1.0 ms   487 of 910 reach the root
                                   to merge             (Automerge; each move was
                                                        checked locally first)
```

Moving one row in a list without a move operation (Automerge, delete and
insert, two devices moving r00000 at once) leaves it twice: `r00001 r00002
r00003 r00000 r00004 r00000`.

Typing at the same place at once, "abcd" on one device and "wxyz" on the
other:

```
                                   Loro         yrs          Automerge
forward, both between X and Y      XabcdwxyzY   XabcdwxyzY   XwxyzabcdY
backward (each letter at the       dcbazyxw     dcbazyxw     zdycxbwa
front, as when typing before a                               (interleaved
word)                                                        letter by letter)
```

Formatting "hello world" on two devices at once:

```
case                               Loro              yrs                Automerge
bold 0-5 || "!!" inserted at 5     "hello" bold,     same               same
                                   "!!" plain
bold 0-7 || bold 4-11              all bold          "orld" NOT bold:   all bold
                                                     the second bold
                                                     is partly lost
bold all || unbold 3-8 and         all bold (the     all bold           only "hel" and
"big " inserted at 6               later bold wins)                     "rld" bold (the
                                                                        unbold wins)
link a || link b, same range       link b            link b             link b
bold 0-5 || 3-8 replaced by "p"    "help" bold       "hel" bold         "help" bold
```

Every case converged on all three. Undo (Loro's undo manager): after a
remote edit, undo takes back only the local "world" and leaves the other
device's ">> ".

### What the numbers and tests say

- Moves decide it. Notion is pages in pages and rows dragged about. Loro
  is the only one of the three that moves a page or a row without ever
  duplicating it or losing it in a loop. With yrs or Automerge we would
  write the move operation ourselves, on top of the CRDT, and the measured
  loop (180 pages gone from the sidebar after one pair of moves) shows what
  a naive version does.
- Text is a wash between Loro and yrs, both far ahead of Automerge on
  memory and load time. Automerge keeps every change forever and in memory:
  38.6 MB of heap for one paper, and 310 ms with a 238 MB peak to open it,
  which a phone would feel. Batching changes (one per flush) brings the
  open down to 96 ms, still thirty times Loro's.
- Automerge interleaves backward typing letter by letter, a known RGA
  anomaly that Fugue (Loro) avoids. yrs lost part of a concurrent bold.
- Size on the wire: Loro and yrs send tens of bytes per keystroke; yrs's
  "diff since a state vector" carries the whole delete set (11 KB a time
  here), so updates must be taken from each transaction, not diffed. yrs
  stores maps of maps very loosely (10 MB for the database, seven times
  Loro, fifty times Automerge).
- All three merge out-of-order and repeated updates correctly, which is
  what storage delivery needs.
- History: Loro keeps full history and can trim it (shallow snapshots, a
  62 KB state for the paper against 223 KB with history), check out any
  version and has an undo manager. yrs must turn garbage collection off to
  keep versions. Automerge never forgets and has no undo.
- Cost: Loro brings 29 crates we do not have; yrs 2; Automerge 4 (New
  libraries for approval, below). Loro is also the youngest in production.

### Recommendation: Loro (approved by David, 2026-12-20)

Loro (MIT, 1.21), pinned, behind `core/pages/engine`. It is the only candidate with every
structure Pages needs built in and tested by its authors: rich text with
Peritext-style marks and a Fugue text order that does not interleave, a
movable list for rows, a movable tree for pages and blocks, shallow
snapshots so new devices and phones load state without history, version
checkout for page history, and an undo manager. It was the fastest or near
it on every measure, with the least memory, and it merges updates in any
order, repeatedly, which is how storage delivers them.

Runner-up: yrs. The most used (Yjs's model, behind Proton Docs' end-to-end
encrypted editor, JupyterLab and AFFiNE) and the lightest dependency (2
crates), but no moves of any kind, so we would write and prove a move CRDT
ourselves, plus a measured formatting anomaly, a 10 MB database snapshot
and versions only with garbage collection off. Automerge is the healthiest
project (several funded maintainers, signed changes coming from its keyhive
work) but its memory and load times on large documents, the backward
interleaving, no moves and no undo rule it out for Pages today.

Risks, and what meets them:

- Bus factor: most of Loro is one author's work (231 of its last year's
  commits), backed by a small company. We pin exact versions, read every
  update before taking it, and keep the engine behind `core/pages/engine`,
  so a fork or a switch to yrs changes one crate; our own storage format
  is the signed update and snapshot envelope, never Loro's file layout
  alone.
- 29 new crates, several from Loro's authors. cargo-deny checks them; the
  list is below for David.
- Young in production: fewer users have found its bugs. Our own fuzz
  target feeds mangled updates to it (T6), and convergence tests of our
  own (T10, T11, T12) run in CI on every pull request.
- Format changes between Loro versions: Loro promises its 1.x encoding is
  stable; a version bump is tested against stored fixtures of every
  document kind before it ships.
- Untrusted input: every update comes from another member's device. Updates
  are signed, size-limited, imported into a fork first and swapped in only
  when the import succeeds (T6).

## How Pages uses the engine

- One crate names the engine: `core/pages/engine`. Everything else (the
  app, storage layout, keys, the window) talks to its own types: a `Doc`
  with blocks, rich text, maps, a movable list and a movable tree; an
  `Update` (opaque bytes plus the version range it covers); a `Version`
  (a version vector); a `Snapshot`. Swapping engines means rewriting that
  crate and a converter, not Pages.
- What the rest of the design needs from any engine: updates that merge in
  any order and any number of times; a version vector to say what a device
  has; a snapshot to load without replaying; rich text with marks; maps; a
  list and a tree whose moves never duplicate. Loro has all of these. With
  yrs or Automerge the crate would add the move operations itself (a
  Kleppmann move log over a map, its own Lamport clock), which is most of
  why they rank lower.
- Engine merging runs in Rust in the app, never in the window: the
  window's content policy allows no WebAssembly (`script-src 'self'`,
  tauri.conf.json), and the keys never reach the window anyway (app.md).
  The window sends edits as small commands and gets back what changed
  (Editor, below).
- Peer IDs are not random: each device's peer ID in a document is the first
  8 bytes of `BLAKE3-derive_key("commonty pages peer v1", device key ||
  document id)`. One app instance owns each document on a device, so a
  device never runs two sessions of one document at once. A device takes
  an update only when every change in it carries the peer ID of the device
  that signed it (Threats, T5).

## Documents

- A page is one document: a movable tree of blocks, each block a map
  (type, its properties) holding one rich text where it has text. Turning
  a paragraph into a toggle or a heading changes its type; dragging a block
  is a tree move, so two people dragging the same block leave it in one
  place, and dragging a block into its own child is refused by the tree.
- A database is one document: its schema, its views, a map from row ID to
  that row's property values, and the manual row order as a movable list.
  A row is also a page: its body is its own page document, made the first
  time someone writes in it, so opening a table reads one document, not ten
  thousand.
- A space section's sidebar is one document per permission boundary
  (Permissions and keys): a movable tree of the pages in it, with each
  page's title and icon kept there too, so the sidebar draws from one
  document.
- Comments are one document per page (Comments), apart from the page, so
  that people with comment access can write them without being able to
  write the page.
- Rich text marks and how they grow when typing at their edge: bold,
  italic, underline, strikethrough and colour grow after; code, links,
  mentions and inline dates do not grow. Mentions, dates and inline page
  links are single atoms in the text with their target in the mark.

## Storage and sync

- Each document's updates are stored in its namespace, one object per
  flush: `pages/<doc>/u/<device>/<seq>`, `<doc>` and `<device>` keyed
  hashes so a box learns neither. Each object is sealed with a file key
  wrapped under the epoch key (storage.md, Key hierarchy), padded to its
  Padmé length, and carries, inside the seal, a header signed by the
  device: document, device, sequence number, the version range the update
  covers (read from the engine's blob header) and the access position it
  was written at.
- An edit is in the device's saves (layers-saving.md, `grow`) before the
  window's call returns, whatever a sync is doing. The device sends the
  object, the flush, after 2 seconds without typing, at most 10 seconds
  after its first edit; the next edit begins the next object. Each flush is
  a storage write and a feed signal (feed.md). The journal and the documents
  kept in the app's folder are a second copy, to open from with no box to be
  had; they say of an object storage lacks only that it is still to be sent.
- Live co-editing goes faster than storage. A new feed frame, `live`,
  carries a sealed update or a cursor (at most 16 KB) from a device to its
  box, which passes it to the followers of that space it already lets read
  (the same check as a signal, feed.md, Following) and to the boxes
  interested in that space, which pass it to their own followers; nothing
  is stored and a lost frame costs nothing, since the same edits reach
  storage at the next flush. A device that receives an update whose
  dependencies it lacks keeps it pending (the engine does) and reads
  storage for the gap.
- Compaction. Once a document has more than 200 update objects or 1 MB of
  them, a device with edit access writes a snapshot,
  `pages/<doc>/s/<version>`, signed with the version vector it covers.
  The update objects it covers are deleted 30 days later, so devices that
  were offline and devices checking the snapshot (Threats, T7) still have
  them. Deleting covered objects with Write, rather than Owner, is a
  change to storage's delete tickets (shared-content.md, Who reads and
  writes, rule 6): a ticket class that deletes only objects a newer signed
  snapshot covers. Where the whole does not fit in one object (4 MB, about
  2 MB of text), a device writes what it has added itself since its last
  snapshot, in as many objects as that takes, so each change is stored
  twice at most until the first copy goes. Once a device that wrote in the
  page is removed, whose own objects are refused from then on, each device
  that has its changes writes them into a snapshot in the same way.
- What a device that left had written stays for devices that did not have it
  yet, too: one that never opened Pages, one that joins later, one set up with
  the recovery key or after a forgotten PIN. After a sync each device looks
  once for Pages objects of a device that left, by their names, and writes a
  line with their hashes (storage.md, What a device that left had signed).
  An object is refused as before, and is asked about second: with such a line
  it is read, checked as one signed while that device was listed. When another
  line arrives, what was refused is asked about again. A space's pages need no
  line: its access record says when a device could write.
- A new device reads the newest snapshot and the updates after it. Phones
  read a snapshot without history (Loro's shallow snapshot) unless the
  person opens page history.
- Words written in a block that another device deleted, or joined to
  another, before it had seen them come back: the block with only those
  words, where it was. Each device works that out from the document when the
  page is first read after a start, an unlock or a join, and all come to the
  same block. Its limit: a device that has only a copy without the older
  history leaves the block deleted until one with the whole history has
  brought it back.
- A page made in a page, or moved there, by a device that did not know it
  was deleted stands at the top level of its section, with all that is in
  it. What the deletion had seen in the page goes with it.
- Deleting a page takes it off the list and deletes nothing in it. Each
  section lists its deleted pages, and one put back stands where it stood
  with all that was in it.
- A deleted row or column of a table is in nothing that reads the table,
  and keeps its cells: the table lists what was deleted, and it is put back
  with them. A row deleted on one device and moved on another is deleted.
  An app from before this list shows a deleted row at the bottom of its
  table, and a row deleted there has its cells taken out of the table. They
  are read off the engine's history when it is put back. Once the history is
  trimmed past them the row comes back with its name, if it has a page, and
  its page alone, and the person is told.
- Page history is engine-independent: at the end of each editing session
  (10 minutes with no edit) a device stores a version, the page's state as
  a snapshot, kept by storage's history policy (every version for 30 days,
  one a day for a year, one a month after; storage.md, History). Restoring
  a version is a new edit that changes the page back to it, so it merges
  like any other. The engine's own operation history is trimmed to 30
  days (a shallow snapshot), so a page that is edited for years does not
  grow for years.

## Permissions and keys

The levels are the access ladder (accounts.md, Access): view is Read,
comment is Comment, edit is Write, full access is Manage; the space's owner
keeps Owner.

- A permission boundary is a page whose access differs from its parent's,
  and every top-level page in a section. Each boundary is one
  shared-content namespace (shared-content.md) with its own access record
  thing, MLS key set, epochs and reader key. Every page under a boundary
  that has no boundary of its own lives in that namespace, under its keys:
  a sub-page that only inherits costs nothing.
- Inheriting. A boundary's thing names its parent boundary; whoever
  reaches the parent with a rung reaches the child with it, unless the
  child is restricted. This is a Pages rule in the access record (a
  `parent` on a Pages thing, checked by the users Worker and every device
  as grants are), since a grant on one thing otherwise reaches nothing else
  (accounts.md, Access).
- Sharing a sub-page further (adding someone to it alone) makes it a
  boundary: a new namespace, its people the parent's plus the new ones, its
  sub-tree's documents copied in as snapshots and deleted from the parent's
  namespace. The new person gets keys to that namespace only.
- Restricting a sub-page makes it a boundary that does not inherit: its
  people are only those listed. Its documents move the same way, and the
  parent's sidebar document stops listing it: the restricted page names its
  parent inside its own namespace, and only devices that can open it put
  it in the sidebar. Someone with only the parent sees no title, no icon
  and no gap where it was. Content written after the restriction is under
  keys they never had. What they read before stays read, and an old sealed
  copy plus an old key could still open on a box that kept the deleted
  objects and colludes with them: the same accepted risk as any revoke
  (storage.md, Key hierarchy, Revoking).
- Moving a page into another boundary or space is that same copy and
  delete, never a tree move; edits made offline to the old copy are taken
  into the new one when their device next syncs (the old namespace keeps a
  signed forward pointer for 30 days).
- As built (`app/pages/src/shared.rs`): a family's or organisation's section is
  one shared content under its access record, of the service `files` with a
  random id, as Buckets makes its own: no new service, so no older app finds a
  word in the record it does not know. Whoever has Write on the space's files
  writes its pages, whoever has Read reads them. The objects are those of
  Storage and sync, the author of each checked by shared content against the
  record before the engine sees it. What waits to be sent is on this device's
  disk; a turn is written whole or not at all, and one that lost to another
  person's is read again and written once more. A space sends 10 seconds after
  the first word, since each turn asks the users Worker several things. An app from before this
  lists the objects in the space's Files under `.commonty/pages/`: seen there,
  not deleted, since Files deletes in nobody's space. Not yet: comments for
  those who may only comment.
- As built, files in a shared page (`shared_files.rs`): each is an object of the
  page's shared content under the name its block has, so whoever has the page has
  the file. It is on this device's disk first, then the words go, then each file
  in a turn of its own. When a page is shared its files go with it; one of the
  person's own that they put into a shared page later goes too. A name somebody
  else wrote brings nothing out of a person's own files. A photo of Photos and a
  file of Files in it are the person's alone, so the page gets a copy when it is
  shared or when one is put in later (`page_own.rs`), the photo as large as the
  screen shows it. A picture once shown
  stays on the device, sealed; other files are read from the boxes each time.
- As built, one page and its people (`share` there, `pages_whole.rs`): the page
  goes with all in it, its comments and its history into a shared content of its
  own under the person's own access record, whole on the disk there before it is
  deleted among the private ones. Its ids stay, so links to it hold. A grant on
  that one content is what lets a person in, to read or to write. What another
  device of the owner's wrote in it before it heard is taken over at its next
  sync. Taken back from everybody it stands among the private ones again, and
  stays where it is stored. A page inside a shared one has that one's people.
- As built, a shared content stays small (`write_turn`, `covered`): its list of
  objects has room for a few thousand (16 MiB), and every ten seconds of somebody's
  typing is one. So a device makes a document whole after 20 of its own updates
  (more for a large page, up to 200; 3 once the list holds 1,000), and takes out its
  own updates and older snapshots that the new one covers, never anybody else's.
  **Not after thirty days but in its next turn**, once that snapshot stands in the
  list, was read back from the boxes, is what the device signed and, opened as a new
  device opens it, has every change of the device's own. Nothing needs a longer
  wait: a device that was away reads the snapshot in place of what went, one that
  had begun to read an object that went finds the snapshot at its next look, and a
  snapshot takes out only what its own writer wrote, so nobody's words rest on
  another's. The last update stays, since a device that lost what it kept counts
  on from it. What remains grows with the pages times the devices that wrote in
  each (two objects for each), not with time.
- Words that cannot go out are said in their page after a minute, at once when the
  content is full: since when they are only on this device. They stay on its disk
  and go out by themselves.
- A shared content's list has room for a few thousand objects. A folder that is
  brought in is counted against it first: the person hears how much fits, brings in
  that much or nothing, and what stayed out is listed.
- Two devices of one person that share the same page in the same moment make two
  shared contents of it. Each looks for the other's before it asks anybody in, and
  both take the same one: the one with people first, then by its id. Where both
  have people all the same, the page is listed once, a page's words go into both,
  its people are those of both, and who is taken out is taken out of both. Nobody
  is asked in anywhere by a device alone.
- A page is shared when this device has read all that stands in it (`to_come`,
  `fetch`): a page inside it that is not here yet would be blank for whoever is asked
  in. What is missing is read in the background, the panel says "Sharing when “…” has
  loaded", and the page is shared by itself then. While no box answers, the panel says
  that too. It can be called off there, and it ends when the app locks: the PIN it goes
  with is kept nowhere.
- A photo of the person's Photos or a file of their Files gets a copy in the page
  before it is shared. One that could not be copied, and a file still to be sent,
  is said at the top of the page to those who may write there. It is not copied
  later by itself: anybody who writes in the page could write the name of a file.
- Writes are checked twice. A box takes a write only with a ticket
  (shared-content.md, rule 6). Every device takes an update to a page,
  database or sidebar document only from a signer with Write at the
  update's access position. Who may only comment has Write on another
  content, that of the comments (Comments, Commenting without editing).
- Guests are given view, comment or edit on pages shared with them and
  find them under Shared. A guest creates nothing (accounts.md,
  Access): devices refuse a new page, a new database row or a new
  boundary signed by a guest's device, and guests' edits count to the
  page owner's storage.
- The sidebar's top level: Private is the person's own pages, in their
  personal storage until one is shared; each family or organisation space
  has its section; Shared lists boundaries others granted to the
  person (namespace discovery, shared-content.md), grouped by who shared
  them.

## Databases

- Property types: title, text, number, select, multi-select, status, date
  (with an end and a time), person, files and media (Files and Photos
  references), checkbox, URL, email, phone, formula, relation, rollup,
  created time and by, last edited time and by, and an ID with a prefix.
- Views are table, board (grouped by a select, status or person), list,
  gallery (a cover from the page or a property), calendar and timeline (a
  date property, or two). Each view keeps its own filters, sorts, grouping,
  visible properties and widths in the database document; manual order is
  the movable list, per group on boards.
- A view's parts are entries of their own in the document's `views`, a map
  that was there from the start and never written: `<view>/<part>`, with the
  parts `type`, `name`, `at` (its place), `sort`, `filter`, `group`, `date`
  and `gone` (`pages_views.rs`). So two devices that change different views,
  or different parts of one, both keep what they did; the later of two
  changes to one part stands. A database without any has one view, the table
  `first`, written only once it is changed. Older apps show the table and
  leave the map as it is: files that 0.14 and a later one saved are among the
  tests. A form not known here is drawn as a table, and a part or a condition
  not known here is left out and kept.
- A Select value has the colour of its place among the options; none is stored.
- Cells copied from a spreadsheet go in from the cell on (`screens/pages/grid.js`):
  rows and options that are not there are made, what does not fit its column is
  counted and left out, and one Undo takes it back.
- A card, a calendar's entry and a row are drawn with `kit/carry.js`; `move_row`
  puts a row behind another in the order the table keeps.
- `/board`, `/calendar`, `/gallery`, `/list` and `/timeline` put a database
  into the page with that view first, and with the column it stands on.
- Which view was open last is remembered on the device.
- Rows are ticked in the window alone (`ticked.js`): what is done with them goes
  out as one change, and Undo takes it back as one.
- What a view says of one column is a part of its own too: `wide/<column>` (its
  width), `hide/<column>`, `sum/<column>` (what is worked out under it) and
  `wrap/<column>` (its words over several lines). `freeze` is the last column that
  stays in sight, never more than leaves the others room, and none on a phone.
  `order` is the columns as it has them, with those it does not name behind.
  The name stays first and is never hidden (`layout.js`). A part that is not
  known stays as it is.
- An option has the colour of its place in the list, or one that was chosen:
  `colours` in the column, by the option. One renamed is renamed in the column, its
  rows and the views that name it, as edits of their own (`options.js`); before one
  is moved or deleted the others' colours are written down, so they keep them.
- A date's cell is its day, as every version knows it. Its time, its reminder and its
  end are in the cell behind it, `<column>*`, with the day they were put beside:
  `[day, "2026-12-28T15:00/60", "2026-12-30T17:00"]`, written as the dates in a text
  are. Where an older version writes another day, that day holds and the rest is
  passed over. The window has them as `at` and `until` (`when.js`). Rows remind as
  the dates in a text do, by the clock of the place the reader is in.
- A status is a `select` with `groups` beside its options: of an option, "doing" or
  "done"; one that is not in it is still to do. A version without it shows a select
  and keeps `groups`. A view whose `by` is "stage" has the three as its groups, and a
  row put into one gets the first option of it.
- Several choices, people, files and a web address are columns of `text` with
  `as` beside it (`pages_kinds.rs`), so every version shows their cells as plain
  words. Who or which file the words stand for is in a second cell, `<column>*`,
  with the words it was put beside. Words typed over it by an older version
  hold, and stand for nobody. Email and phone are such columns too. A type or an
  `as` that is not known is shown and nothing writes into it.
- An ID is a column of `number` with `as` "id" and optionally `prefix`. The table
  writes each row's number when the row is made; nobody types one and a deleted
  row's is not given again. Two devices apart can give the same number: the next
  change of rows or columns gives all but one of them a new one, on every device
  the same.
- When a row was made or changed last, and by whom, are columns of `text` with
  `as` "madeat", "madeby", "changedat" or "changedby" (`pages_stamps.rs`). Only
  the kind is stored: the table's history says the rest, and for a row with a
  page of its own that page's last change too, once this device has the page.
  An ID the app gives is no change. An older version shows an empty column of
  text; a word typed there is passed over. A name is known only to the window,
  so rows are not filtered or put in order by who.
- A button is a column of `text` with `as` "button" and `sets`, up to 10
  `{ prop, value }`; its own cells stay empty. A press writes those cells of its row
  as if they were typed, `{ "today": true }` as the day it is pressed.
- A column of numbers keeps the plain number. How it is shown is optional in the
  column (`numbers.js`): `format`, `show` (a bar or a ring) and `whole`, what fills
  it. `about` is any column's description. A way that is not known is kept, and
  the plain number shown.
- A table shown in a second page is a line that is a link to it with the
  property `shown`, the view it is looked at in there (`pages_shown.rs`). An
  older version shows the link and keeps the property. The rows are the same,
  and taking it out of the page takes nothing else.
- Files saved by 0.14 and by main after changing such tables and pages are in
  `app/pages/tests`, and are read in the tests.
- Views are computed on the device from an index kept in memory: 10,000
  rows filtered and sorted within one frame (16 ms) on a laptop and four
  on a phone, the walk measuring it.
- Filter, beside the search over the rows: conditions on the columns, all of
  which hold, each kind of column with its own. One without its value yet
  holds nothing back. A row made meanwhile has what they ask for, where that
  is one value, and stays in sight.
- Relations hold page IDs, in any database and any boundary. A two-way
  relation is a column in each of the two tables, and each names the other
  (`back`). A link is there while either side has it and is written on both, so
  two devices that link at once lose none, and a version that knows one side
  only keeps the other. Deleting one of the two columns takes both, putting it
  back brings both. A table links to those that stand where it does (the same
  space, or the same shared page): whoever has the one has the other. Rollups and relation cells are computed from the rows
  the device can open; a row it cannot open shows as "No access", never
  its title.
- Formulas are our own small language: literals, `prop("Name")`,
  arithmetic, comparisons, `if`, `and`, `or`, `not`, text, number and date
  functions (`dateAdd`, `dateBetween`, `formatDate`, `now`), and list
  functions over relations (`map`, `filter`, `sum`, `length`). No loops and
  no recursion; a formula that names another formula is evaluated in
  order with cycles refused; each cell stops after 10,000 steps. The parser
  takes other members' input and is fuzzed.
- A template for the rows of a table is a page that stands in the table with the
  mark `form` in the sidebar document, and beside its title a value `cell/<column>`
  for each cell a new row gets: two devices that fill in two of them keep both. A
  row made of it has those cells, its name and a copy of its lines. One of them may
  be for every new row. It is in no list of pages and no row. A version that does
  not know templates shows it as a page in the table and keeps the mark and cells.
- A page of one's own is a template by the same mark, with the value `page`. It stays
  a page in the list and is offered on every empty page of its section, never of
  another. The page made of it is a copy, with the pages inside it, and no template
  itself. A version that does not know the mark shows a page and keeps it.

### Rows as pages

- A row is a page: opened, its fields stand under its title, and below them
  is whatever is written in it, as in any page. It opens from the table, the
  list, the gallery, the board, the calendar and the timeline.
- The page is made when the row is first opened. It stands under its
  database in the sidebar document, with the kind `row`, and its name is the
  hash of the database's and the row's. So two devices that open one row at
  once write in one page; it may then stand there twice, and is shown once.
- The row's name and the page's title are one: a change of either is a change
  of both, and the name in the table is what is shown. Its fields are the
  row's cells, kept nowhere else.
- It opens beside its table, which stays in sight and follows what is typed; on
  a phone or in a narrow window it takes the whole place, as "Open as full page"
  does anywhere. Two pages are open at once then: each has its own editor, and
  undo is of the one the cursor is in.
- A row and its page go and come back together. The sidebar does not list
  rows; search, links and "Linked from" find them.
- An older app shows such a page inside the database in its sidebar, as a
  page with its title and its text. Deleting the row there leaves the page,
  which then stands under the table here too; deleting the page there leaves
  the row, and opening it brings the page back.

## Editor

We write our own (David's rule: UI is ours; and the alternatives would own
the document model in JavaScript).

- Notion's shape makes it tractable: a page is a list of blocks, each with
  one short run of rich text. The hard parts of general rich text editors
  (nested inline structure, schemas, tables of paragraphs) mostly fall
  away.
- Each block with text is a `contenteditable` element from the kit. Input
  comes from `beforeinput` (`insertText`, `deleteContentBackward`,
  `insertParagraph`, `formatBold`, `insertFromPaste` and the rest), turned
  into edits applied to the window's mirror of the page at once and sent to
  Rust in one `pages` command per animation frame. Rust applies them to the
  engine and answers with the canonical change; remote changes come as a
  `pages-changed` event and patch only the blocks they touch.
- Composition (IME and Android keyboards such as Gboard, which rewrite the
  word being typed) is the risk: during composition the browser edits the
  block, and at `compositionend` the block's text is compared with the
  mirror and the difference becomes the edit, as ProseMirror does. The
  Android emulator walk types through Gboard; real phones are checked
  before release.
- Positions go to Rust in UTF-16 units, which the engine takes directly
  (Loro's `splice_utf16`). Other people's cursors are the engine's stable
  cursors, sent in `live` frames.
- Edits wait in the window, in their order, until the app has answered for
  each: an error is tried again after 3 s, a refused one is shown with its
  text. Before a lock or a close the window hands over what it holds, for 2 s
  at most, and takes nothing more meanwhile. When the computer locks it is
  covered at once (`app/tauri/src/leaving.rs`). Words a lock took unsaved are
  said when Pages is opened again. Two limits: an edit whose answer never comes holds up those after
  it until a lock (sent twice, a split would double text), and after a lock
  the app made by itself, what is typed before the first answer that says so
  is not kept.
- Marks (`marks.js`) are put on in the window's own copy and shown in the
  same frame, then sent; they follow the typing there by the engine's rules.
  With nothing chosen a key turns a mark on for what is typed next. The
  engine places what is new by comparing texts, which cannot tell which of
  three like letters it was: where its guess differs from the cursor, and in
  or beside code and links, the window says the mark outright. Links are web
  addresses only and colours are names (`app/web/shared/kit/tones.js`); the
  core checks both when they are written and when they are read. A version
  without links or colours shows the words and keeps the marks.
- The bar over chosen words (`bar.js`) has the marks, a link, a colour and
  what the line is. It does not take the text's focus.
- A callout is a line with an icon and a colour behind it (properties `icon`
  and `tone`, looked at where they are written and where they are read). The
  contents (`toc`) are drawn from the page's headings each time and hold
  nothing. A version without them shows a callout as a plain line and the
  contents as an empty one, and keeps both.
- A synced block is lines that stand in several places and are the same in all.
  The line they are made at has the property `synced` with nothing in it, and they
  stand below it, one deeper. Each other place is an empty line whose `synced` is
  `<page>/<line>`: there the window has an editor over those lines, and what is
  written in it goes into the page they are in. So there is one text and nothing to
  bring together. It stays in its space: who has one of the pages has the other.
  Unsync writes the lines where they were shown; at the first line it does that in
  every page this device has, and then takes the line away. An export has the lines
  themselves. In such a place a synced block is only named, so none stands in
  itself. An older app shows an empty line in both and keeps the property.
- A breadcrumb (`path`) holds nothing: the pages above are read from the list each
  time. An export leaves it out. An older version shows an empty line and keeps it.
- Lines inside lines (`nest.js`): Tab puts a line, with what stands in it, a
  step in, Shift+Tab and Backspace a step out, at most eight. The lines stay
  one list and each has its `depth`, shown at most one more than the line
  before it: so a line whose parent went on another device stays in sight,
  and a version without depths shows every line, one under the other. A
  toggle hides the lines inside it. A heading hides the lines below it, up to
  the next one as big or bigger; shut, it moves and is copied with them, but
  deleted it leaves them in sight. Which are shut is kept on each device, by
  the ids of the lines, and is no edit.
- A line goes to another page of its section with what goes along
  (`pages_move.rs`): it is written at that page's end first and taken out here
  after, so a fault between leaves it twice and never nowhere. A page's line
  takes its page along. Undo in the message puts it back where it stood.
- A plain table (`/table`; `pages_table.rs`, `table.js`) is a block that
  holds `col` and `row` blocks, a row its `cell` blocks, each naming its
  column. So a cell is typed in, marked, undone and joined like a line, and
  a row made on one device meets a column made on another in an empty cell.
  A cell with words that has no place (two devices filled the same one, or
  its row or column was deleted as someone wrote in it) stands in a row of
  its own; where the table itself went, it is a line. At most 5,000 cells.
  A version without tables shows the table's own words, "Table (update
  Commonty to see it)", and keeps what is in it; what is typed there stands
  under the table. If that version restores or copies the page, the table is
  not in the result.
- A row and a column have a handle each on the table's edge, for the cell
  under the pointer or with the cursor. Pressed: insert, move, the header,
  delete; drawn, it takes the row or column to where a mark shows, and Escape
  lets it go. "+" along the right and the lower edge adds one there. A row or
  a column moved is its block moved, so its cells and what others write in
  them go along, and a version that knows no moving shows it moved.
- Cells copied from a spreadsheet fill the table from the cell with the cursor
  on, and it grows to hold them (at most 100 columns and 5000 cells); on a
  line of the page they are a table of their own. The app reads the text a
  spreadsheet gives, tabs and quotes; what came with it as HTML only says that
  it is a table (`sheet` in `table.js`). One step to take back.
- A plain table becomes a database in its place, from the same menu: its head
  names the columns, a column that holds only numbers is one of numbers, and
  every row goes along in its order. Cells keep their words, not their marks.
  The database is whole before the table goes, and undo brings the table back
  with the database still there.
- Pages are read one at a time, and a read is waited for however long it
  takes. One that never answers holds up every read after it until a lock:
  the open page shows nothing new from other devices and another page does
  not open, while what is typed still goes to the app.
- A table cell that could not be saved shows the saved value again, and the
  error names what was typed. Its limit: with a full disk the app has the new
  value in memory, so the table can show it before the disk has it.
- Slash commands, drag handles (a tree move), selection across blocks,
  keyboard moves of blocks, Markdown shortcuts as typed (`# `, `- `, `[] `,
  `> `, three backticks).
- Paste: HTML from the clipboard is parsed in an inert document
  (`DOMParser`) and walked into blocks; nothing pasted is inserted as HTML.
- Undo (Ctrl+Z; Ctrl+Shift+Z or Ctrl+Y makes it again; both in the page's
  menu too) is per device and takes back only that device's own edits,
  over the whole page: its text, looks, links, blocks and where they stand,
  title and icon, a version put back, and a page inside it deleted by its line.
  - One undo takes back one step: all that one key, click or menu choice did,
    or words typed on in one place. A second's pause, another place, or ten
    seconds of typing begins a new step. A Markdown shortcut is undone to the
    characters as they were typed. The window numbers the steps (`undo.js`),
    each edit carries its number (`step`), and edits without one are one step
    for each command.
  - What each edit did is kept by the letters and the block it was made on,
    not by a place in the text (`core/pages/engine/src/undo.rs`), so it holds
    whatever came in since. Loro's own undo manager is not used: it sees only
    edits made in the very document it watches, and the window's are made on
    the page as it was drawn, then joined.
  - What others did stays: words they wrote in a block this device added keep
    that block; a kind, a look, a place or a title they changed since stays
    theirs. A
    step of which nothing is left to take back is passed over.
  - An undo is an ordinary edit for every other device and for older versions
    of the app: a deleted block comes back as the same block.
  - The steps are in memory only and gone with a lock or the end of the app: at
    most 200 for each page, and 4 MiB of text.
  - Its limits: tables have no undo yet, and a page made inside this one stays
    until it is deleted. A key pressed in the moment between an
    undo and the page being drawn again, when another device has written since,
    is put in a line of its own.

### Pages inside a page

- `/page` makes a page inside the open one, puts a line for it where the
  cursor is and opens it with the cursor in its title. The line shows the page's icon and title as they
  are now, and a click opens it. Back returns to the same place.
- A database is a page whose content is a table. The sidebar has one "+",
  for a page. `/database` puts one where the cursor is, inside the open page:
  its title, its views and its first hundred rows, with the rest a click away.
  Its menu opens it as a page of its own, shows it as a line, or deletes it.
- That it stands open is the property `inline` of its line, true or not, and
  only a database's line has it. Nothing else about a database changed, so
  every one made before is as it was. An older app shows the line it knows,
  and the database is in its sidebar. An export has the table in its place.
- The line is a block of the kind `page`, whose property `page` names the
  page. It says only where the page stands: which pages are inside is said
  by the sidebar document alone. What follows from that, on every device
  alike and without a write when a page is read:
  - a page inside without a line stands at the end;
  - a line for a page that is not inside (deleted, or moved in the
    sidebar) is not shown, and stands there again when the page is back;
  - of two lines for one page, written on two devices at once, the first
    is shown, and the other goes when the line is next moved.
- Deleting the line deletes the page: it goes to Deleted, with the pages in
  it. What another device writes in it meanwhile is taken, and is there when
  it is put back; a page put in it meanwhile stands at the top.
- A version put back changes where the lines stand, never which pages are
  inside. An export has the title in the line's place.
- Duplicate copies a page with every page and table in it, right behind it:
  words with their marks, rows, columns and views. Lines and relations
  between what is copied lead to the copies, others to where they led.
  Comments and history stay with the page.
- A copy names the files of the page it was made of, which are not stored
  twice (below).
- An app from before lines (0.14 and older) shows one as an empty line of
  text, and the page in its sidebar as always. Words typed in that line
  stand under it, as text. Deleting that line there deletes no page: it
  stands at the end.

## Pictures

- How a photo or a picture stands is in properties of its line, each optional and
  each its own, so two devices that change two of them keep both: `width` (10 to 100,
  in percent of the page's width; without it the picture has its own size), `align`
  ("center" or "right"), `caption` (the words under it) and `alt` (what is on it, for
  who does not see it). A value that is none of these is not shown. A version without
  them shows the picture in its own size and keeps them.
- HTML has all four, a PDF all but `alt`, Markdown the caption.
- A line of code has `language`, a short name as Markdown's fences have it. Its colours
  are worked out in the window and lie over the text: nothing of them is stored.

## Files of a page

- A file put into a page from a device ("/", dropped or pasted) is the
  page's own: `.commonty/pages/<page>/f/<random>/<name>`, as it was, in no
  other app. A block of the kind `file` names it, with its size.
- It is on this device's disk, whole and sealed, before the block is
  written, and goes to storage behind that: adding one waits for no sync and
  no connection. Where the disk is full nothing is added, and it is said.
  It leaves its place on the disk only once reads find it in storage, so it
  opens at every moment from the click on.
  Another device shows a file it has not been sent yet as not here yet.
- "/" offers a photo, a video, a sound, a PDF or any file from this device, each
  with the system's own window showing that kind first. A picture (PNG, JPEG,
  GIF, WebP, 20 MB at most) is seen in the page itself. A film or a sound has
  Play on its card and plays there, 100 MB at most; one this device cannot play
  says so. All are the same kind of block, so an older version shows the card.
- One drop or paste holds 100 MB at most; picked files have no limit of
  their own.
- Taking the block out, or deleting the page, takes no file: Undo, history
  and Put back find it. A copy of a page names the same file.
- Adding one costs the size of the file, whatever else there is.

## Commands

- "/" at the start of a line, or behind a space within it, offers the
  commands in their groups, each with its symbol and what does it without the
  menu; words behind it find them by their names and by what else people call
  them (`kinds.js`, tested word by word). A colour, a kind to turn into and
  what is done with the page are found by their words only: the list stays short.
- Before the words of a line, a kind is what that line becomes. What is done
  with a line (a colour, another kind, a place, a copy) is done with the whole.
- "@", "[[", a pasted page's link and the words link, page, mention, insert
  and embed all lead to a page's link. A web link asks for its address.
- "Template" puts ready-made lines at the cursor, or a copy of those of another
  page of the section, without the pages inside it: one step to undo, and
  nothing is stored that says what they came from.
- Not there: equations and diagrams (a library), other sites within a page
  (they are asked, and told who reads), a block that stands in two pages.
- Within a line, what a command writes (the date, an emoji, a link) goes where
  it was typed, and what it makes stands below the line. A table's cell takes
  only what writes.

## Lines side by side

- `/columns` makes two (`/3 columns`, `/4 columns`), each with a line to write in.
  A line drawn to the right end of another gets a column of its own beside it;
  drawn or moved with the keys, it goes from one to the next, in and out. A
  column with no line left is gone, and one alone is none.
- Which column a line stands in is a property of the line, `column`, from 1 to 4.
  Neighbours that have one stand side by side, a smaller number begins others;
  what stands inside a line goes with it. The lines stay one list, so an app that
  knows no columns shows them one below the other, keeps the property when it
  saves, and loses it only in a page or a line it copies. A line it puts between
  them stands in the column before it (`pages_columns.rs`, with files 0.14 saved).
- The edge between two columns is drawn with the pointer or moved with the arrow
  keys; pressed twice, all are alike again. How wide a column is stands on its
  lines as `colwidth`, a whole number from 5 to 95: its part of a hundred beside
  the others'. The first line that says one counts, and a column without one has an
  even part. Two devices that draw one group at once leave widths that need not be
  a hundred together; they are shared out as they stand. A line that goes to
  another column leaves its own behind.
- A line inside a toggle cannot be parted: `/columns` there stands below the
  toggle. On a phone, and in an exported file, columns are one below the other.
- A heading in a column folds what is in that column; one above columns folds them whole.

## Columns of a table

- A column is made and changed where it is pressed: its kind from a menu, its
  name and what the kind needs in a small panel beside it (`fields.js`). The
  heading's menu renames, changes, sorts and deletes.
- A formula is written with the names of columns, `prop("Cost") * 2`, and kept
  with their ids, as an older version reads it; a new name breaks none. A name
  no column has is said, and nothing is saved.
- Columns stand in the order they were made in: the id begins with the time.
- A row, a column or a page is deleted without a question, for each has a way
  back: Undo in the words that say so, and Deleted.
- Deleted is one list of all sections, the last first, that opens on the section
  it was asked in; a word of a title finds one, and a menu says where it was.
- A section's pages stand as they were put, by name or by their last change. The
  choice is this device's own, in the window's storage; nothing of it is synced.

## Panels, not popups

- What asks for more than a menu can stands beside what it is for, in a small
  panel with the page still in sight and nothing dimmed (`kit/popover.js`): Move
  to at the page's menu, or at the line; a template, a file, a photo and a
  button at their line; Deleted at its button; the person's own emoji where the
  picker was, with a way back to it. Esc or a press on the page closes one.
- What is written in one is not lost: a button is kept as its panel closes, and a
  panel that asks for words or a file stays when the window is left (`keep`).
- A popup over the page is only for Export, whose choice goes on into the
  system's dialog and may take a while, and for a question before something is
  lost.

## Page history

- The corner menu's History, or `/history`, opens a bar beside the page
  (`past.js`). It lists the times the page changed under their day, the
  newest first: when, on what device, and what, in a few words. What a time
  changed is read once its row is in sight. On a phone the bar is under the page.
- A time chosen is shown in the page's own place, whole, drawn by what draws
  the page. It is read and copied from; nothing in it is pressed or written.
  Against the time before it, what is new is marked, word by word in a line
  that changed, and what was taken out is struck where it stood. A switch turns
  that off. Each marked line is also said to a screen reader.
- Escape, closing the bar or "The page now" gives back today's page where it
  was, with the cursor: it was only hidden meanwhile, and goes on taking in
  what comes from elsewhere.
- Restore is an edit like any other: the times after it stay in the list, and
  Undo gives them back. Copy takes the whole page as it was, with its looks.
- Of two texts written into one cell or title on two devices at once, the merge
  engine keeps the one with more changes behind it. Once both are here the app
  puts the later one there (`Doc::settle`), as an edit with the time of that text,
  so that a third device's is weighed by when it was written. Every device comes
  to the same one. Nothing is stored for it but that edit.
- A column changed on two devices at once has what both did: each thing it says is
  joined by itself, against what both started from, and options and colours one by
  one. Only where both changed the same thing the later one stands. A column that
  was deleted stays deleted.
- Every text a cell or title had is in the engine's own history. The bar lists
  them between the times (`pages_written.rs`): a row's page has the row's cells, a
  table those of all its rows and its title, any other page its title. What gave
  way says so. Each can be put back, which is an edit and can be undone.
- A page shown as it was has today's title and icon: its past has its lines only.
  A database that stood in the page is shown as a table with today's rows, for
  they have their own past and Restore does not change them.

## The handle of a line

- A handle stands beside the line under the pointer or with the cursor.
  Pressed, it opens what can be done with the line: duplicate, a place up or
  down, delete, and what it can become. Drawn, it takes the line to where a
  mark shows it goes; Escape lets it go. On a phone it stands at the right.
- Ctrl+Shift with Up or Down moves the line with the cursor, Ctrl+D copies it.
- What stands inside a line goes with it, moved, copied or deleted. A page
  inside is not copied with a line and not deleted with it: it has its own.
- Each of these is one step to take back.

## Emoji

- The list, the search and the picker are `app/web/shared/emoji`, for every
  app: `iconButton` for the icon of a thing, `pickEmoji` beside a cursor,
  `emojiFor` for a word. The list is read when it is first needed.
- One of the person's own can be a page's icon: `own` in the page's entry of the
  sidebar, `["the page's copy", "the icon it was put beside"]`. The icon stays as it
  is, and an app that does not know `own` shows that one and keeps both, as files that
  0.14 and a later one saved show in the tests. An icon chosen anywhere later
  holds, since `own` names another one then.
- ":" and a word in a text offers the emoji of that name; `/emoji` opens the
  picker where the cursor is. One chosen is a letter of the text, so every
  version of the app shows it, and it stands first in the picker next time.
- A person's own (app.md, Emoji) is the text `:its_name:` under the mark `emoji`,
  whose value is the page's copy of the picture, `.commonty/pages/<page>/f/<random>/<id>.png`.
  The app checks that form where the mark is written, read, opened and exported;
  a second use in a page names the same copy. The text goes into every export as it is.
  The page also keeps which picture each name is (the map `emoji` of its document):
  where only the name came through (an app that does not know the mark, a text
  pasted), it finds its picture again when the page is read here.

## Dates

- "Today's date" and "Reminder" in the "/" menu put a day into the text, one
  with a time and a reminder if the person sets them. A press on it changes it
  or takes it off its words, which stay.
- The words stay words. What they mean is on them as the mark `date`, which
  the engine has had from the start: `2026-12-28` or `2026-12-28T15:00`, and
  `/60` behind either to remind that many minutes before (`pages_dates.rs`).
  A day without a time counts from nine in the morning. It is the reader's
  clock: the same reminder comes at three where each of them is.
- Apps without dates show the words and keep the mark, as files that 0.14 and a
  later one saved show in the tests. When 0.14 parts a line, what goes to the
  new one loses its marks, dates like bold and links.
- A reminder is said at the foot of the window, in whatever app the person is,
  while Commonty is open and unlocked, and stays until it is closed. One that
  came due behind the lock is said after it, up to a week later. Each device
  keeps one moment, up to which it said all; which page or words is not
  written down outside the documents. No notice of the system comes yet: it
  would show a page's words on a locked screen.

## Buttons

- A line that adds lines when it is pressed: right under it, the cursor in
  the first, taken back by one Undo. Its name and its lines are set in a
  panel, the lines written as in a page.
- It is a line of text whose words are its name, with the property `button`:
  the lines as Markdown (`pages_button.rs`). Older apps show the name as a
  line and keep the property, though their Duplicate drops it.

## People

- "@" offers the people of the organisations and families the person is in,
  then the pages; "/person" only people. They are asked for once "@" is
  typed, not with every page, and forgotten at the lock.
- The words are "@" and the name, and carry the account's key as the mark
  `mention`, there since the first engine. Older apps show the words and
  keep the mark. Nobody is told of it yet: that comes with shared pages.

## Web links

- A picture by its address, "/picture from a web address" or an address pasted
  that ends in .jpg or .png: got once, as a preview is (this device's own
  connection, https, public addresses alone, 15 seconds, 15 MB), drawn anew here
  as a JPEG of at most 1600 points a side (`preview.rs`), and the page's own file
  from then on. The page never asks that site again, nor do its readers.

- "Show preview" in a line's menu, or in the "/" menu, shows what a web link
  leads to: its title, a line about it, its picture. Nothing is asked of a
  site before the person says so, not when a link is typed or pasted.
- The app asks, never the window (`app/pages/src/preview.rs`), and the site
  sees this device's address, as when the link is opened. How it is asked is
  `core/web`, which Passwords' icons use too: https on port 443 alone; the
  name is looked up by the app and refused whole if any of its addresses is
  this computer's, a private network's or another that is not public; the
  connection goes to the addresses that were checked, so there is no second
  lookup; at most three redirects, each checked in the same way before it is
  followed; no proxy, no cookies.
- At most 15 seconds together, 512 KB of the page and 5 MB of the picture.
- Of the page only text is kept, cut to length and without signs that are not
  seen. The picture, a JPEG or a PNG of at most 16 million points, is opened
  by the app with the decoders `core/pdf` has and drawn anew as a small JPEG:
  no byte of the site's file reaches the window or the storage.
- It is a line of text whose words are the title and lead there, with the
  property `preview`, the line about it, and `name`, its picture, which is a
  file of the page (`pages_web.rs`). A line that was only the link becomes the
  card; behind any other it is a line of its own. Older apps show the title
  and keep the rest, as files saved by 0.14 and a later one show in the tests;
  their Duplicate drops the card.

## Live content

A video, a map or another website shown in the page itself, as Notion's Embed
(decided 2026-12-29: only after a click, each one by itself).

- A web link's card has "Show here"; "/embed" makes such a card of an address
  and asks nobody. The card names the website. Opening a page loads nothing,
  and nothing is stored: who opens the page, on this device or another, sees
  the card again. "Show as a card" and leaving the page end it.
- **The window's policy names no website.** Mail's frame has the same policy
  and must not be able to leave for one. The window may load one more thing than
  before: a page of the app's own (`live:`, `app/tauri/src/live.rs`), at an
  address of 128 random bits that the press makes, good once and for 20
  seconds. That page has no script and holds the website's frame; its own
  policy is the only one with `https:`.
- **The website** has the sandbox `allow-scripts allow-same-origin`: its
  scripts and its own origin, which is never one of the app's, and no forms,
  popups, downloads or moving of the window. Its origin is what players and maps
  need to work at all; with it the site can keep cookies on this device, as in a
  browser. The camera, the microphone, the place, the clipboard, the full screen
  and the rest are refused by name in `live.rs`'s page. It is sent no referrer. https alone, a
  public name, no port, no sign-in in the address.
- **No command.** The website is on the other side of an origin from the
  window, the isolation frame and the commands' door, which also asks for a key
  that only the window's page has. The framework would hand on a message that
  looks like one of its own frame's, whoever sent it; `shared/embed-frame.js`
  stops every message of a shown site, and of any frame in it, before any other
  listener. `commonty-app --frame-test` holds a page to this that
  tries them all, in the real engine.
- `shared/embed-frame.js` alone makes a frame, and only its own button's press
  does. The audit (`smoke.rs`, `audit.rs`) names that one file, pins it by its
  bytes and reads in it: one frame, the fixed sandbox, an address of `live.rs`'s
  and so never the window's origin, no `allow`, no referrer, https alone, a press,
  not Android. `allow-same-origin` is there because the frame's page would
  otherwise take the website's own origin from it too. In every other file all
  the words of a frame stay forbidden, also in Pages' tests beside its code.
- Some sites have an address of their own for this (YouTube, Vimeo, Loom,
  Spotify, CodePen, Figma, Google Maps, OpenStreetMap): the card leads there,
  with no key and no account of ours. Others are loaded as they are, and many
  refuse to stand in another page; the line under the frame says so.
- YouTube asks for a referrer and shows an error without one, so its videos may
  not play here; "Open in the browser" does.

- **Not on Android** until the frame test passes there: its engine runs the
  framework's start scripts in every frame. The card has "Open in the browser"
  instead of "Show here", the app refuses the command and serves nothing, and
  the window's policy names no frame for it (`HERE` in `live.rs`).
- Not run yet on Windows or a Mac: the test needs xdotool. **It must run once on
  Windows before a release has this.** There the engine gives the framework's start scripts to
  frames too, so a website may learn the key the door asks for. What holds there
  is the rest: the door goes by the origin, no capability names a remote one,
  and what a command is given is sealed with a key that never leaves the
  isolation frame, which answers to the window's origin alone.

For the second reader: `live.rs` (all), `shared/embed-frame.js` (all), `frame_src` and
`LIVE` in `audit.rs`, and the tries in `frametest.rs`.

## Links to pages

- "@" or "[[" in a text, with what a page is called behind it, makes a link
  to that page; so does pasting a page's link (Copy link in its menu,
  `commonty://page/<page>`). It moves nothing: a line (above) is where a page
  stands, a link only leads there.
- It is words in the text with a mark that names the page. The words are the
  title the page had then, and each drawing says beside them what it is
  called now: a page that is renamed writes in no other. One that is deleted
  is shown as that, and as before once it is back.
- "Copy link to line" in a line's menu gives `commonty://page/<page>#<line>`, by
  the line's lasting name. Pasted, it is the same link with a second mark,
  `pageline`, over the same words: pressing it goes to the page, brings the line
  into sight, opens what hides it and marks it for a moment. A line that is
  deleted is said, and the page opens all the same. An older app keeps the second
  mark and opens the page. In a copy that leads to a copied page the line is left
  out, since the lines there have names of their own.
- A page lists the pages that link to it, with the words that do. They are
  found by reading the blocks of every page, as the search does.
- In a copy, links between the pages copied lead to the copies.
- An app that does not know links (0.14 and older) shows the words.
- A line parted by Enter or joined by Backspace keeps its marks and links.

## Comments, mentions and assigning

- A comment thread is anchored to a range of the page's text by two stable
  cursors (engine positions that survive edits), so writing a comment never
  writes the page. Threads have replies, reactions and resolve; a
  resolved thread is kept.
  Built so far: a thread is of the page, of one line, by the line's lasting
  name, or of chosen words in it. The line shows how many open threads it has.
  Once the line is deleted the thread stays and says so.
  One about words also has `on`: the lasting names of their first and last
  letter, and the words. They are marked in the page while the thread is open,
  wherever they are by then. When those letters are gone the words are looked
  for, in their line and then in the page, and count only where they stand once;
  else the thread is the line's. An older app shows it at the line and keeps `on`.
- Who wrote a comment, and who made a change in the history, is said by name: the
  device it came from is looked up in the names log, only where it is another's, and
  nothing is stored. With no answer from the users service it says "Someone else". A
  comment names its device itself, and the change that brought it says which device it
  really was. A comment, an emoji under it, a mention, a change and a deletion count only
  where both are one account's in the names log, or, for a deletion, where it was the
  page's owner; what somebody else put over a person's own leaves that as it was
  (`pages_whose.rs`). A device taken off its account since is still that person's there.
  Where one of the two is in no account known here the comment stays in sight, and nobody
  is told of it.
- Whoever wrote a comment can change it, and it then says "(edited)", or delete it;
  the owner of a page can delete any comment on it. In a space nobody but the
  writer can. A thread whose last comment is deleted is shown no more.
  Each answer stands by itself in the comments' document, under `entries`, by its
  thread, device and time, with `edited` where it was changed and only `gone`
  where it was deleted: two people who answer, change or delete at once lose
  nothing of each other's. The thread is still written as before beside it, so an
  older app shows the comments and answers them. Who may change what is checked
  by the app, not by storage. The words of a deleted comment leave the document,
  but the updates that wrote them stay in storage, sealed, until pages can be
  deleted for good.
- An emoji under an answer is an entry of its own in the comments' document, under
  `reactions`: `<thread>/<answer>/<device>/<emoji>`, with `at`, or only `gone` once
  it is taken away. So two people who react at once lose nothing. A person's devices
  count once, and take each other's away. At most 20 different ones stand under an
  answer. One's own emoji cannot be used there yet: they are files of the page, and
  its comments are not looked through when unused files go. An older app keeps the
  entries and shows none. Whose it is is judged as for a comment.
- "@" in a comment offers the people who can open the page: those it is shared with,
  or the members of its space; for a page nobody else has, no one. An answer has
  `people` beside its words, each name with that person's account, and only names
  that stand in the words count. An older app shows "@name" as words and keeps
  `people`. A device that takes such an answer in tells its person once, through the
  shared notifications (`app/pages/src/tell.rs`), under a switch in Pages'
  settings; a press opens the thread. What was written before the device first took
  a shared page in is not told, nor what one wrote on another device of one's own.
  What it has told of is kept on that device alone. A device with Commonty shut is
  not woken by it yet: that is the inbox below.
- A mention or an assignment (a person property set to someone) writes an
  entry to the boundary's inbox document: who, by whom, which page and
  block, when. Each person's devices show the entries for them. The
  person's phone is woken the feed's way (feed.md, Away and push) with a
  preview note sealed to the space's preview key ("Ann mentioned you in
  Trip plan"), shown only by the person named in it.
- Mentioning someone who cannot open the page asks the writer whether to
  share it with them, at which level; nothing is sent until they say.

### Commenting without editing (proposed, not built)

A right for one prefix of a content cannot be checked by the Worker or a box:
an object's name is inside the sealed manifest. So the comments get a content of
their own, and the rights that exist do the rest.

1. A shared page (with the pages inside it) has at most one second shared content,
   for comments only: service `files`, a random id, under the same access record.
   It is made when somebody is first given "Can comment".
2. The page's content names that id in an object only a writer of the page can
   write. A comments content the page does not name is ignored.
3. **Who may write what**: "Can view" is Read on both. "Can comment" is Read on the page's
   and Write on the comments' content. "Can edit" is Write on both. Each is an
   ordinary grant on one thing; taking a person out takes back both.
4. **The Worker** checks what it checks today: Write on that thing for a new head.
   It learns no new word and needs no release.
5. **A box** checks what it checks today: a ticket for that thing. No release either.
6. **The reading device** takes from the comments' content only comment documents, only
   of pages that are in the page's content, and only from an author who had Write
   there at that point of the access record. All else is dropped, never shown.
7. It also judges each change in a comment document by its signed author: anybody
   may add, answer and resolve; words are changed only by who wrote them, and
   deleted by them or by a writer of the page. What breaks this is not taken over.
8. Comments made before the second content move into it: written and on the disk
   there first, then deleted in the page's, as a page does when it is shared.
9. **What a commenter could still do**: a changed app of theirs could write a head that leaves
   out others' comments, or fills the owner's storage. Devices keep the comments
   they have read, and a writer's device puts missing ones back.
10. **Costs**: a second head to ask for with each sync of such a page, and the Worker and
    boxes see that a second content exists and when it changes, not what it is. An
    older app shows no comments of such a page and changes nothing in them.

For the second reader: is 7 enough where one update carries changes of several
people, so that each update must be of one author; and may anybody resolve a
thread, as in Notion, or only its writer and the page's writers?

## Embeds and files

- A Files or Photos embed references the file where it is, as an album
  does (storage.md, Key hierarchy, Albums point at the owner's copy): the
  block holds the file's key wrapped under the boundary's epoch key, and the
  boundary's writers name the referenced objects (`content/refs`,
  shared-content.md, rule 8), so the page's readers read that file and
  nothing else of its space. Someone the page reaches but who could not see
  the file sees it all the same, as the embed's author chose; taking the
  embed out ends the read.
- Files put into a page are the page's own (Files of a page, above). Pages
  never appear in the Files drive.
- Link previews are fetched once by the device that adds them and stored in
  the block (Web links, above); readers fetch nothing from the site.

## Publishing

- Publishing makes a public link (the mechanism Photos' links use:
  "anyone with the link can view", the key after `#`, optionally an expiry
  and a password). The device writes a read-only copy of the page, and of
  the sub-pages chosen, sealed under the link's own key in its own
  namespace; the public viewer opens it in any browser.
- The copy is refreshed at the end of each editing session while the page
  stays published. Sub-pages not chosen, comments, history and other
  people's cursors are never in it. Unpublishing deletes the copy.
- Search engines cannot index a page whose key is after `#`; publishing to
  be found is open (below).
- Public links are not built yet (photos.md, Built and not yet): publishing
  waits for them.

## Export and import

- Built now: one entry in the page's menu, and a window that asks for PDF,
  HTML or Markdown and whether the pages inside go along, in the same file;
  a database is a list of its rows there.
  - A database opened by itself goes out as CSV, or as its table in a PDF or HTML
    file: every row and column, in the first view's order, with the words its
    cells show. Brought in again, numbers and checkboxes are those once more.
    Words that begin with =, +, -, @ or a tab get a ' before them, so that no
    spreadsheet works them out as a formula; it goes again when they come in.
  - The system's own dialog asks where to save, each time, in the folder of
    the last one or the person's documents; closed, the choice is still
    there. Then the file is made and written whole or not at all, with a
    sign on the button once that takes over half a second.
  - "Saved", with the file's name, Open and Show in folder (Open alone on a
    phone, whose dialog tells no folder). What went wrong is said in the
    window, and the choice stays.
  - A PDF's tables have their lines, the first row a light ground, and a row is
    not parted between two pages unless it is longer than one. More than ten
    columns are too narrow to read: there a row's cells stand behind each other.
  - A PDF's words are in Helvetica, which every reader has and which knows
    Western European letters alone. What it lacks, emoji, other scripts and
    the person's own emoji, the window draws with the system's fonts, a small
    picture each (`export_signs`, `export.js`), and the app sets it in the
    line, with its words for a reader that searches or copies. A text from
    right to left has its words drawn right and stands in the order it was
    typed in. An export without a window has "?" there, or the emoji's name.
  - The pictures a page shows (a file put into it, one from Photos, a web
    link's) are in the PDF and in the HTML file themselves. The window reads
    and draws each, at most 1600 pixels on its longer side, and gives it along
    as a JPEG (`export.js`, `pages_pictures.rs`): so every kind it shows goes
    in, with no decoder more in the app. In the PDF one is as large as on a
    screen, or as wide as the words, or a sheet high. The HTML file may load
    nothing: its pictures are in its text. Markdown has their names. One that
    did not open stands there by its name, and "Saved" says how many.
  - With its comments, when asked, in an HTML file: each under its line, with
    who wrote it and the day; those of the whole page stand first. The window
    gives the names, the file has no account and no device in it.
  - All pages at once, in Pages' settings (`app/pages/src/whole.rs`): one zip, a
    folder for each section, a file for each page, and beside it a folder with
    the pages inside it and, in `files`, its pictures and files as they are. A
    table is a CSV, and in HTML a page too. The files lead to each other by
    where they stand in the zip. It is written as it is read, so files need not
    fit in memory (on a phone they must: its dialog takes the file whole). A
    file that cannot be read is named and the rest is there; so is how many
    photos of Photos it is without, and whether pages have yet to come.
  - The window learns the file's name and never its place, and asks for it
    with the number the place was given (`app/tauri/src/page_export.rs`). A
    lock drops that. Before 2026-12-25 the window made a download of it,
    which on Linux went, without a word, to the folder the app was started
    in (seen in the WebKitGTK window; not tried on a Mac or on Windows).
  - Planned beyond that:
- Export, from a page or a section: Markdown (a zip with a folder per
  sub-page, a CSV per database, attachments beside), self-contained HTML,
  and PDF through the system's print (the desktop webview's print, Android's
  print service): no PDF library.
- A folder comes in one file at a time (`pages_import.rs`, `import.js`), so that
  one that cannot stops nothing after it. The app plans it from the paths alone:
  one page for the folder, those above before those in them; a folder with a file
  of its name beside it is that file's page. A page's id is worked out from the
  folder's page and the file's place, so the same folder again makes none twice,
  finds it where it was renamed or moved, and leaves what has words in it.
  - A text first says which pictures and files it has, beside it or in base64 in
    the text. The window keeps each for the page, then asks for the page with them,
    whole. One that did not come is said by its words there and in the list.
  - A CSV file is a table: its first column the names, a column a number or a
    checkbox where all its cells are. A text in the folder of a table whose title
    is a row's name is that row's page.
  - A bar at the side counts, can stop it, and says at the end what did not come in
    under its reason. There is no most of files; what is too large says so.
- Import runs on the device; every importer parses untrusted files, has
  size limits and is fuzzed. A large import writes one snapshot per page,
  not an update per block.
  - Notion: its export zip (Markdown and CSV, or HTML), pages, databases,
    sub-pages and attachments.
  - Markdown folders: Obsidian (`[[links]]`, front matter as properties)
    and Logseq (outline blocks as nested blocks).
  - .docx: a zip of XML (the `zip` crate is already used, `quick-xml` is in
    the tree through another crate).
  - Evernote: its `.enex` export (XML, attachments in base64).
  - Apple Notes: its Markdown export (Notes on iOS and macOS 26), as a
    Markdown folder.
  - OneNote: exported to .docx from OneNote, then the .docx importer.

## Search

- On the device, over the pages it holds: titles everywhere, full text on
  computers and for the pages a phone keeps. Search covers every space by
  default, each result naming its space (app.md, Spaces).

## On each device

- Every device keeps the words of every page, sealed at rest as the catalog
  is: they open, are written and are searched with no connection.
- The files put into pages (pictures, films, sounds, any file) come when they
  are opened. "Keep on this device" in a page's menu brings those of the page
  and of every page inside it, rows of a database too; Pages' settings have the
  same for all pages. It is the shared piece (storage.md, Kept on this device);
  Pages says which files they are (`app/pages/src/pages_here.rs`). One added
  later, on any device, comes by itself after a sync. A deleted page is let go
  of. Ids: the page's own, `all`.
- Looking which files they are holds the documents for one page at a time:
  typing gets in between, however many pages are kept.
- Only the person's own pages. A photo that a page shows from Photos is
  Photos' to keep.

  | Threat | Met by | Tested |
  | --- | --- | --- |
  | Pages not read yet look gone, and what is kept is thrown out | an error, on which nothing goes | `pages_not_read_yet_let_go_of_nothing` |
  | A block names a file of another app, and it is brought and listed | only names of a page's files count | `a_block_that_names_another_apps_file_keeps_nothing` |

## What a box sees

- That a namespace exists, how many update objects each document has (by
  a keyed name), their padded sizes, when they are written, and the size
  and timing of `live` frames in a space while people type. It links what
  one reader key signs (shared-content.md, Who reads and writes).
- Never a title, a word, a property, a comment, a mention, a cursor, or
  who reads or writes.

## Threats and tests

Each threat has a test, named by what it shows; `core/pages` unless said.

```
T1  A box reads a page                 sealed objects and live frames only
    test: every object and frame a box stores or passes is scanned for a
    planted marker word; none holds it
T2  A restricted sub-page shows to     own namespace; the parent sidebar
    people with only the parent        stops listing it
    test: a parent-only reader's device holds no title, icon or count of it,
    and no later edit opens with the parent's keys
T3  A removed member reads new edits   a new epoch they never get
    test: removed from a boundary, their device opens nothing written after
T4  Comment access edits the page      tickets for c/ objects only; devices
                                       refuse page updates below Write
    test: a commenter's crafted page update is refused at the box and, sent
    another way, refused by every device, the page unchanged
T5  A member forges another's edits    peer IDs bound to device keys
    test: an update carrying another device's peer ID is refused whole
T6  A malformed update crashes or      size limits, imported into a fork
    corrupts the engine                first, fuzzed
    test: a fuzz corpus of mangled updates is refused with the document
    unchanged; the fuzz target runs in CI
T7  A snapshot rewrites history        snapshots signed with the version they
    (as in the 2026 Proton Docs        cover; devices holding the updates
    analysis, "Data-strophy")          compare the state at that version and
                                       flag and ignore a mismatch; updates
                                       kept 30 days after
    test: a snapshot dropping one paragraph is flagged by a device that has
    the updates, and not used
T8  A box or the Worker withholds      per-device sequence numbers and version
    updates                            vectors show the gap; other boxes read
    test: a box drops one update; the device names the gap and reads it
    from another box
T9  An old snapshot or update is       idempotent import; devices keep the
    replayed                           highest version they saw
    test: replaying every object again changes nothing
T10 Out-of-order or repeated delivery  the engine's merge
    diverges
    test: 200 updates delivered shuffled, each twice, converge (Benchmarks)
T11 Moves duplicate or lose pages      movable tree and list
    test: 300 random concurrent moves on each of two devices, and the
    two-way cycle, leave every page exactly once under the root
T12 Concurrent formatting goes wrong   Peritext-style marks
    test: the formatting cases of the Benchmarks converge as listed
T13 Publishing leaks other pages       a separate copy of the chosen pages
    test: a published page's copy holds no sub-page not chosen, no comment
T14 An embed grants more than its      references grant the referenced
    file                               objects only
    test: a page reader reads the embedded file and is refused its neighbour
T15 A notification leaks to Google     empty wake, preview sealed to the
                                       preview key
    test: the FCM payload of a mention is the one-byte wake or ciphertext
T16 An imported file exploits a parser size limits; fuzzed importers
    test: each importer's fuzz target in CI
T17 A formula hangs a device           no loops; 10,000 steps a cell
    test: the worst formula found by fuzzing stops within its steps
T18 Pasted HTML runs                   never inserted as HTML
    test: pasting a script, an event attribute and a javascript: link
    leaves plain blocks
T19 A guest creates pages              refused by devices
    test: a guest's signed new page is refused
T20 A revoked or lowered device       a device's claimed access position never
    edits offline, or backdates its    goes back past one it already used nor
    updates to when it had rights      past the receiver's newest; once revoked,
                                       nothing past the last sequence number
                                       taken before the revoke
    test: whatever position and sequence number a revoked device claims,
    nothing new of it is taken (a property test);
    what a line names is read by a device that never had it, what it does not
    name is refused
T21 Undo takes back or brings back     only this device's own edits, by letter;
    what is another person's           theirs since stays
    test: others' words, kinds and titles are there after any run of undos
    and redos, and both devices have the same page (a property test)
T22 Text undone or deleted stays       the steps are in memory only, dropped
    readable after a lock              with the documents at the lock, never
                                       written to disk or sent
    test: Pages opened anew has no step to take back
T23 A link or a colour someone else    web addresses and names of colours only,
    wrote runs or styles something     checked where they are written, read,
                                       opened and exported; no `href`
    test: a script's, a file's and an app's address, and a colour with
    more than a name, are refused, not shown and not exported
T24 A preview asks this computer or    https and public addresses only, looked up
    the home's network, or a site's    once and checked at every redirect; text
    file runs or fills the device      and a picture drawn anew, with limits
    test: private addresses, names and redirects are refused before they are
    asked; a small file that claims a huge picture is refused unopened
```

## Build plan

Each is one pull request, reviewable alone, in this order:

1. `core/pages/engine`: the engine behind our types, peer IDs from device
   keys, the signed update header, the fuzz target (T5, T6, T9, T10, T11,
   T12).
2. Storage layout: update objects, flushing, snapshots, checking
   snapshots, compaction; storage's two ticket changes (T1, T7, T8).
3. The feed's `live` frame and cursors.
4. Permission boundaries: the access record's `parent`, sharing further,
   restricting, moving between boundaries (T2, T3, T4, T19, T20).
5. The editor on computers: blocks, rich text, slash commands, drag
   handles, paste, undo (T18).
6. The editor on Android: composition and Gboard in the emulator walk.
7. The sidebar: nested pages, the spaces' sections, Shared.
8. Comments, mentions, assigning, the inbox and wakes (T15).
9. Databases: schema, properties, the table view, sorting and filtering.
10. Board, list, gallery, calendar and timeline views.
11. Relations, rollups and the formula language (T17).
12. Templates.
13. Page history.
14. Files and Photos embeds (T14).
15. Export: Markdown, HTML, PDF.
16. Import, one pull request each: Notion, Markdown folders, .docx,
    Evernote, Apple Notes (T16).
17. Search.
18. Publishing, once public links exist (T13).

## New libraries for approval

- The merge engine: `loro` (Merge engine, above). It brings 29 crates the
  lock file does not have yet: its own (`loro-internal`, `loro-common`,
  `loro-delta`, `loro-rle`, `loro_fractional_index`, `loro-kv-store`,
  `loro-thunderdome`, `generic-btree`, `serde_columnar` and its derive,
  `append-only-bytes`, `arref`, `ensure-cov`) and general ones (`ahash`,
  `arbitrary` and its derive, `archery`, `enum-as-inner`, `enum_dispatch`,
  `imbl` and `imbl-sized-chunks`, `leb128`, `lz4_flex`, `md5`, `nonmax`,
  `quick_cache`, `rand_xoshiro`, `xxhash-rust`). For comparison, `yrs`
  brings 2 (`yrs`, `smallstr`) and `automerge` 4 (`automerge`, `hexane`,
  `leb128`, `smol_str`).
- `quick-xml` as a direct dependency, for .docx and Evernote imports
  (already in the tree through another crate).
- No editor framework, no Markdown library, no PDF library: ours, or the
  system's.

## Against Notion

David, 2026-12-26: Pages is to be a clone of Notion. Where the two differ, ours is
wrong, unless end-to-end encryption forces it. This is what Notion's public help
pages describe, a feature a line, against the app with the pull requests that are
open. "Same" is by the code and the window's tests; each is still to be tried by
hand beside Notion's clicks and keys. The code, the icons and the words are ours.

Left out: Notion's AI, its plans and the controls of its business plans, its
connections to other companies' services, its API and its marketplace.

297 lines: 202 are the same, 51 differ, 44 are missing. A pull request that closes
one changes its line here.

The order: what a person meets in the first ten minutes (typing, "/", the handle,
selecting, tables in the page, the page's top, the sidebar, search), then sharing,
then the rest from the top.

### Typing and keys

| In Notion | Here | |
|---|---|---|
| Enter for a new line, Shift+Enter inside one | same |  |
| `# `, `## `, `### ` for headings | same |  |
| `- ` for a bulleted list | same |  |
| `* ` and `+ ` for a bulleted list | same |  |
| `1. ` for a numbered list | same |  |
| `a. ` and `i. ` for a numbered list | same |  |
| `[]` for a checkbox | differs | ours asks for a space behind it |
| `> ` for a toggle | same |  |
| `" ` for a quote | same |  |
| Three backticks for code | same |  |
| `---` for a divider | same |  |
| `**`, `*` and a backtick around words | same |  |
| `~` around words strikes them | same |  |
| Markdown typed in front of words that are there | same |  |
| A web address pasted over chosen words makes them a link | same |  |
| A pasted address asks: mention, bookmark or embed | differs | in an empty line; among words it is a link at once |
| Tab and Shift+Tab nest and un-nest | same |  |
| Ctrl+B, I, U, E | same |  |
| Ctrl+Shift+S strikes through | same |  |
| Ctrl+K on chosen words adds a link | same |  |
| Ctrl+Shift+H, the last colour again | same |  |
| Ctrl+Shift+M comments | same |  |
| Ctrl+Shift+E writes an equation | missing |  |
| Ctrl+D duplicates the line | same |  |
| Ctrl+Shift+arrow moves the line | same |  |
| Ctrl+Shift+0 to 9 turn the line into a kind | same |  |
| Ctrl+/ opens the line's menu, with a search field | same |  |
| Ctrl+Enter ticks, opens a page or folds a toggle | differs | opens no page |
| Ctrl+Alt+T folds or opens all toggles | same |  |
| Ctrl+Z, Ctrl+Shift+Z | same |  |
| Esc selects the line | same |  |
| Ctrl+A selects the line first, then the page | same |  |
| Shift+arrow and Shift+click select several lines | same |  |
| Alt+Shift+click adds a line to the selection | same |  |
| Delete, Enter and arrows on a selected line | same |  |
| Alt held while dragging duplicates | same |  |
| Space shows a selected picture on the full screen | same |  |
| Ctrl+N, a new page | same |  |
| Ctrl+K and Ctrl+P, search | same |  |
| Ctrl+F, find in the page | same |  |
| Ctrl+L copies the page's link | same |  |
| Ctrl+[ and Ctrl+], back and forward | same |  |
| Ctrl+Shift+U, up to the page above | same |  |
| Ctrl+\ hides the sidebar | same |  |
| Ctrl+Shift+L, light and dark | missing |  |
| Ctrl+T, tabs and new windows | missing |  |
| `:` and a name for an emoji | same |  |
| `@` for a page or a person | same |  |
| `@` and a day for a date, `@remind` | same |  |
| `[[` for a page | same |  |
| `[[` and `+` make a new page of the words typed | differs | by `[[`, not by `+` |
| Spell check | same |  |

### The "/" menu

| In Notion | Here | |
|---|---|---|
| Opens at "/" and finds as one types | same |  |
| Used last and most stand first | same | the four used last on this device |
| "/" with a colour's name | same |  |
| "/turn" and a kind | same |  |
| Duplicate, Delete, Move to, Comment | same |  |
| "+" beside the line opens the same menu | same |  |

### Kinds of line

| In Notion | Here | |
|---|---|---|
| Text, Heading 1 to 3 | same |  |
| Heading that folds | differs | every heading of ours folds; Notion has a kind for it, and content is put inside |
| Checkbox | same |  |
| Bulleted and numbered list | same |  |
| Toggle | same |  |
| Quote | same |  |
| Divider | same |  |
| Callout with an icon and a colour | same |  |
| Other lines inside a callout | same |  |
| Page in a page | same |  |
| Link to a page as a line | differs | ours is a link in the text, and is not under the page in the sidebar |
| Table of contents as a line | same |  |
| Table of contents at the page's right edge | same |  |
| Columns by dragging | same |  |
| Width of a column drawn by its edge | same |  |
| Code | same |  |
| Language and colours of code, with a search | same |  |
| Copy, wrap and caption on code | differs | Copy, and lines always wrap; no caption |
| Equation as a line | missing |  |
| Equation in the text | missing |  |
| Synced block | same |  |
| Breadcrumb as a line | same |  |
| Button that adds lines | same |  |
| Button that adds or edits rows, opens a page, asks or notifies | missing |  |
| Picture from the device | same |  |
| Picture by its address | same | JPEG and PNG |
| Video, sound and PDF from the device | differs | a PDF is a card, not shown in the page |
| File from the device | same |  |
| Files dropped into the page from the desktop | same |  |
| Bookmark of a web page | differs | ours is called Show preview |
| Live embed of a video, map or another site | differs | loaded by a click each time; its size is not one's own; YouTube may refuse |
| Size of a picture drawn by its edges | same |  |
| Alignment of a picture | same |  |
| Caption | differs | on pictures, not on films, sounds or files |
| Crop and shape of a picture | missing |  |
| Alt text | same |  |
| Link on a picture | missing |  |
| Picture on the full screen, its original, replace | differs | a press opens it, and only a photo can be replaced |
| Photo from Photos, file from Files | same | only here |
| Emoji of one's own | same |  |
| Date and reminder in the text | same |  |
| Person in the text | same | without telling them |
| Emoji under a line, as a reaction | missing |  |

### The simple table

| In Notion | Here | |
|---|---|---|
| "/table" in the page | same |  |
| "+" for a row and a column at the edges | same |  |
| Both at once from the corner | same |  |
| Column's width drawn by its edge | missing |  |
| Header row and column | same |  |
| Colour of a cell, row or column | differs | only of the words in a cell |
| Fit to the page's width | missing |  |
| Merge cells | missing |  |
| Several cells selected, filled with Ctrl+R and Ctrl+D | same | the words, without what is marked in them |
| Paste of several cells | same | ours can, Notion's cannot |
| Turn into a database | same |  |

### The handle and the line's menu

| In Notion | Here | |
|---|---|---|
| Handle beside the line under the pointer | same |  |
| "+" beside the handle | same |  |
| Drag to another place, beside another line, into a toggle | same |  |
| Several lines dragged at once | same |  |
| Drag from the margin to select lines | same |  |
| Selection of words over several lines | differs | whole lines are chosen, not words |
| Drag of a line onto a page | same |  |
| Right click opens the menu | same |  |
| Turn into, Colour, Duplicate, Move to, Delete, Comment | same |  |
| Turn into a page | same |  |
| Turn into a synced block, an equation | differs | a synced block, yes; no equations |
| Copy link to the line | same |  |
| Search field in the menu | same |  |
| Count of words and letters of what is selected | same |  |
| Suggest edits | missing |  |

### The bar over chosen words

| In Notion | Here | |
|---|---|---|
| Turn into, bold, italic, underline, strike, code, link, colour | same |  |
| Comment on the words | same |  |
| Equation | missing |  |
| Emoji as a reaction | missing |  |
| Link to a page by its name | differs | the words become the page's name |

### The top of a page

| In Notion | Here | |
|---|---|---|
| Title, Enter goes to the first line | same |  |
| Add icon: emoji, one's own, remove | same |  |
| Icon by chance | same |  |
| Cover: add, change, move, remove | differs | from the app's own, a file or Photos; not from an address nor a library of photos |
| Add comment at the top | differs | it opens the comments beside the page |
| Pages above this one, as a path | same |  |
| Linked from | differs | ours stands under the page, not above the title |
| When it was changed last and by whom | same | in the page's menu |
| New page offers a template, a table, an import | differs | it offers one's own templates; a table and an import are elsewhere |
| Star for the favourites | same |  |
| Share button | same |  |

### The page's menu

| In Notion | Here | |
|---|---|---|
| Undo, Redo, History, Duplicate, Move to, Copy link, Export, Import, Delete | same |  |
| Font: usual, serif, mono | same |  |
| Small text | same |  |
| Full width | same |  |
| Lock the page | same |  |
| Turn into a wiki, verified pages | missing |  |
| Notify me | missing |  |
| Count of words of the page | same |  |
| Present | missing |  |
| Archive | missing |  |
| Search field in the menu | same |  |

### Export and import

| In Notion | Here | |
|---|---|---|
| PDF, HTML, Markdown, with the pages inside | same |  |
| CSV of a database | same |  |
| Paper size and scale of a PDF | missing |  |
| Comments in the HTML | same |  |
| All pages at once | same | Markdown and HTML |
| Import of Markdown, a folder, Evernote | same |  |
| Import of CSV, Word, HTML, PDF, Google Docs | differs | CSV and HTML |
| Import of a Notion export | differs | its pages, pictures and tables; relations and rollups come in as text |

### The sidebar

| In Notion | Here | |
|---|---|---|
| Pages in pages, folded and opened | same |  |
| Drag into, out of and to the top | differs | not between two pages, and not to another section |
| "+" on a page and on Private | same |  |
| Menu on a page: rename, duplicate, copy link, move, delete | same |  |
| Favourites | same |  |
| Recent pages | same |  |
| Shared | same |  |
| A section for each team space | missing |  |
| Sections folded, moved and hidden | differs | folded, not moved or hidden |
| Sorted by last change | same |  |
| Views under a database | same |  |
| Width drawn by its edge, hidden and shown | same |  |
| Trash with a search and a filter | same |  |
| Delete for good; gone by itself after 30 days | missing |  |
| Drag into the trash | same |  |
| Inbox | missing |  |
| Templates | differs | each stands in the list of pages, and empty pages offer them; there is no gallery |

### Search

| In Notion | Here | |
|---|---|---|
| Titles and text of all pages | same |  |
| Opens over the page, with the pages seen last | same |  |
| Sorted by match, change or making | same |  |
| Only titles, in a page, by a person, by date | differs | only titles, and by when a page was changed |
| Exact words in quotes | same |  |

### Comments

| In Notion | Here | |
|---|---|---|
| On a page and on a line, answers | same |  |
| Resolve and reopen | same |  |
| On chosen words | same |  |
| Beside the line it is about | differs | ours is a count, and a panel |
| Edit and delete | same |  |
| Filter: open, resolved, a person | same |  |
| Reactions | differs | without one's own emoji |
| Mention in a comment | differs | people, not yet pages or dates |
| Name and picture of who wrote it | differs | the name and its first letter, no picture |
| On a property of a row | missing |  |

### History

| In Notion | Here | |
|---|---|---|
| Bar with the times, the page as it was | same |  |
| What changed is marked | same |  |
| Restore, copy out of it | same |  |
| Who made each change | same |  |
| Name a version | missing |  |
| Database put back with its rows | missing |  |

### Sharing

| In Notion | Here | |
|---|---|---|
| Share with people: full, edit, comment, view | differs | edit and view; not yet to comment, nor full access |
| Share with a space | differs | a page made in the space is its people's; one's own page cannot be moved there yet |
| Passed on to the pages inside, or cut off | missing |  |
| Change and take away access | same |  |
| Ask for access | missing |  |
| Link for anyone, with an end | missing |  |
| Publish as a site | missing |  |
| Who is on the page, and where | missing |  |
| Letters of others as they type | differs | between a person's own devices, some seconds later |
| Told of a mention, an answer, an assignment, an invitation | differs | of a mention in a comment, while Commonty runs |

### Databases

| In Notion | Here | |
|---|---|---|
| In a page and on a page of its own | same |  |
| From one to the other | same |  |
| Linked view of an existing one | same |  |
| Several sources in one database | missing |  |
| Row is a page: beside, in the middle, full | differs | beside or full, not in the middle |
| Next and previous row in the row beside | same |  |
| Templates for new rows | same |  |
| Duplicate, with or without the rows | differs | always with the rows |
| Lock | differs | locks the rows as well |
| Search in it | same |  |
| Sub-items | missing |  |
| Dependencies | missing |  |
| Automations | missing |  |
| Forms | missing |  |
| CSV brought in | same | as a new database |
| Limit on properties, rows shown in steps | same |  |

### Views

| In Notion | Here | |
|---|---|---|
| Table, board, calendar, gallery, list, timeline | same |  |
| Chart | missing |  |
| Feed and map | missing |  |
| Tabs: new, rename, duplicate, move, delete | same |  |
| Link to a view | missing |  |
| Properties shown and hidden | same |  |
| Property order in each view | same |  |
| Conditions, all of which hold | same |  |
| Conditions joined with "or", in groups | same |  |
| Sort by one property | same |  |
| Sort by several | same |  |
| Groups in a table, list, gallery or timeline | same |  |
| Groups in groups | missing |  |
| Groups hidden, empty ones too | same |  |
| Colour of a row by a condition | same |  |
| Board: cards dragged between groups | same |  |
| Board: cards dragged up and down, groups dragged | same |  |
| Board: by a person, several choices or a checkbox | same |  |
| Board and gallery: picture on a card, its size | same |  |
| Sum on a board's group | differs | only how many |
| Calendar: month, drag to a day, press a day to add | same |  |
| Calendar: week | same |  |
| Calendar: an entry over several days, drawn longer | differs | shown over all its days; drawn to another day, not longer |
| Calendar: Today, first day of the week | same |  |
| Timeline: hours to years | differs | weeks to years, no hours |
| Timeline: bars dragged and drawn longer | same |  |
| Timeline: table beside it, Today | differs | the names beside it, not the other columns |
| How rows open, for each view | differs | beside or full, not in the middle |

### The table view

| In Notion | Here | |
|---|---|---|
| Edit in the cell, arrows and Enter between cells | same |  |
| Column's width, order and hiding by the head | same |  |
| Rows dragged | same |  |
| Rows ticked, and changed all at once | same |  |
| Wrap the text of a column | same |  |
| Freeze up to a column | same |  |
| New column left or right of this one | same |  |
| Duplicate a column | same |  |
| Filter and sort from the column's menu | same |  |
| Sums: all, filled, empty, sum, average, smallest, largest, earliest, latest | same |  |
| Sums: unique, percent, median, range | same |  |
| Row's menu: open, delete | same |  |
| Row's menu: duplicate, copy link, move to, comment, change a property | differs | Without move to another table and comment: the row's page has its comments |

### Properties

| In Notion | Here | |
|---|---|---|
| Text | differs | without bold and links |
| Number | same |  |
| Number as money, percent, a bar or a ring | same |  |
| Select, several choices, with colours | same |  |
| Options renamed, moved and coloured from the cell | same |  |
| Status with its three groups | differs | a new row has none until one is chosen, and no filter by a group |
| Date | same |  |
| Date with an end, a time, a reminder | same |  |
| Person | same |  |
| Files | same |  |
| Checkbox | same |  |
| Web address | same |  |
| Email and phone | differs | the phone number is copied, not called |
| Formula | differs | smaller: no let, ifs, style, links or people |
| Link to another table | differs | no limit to a single row |
| Sum of linked rows | same |  |
| Made at, made by, changed at, changed by | differs | No filter and no order by who; both by time |
| Button | differs | sets cells of its row; adds no pages and opens none |
| ID | same |  |
| Place | missing |  |
| Change of a column's kind | same |  |
| Description of a column | same |  |
| Hidden when empty, order on the row's page | missing |  |

### Templates

| In Notion | Here | |
|---|---|---|
| Ready-made ones | differs | five; Notion has thousands, made by others |
| A page of one's own as a template | same |  |
| Kept in a list of one's own | missing |  |

### On a phone

| In Notion | Here | |
|---|---|---|
| List and page as two screens | same |  |
| Bar over the keyboard: +, @, comment, picture, indent, move, colour | missing |  |
| Columns one below the other | same |  |
| Page's menu, comments, history | same |  |

### As built: the top of a page

A page's sidebar entry holds how it looks beside its title and icon: `cover`, `font`,
`small`, `wide` and `lock`, each a value of its own, so that two devices change two of them
at once. All are optional; an app that knows none keeps them (tests/look-0.14.json and
look-main.json, written by the code of 0.14 and of main). They are the page's, for everybody
who has it. `cover` is `{"pick": one of the app's, "y": 50}` or `{"file": a picture of the
page, "y": 0 to 100}`; `y` is the part of the picture that is seen. A photo from Photos is
copied into the page first, so the cover goes along with a shared page and into a copy.

The lock is the window's: it draws a locked page to be read, and nobody can write in it by
mistake. It is no right, and refuses nothing of a device that did not know of it yet.

Favourites are the person's own, on any page they have. They stand in the document of the
person's private sidebar, as a map of pages with a number for their place.

### As built: how a view is drawn

A view keeps each of its choices as a value of its own in the database's document, so two
devices change two of them at once. All are optional: `by` (dates in groups by day, week,
month or year), `lanes` (the groups' order), `shut` (those left out), `noempty`, `paint`
(conditions, each with the `tone` its rows get; the first that holds counts), `date` and
`until` (the columns a calendar or timeline goes from and to), `span` and `week` (a week
in place of a month, 0 where it begins on Sunday), `scale`, `beside`, `card`, `size` and `open`.

A group of filters is stored as a filter on the name: `{"prop": "name", "how": "any" or
"all", "value": 1, "of": [filters]}`. A version that knows no groups passes over a way it
does not know, so it shows more rows, and keeps the filter. tests/drawn-0.14.json and
drawn-main.json, written by the code of 0.14 and of main, prove both.

The app filters and sorts; the window makes the groups (groups.js), for a row may stand in
several of them, and moving it between them changes only the value it was drawn by.

## Open

- Publishing so search engines find a page (plaintext, through Sites in
  compute.md) rather than only by link.
- Databases past about 50,000 rows: one document holds them (Benchmarks);
  splitting a database's rows over several documents is later.
- Whether a guest with edit may add sub-pages inside a page shared with
  them (accounts.md says a guest creates nothing; this keeps that).
- Pages on iPhone: with the iPhone app.

## Built and not yet

Built:

- `core/pages/core`, the rules without the engine: levels and permission
  boundaries (inheriting, sharing further, restricting, who holds the keys,
  when an epoch moves, where a boundary sits in the sidebar), the signed
  update header and its check (T4, T5, T19, T20, and the size and signature
  part of T6; the document's kind from the receiver's own records, never
  the header), storage names and the comment ticket's reach, flushing and
  compaction timing, gaps and repeats (T8, T9), snapshot claims (T7), the
  formula language (T17) and database views.
- `core/pages/engine`, Loro behind our types: pages as block trees with
  rich text, the sidebar's page tree, databases with movable rows, schema
  and views, comments and inbox entries; updates carrying only the
  device's own peer (T5), mangled updates refused with the document
  unchanged (T6), shuffled and repeated delivery (T10), moves (T11),
  formatting (T12), a guest's creations seen before import (T19), undo of
  the device's own edits, UTF-16 positions, snapshots with and without
  history.

Not yet: everything from step 2 of the build plan on (storage and sync in
the app, the `live` frame, boundaries as namespaces, the window).

### Delete for good (design, nothing of it built)

For a page in Deleted, and all the pages in it. It frees their space; a page that is
only deleted keeps all of its own, so that it can be put back.

1. **The question** names the page and how many are in it, and says what stays: copies,
   exports, and what a device that never syncs again holds. There is no Undo.
2. **The mark.** The section's list of pages gets `gone/<page>`: the day, and the device
   that asked. Optional and never taken back. An older app keeps it and goes on showing
   the page in Deleted; so the button is there only once every device of the person (in a
   shared space: of everybody who may write there) runs an app that knows the mark.
3. **From the mark on** the page is in no list, search or link. Nothing more is taken in
   for it and nothing sent. Words a device wrote before it heard are shown to the person
   there, who may keep them as a new page.
4. **Taking it out.** Updates, snapshots, comments and the page's own files go, and a file
   another page names stays. The proof is that of a covered update (Storage and sync): the
   mark stands in the list as read back from the boxes, and opened as a new device opens it,
   it names this page. In a space of the person's own any of their devices does it. In a
   shared one each device takes out its own writer's objects only, in its next turn; those
   of somebody who left are the owner's to take out.
5. **When there is room.** In a shared space's list at once, as each object goes. In
   storage once the time is over in which what is deleted can be recovered (storage.md),
   and a box that was off then erases it when it is back. The app names that day, not
   "deleted".
6. **The title** is in the history of the list of pages. It goes when that history is
   trimmed, after 30 days.
7. **Who may:** in a shared space the owner, and whoever has full access. Whoever may only
   edit can delete a page as today, and it can be put back.

Tests: a device that was away with unsent words; two devices, one putting the page back while
the other deletes it for good (it stays, unless the mark was first in the list); a file two
pages name; a writer who left; the app closed in the middle of 4; 0.14 and main keep the mark.

Decided: pages do not leave Deleted by themselves, as they do in Notion after 30
days, and there is no switch for it. Nothing is deleted for good yet.