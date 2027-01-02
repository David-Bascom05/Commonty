# Records

One shared store for small typed records over Commonty storage, used by every
app instead of each making its own. Approved by David, 2026-12-22.
What must be true of it, and how each is shown: [records-safety.md](records-safety.md).

## In five minutes

**Why.** Four apps each made their own signed change log. Two synced files in
released versions lose changes when two devices write. Each small write costs
storage about 444 bytes for ever, with a ceiling near 75,000 writes an account.

**What an app sees.** Tables of records. A record has an id and named
fields. Two devices changing different fields both win. The same field changed
on two devices apart: one value wins everywhere (or both are kept, for
passwords). Sets, counters and ordered lists work as you would expect.
Deleting can be undone until the deletion is cleaned up.

**How it syncs.** Each device appends signed, sealed batches to a log of its
own, outside the file catalog. A box sees how many batches there are, their
padded size and when they arrived, under scrambled names. Sync sends only
batches the other side lacks.

**How it stays small.** Now and then a device folds batches into a checkpoint
of sealed pages. Every other writing device checks the checkpoint against its
own copy. Only when all agree are the batches behind it deleted, and boxes keep
them 90 days more. A device gone for half a year is set aside so it cannot
block this; when it returns, its unsent changes are offered again, never lost.

**Who may write.** A signed, ordered list of writers. Removing a device or
member says how far its log counts: what the remover had seen stays, anything
after does not. The removed writer cannot move that line.

**The numbers we hold** (on a mid-range phone; tests on a laptop or CI hold a
quarter of the time):

| What | Budget |
| --- | --- |
| Open a store of 100,000 records and show the first list | 50 ms |
| A write: on screen at once, safe on disk | 5 ms |
| A query over 100,000 records, through an index | 5 ms |
| The same without an index | 50 ms |
| Merge 10,000 changes from another device, screen not held up | 100 ms |
| One small change, bytes sent | under 512 |
| Memory | grows with what is looked at, not with what is kept |
| A sync with nothing new, or one small change | 20 requests and 600 bytes down, at 10 and 10,000 records (`store/tests/cost.rs`) |
| Memory today, two devices of 100,000 entries in one test | at most 900 MB, 520 MB held (`store/tests/memory.rs`) |
| Storage over years | levels off with live data, not with history |

**Not for:** large files, page text and trees (Loro), Git objects, backup chunk
lists, model files, the Files tree, account logs.

## Threats

| Threat | Met by | Test |
| --- | --- | --- |
| A removed writer's later work has effect | cut-off per log in the access list | `sim`: `removed_writer` ; `proofs/model/Records` |
| A removed writer backdates or inflates to win | the cut-off is the remover's; an inflated number pins nothing | `sim`: `inflated_order` |
| A box alters, replays, reorders or withholds | signatures, per-log hash chain, sealed names | `codec` and `sim` fault tests |
| Two different batches under one number | a box keeps both, each under its number and a tag of its bytes; the log stops counting at the fork until the access list names one, and each copy moves to a new log and makes its own changes again | `sim`: `forked_log`, `store/tests/copies.rs` |
| Boxes apart take different changes of who may write | changes are added on the store's first box alone | `store/tests/copies.rs` |
| A copy of the app's folder lacks a file | what one file says of the others is checked before anything is read; a store is never begun over | `store/tests/copies.rs` |
| A bad disk, or a write cut off | the journal is cut only at the unfinished end of a write; anything else that does not read, or a batch that does not open, refuses the store | `core/tests/journal.rs`, `store/tests/confirmed.rs` |
| The app's folder comes back older, or two programs open it | one program holds the store; a sync compares this device's own log with each box and, where they differ, moves to a new log and brings the unsent changes | `store/tests/confirmed.rs`, `store/tests/histories.rs` |
| A lying checkpoint | every writer recomputes it before agreeing, and a newcomer checks each signed agreement | `sim`: `lying_checkpoint`, `a_newcomer_takes_only_what_every_writer_agreed_to` |
| Clean-up loses data | only batches under a settled checkpoint go | `proofs/model/Records`, `sim` |
| A removed device, helped by a box, forges a change of who may write, or a checkpoint | a link counts only if a device still listed signed it or a later one; a checkpoint only from a writer not removed, or one set aside whose device is still listed | `net/tests/records.rs` |
| Hostile bytes crash or exhaust a reader | bounded decoders | `tests/hostile.rs` |
| A crash loses a confirmed write | the local log is written and synced first | `sim` crash faults |
| A device with a wrong clock | no rule of merging or rights reads a clock | `sim` clock faults |

The tests named here are what each threat must have; Status, below, says which
exist.

## The model

### Records and fields

A record is `(table, id)`; an id is 16 bytes, the milliseconds it was made
and then 10 random ones, so that records made together stand together. A **cell** is
`(table, id, field, member)`: `member` is empty except for sets and counters.
Every write is to one cell and carries its own merge kind, so a device that
does not know a field still merges it and passes it on byte for byte.

| Kind | Rule | Used for |
| --- | --- | --- |
| latest | the highest stamp wins | almost everything; ordered lists (a position string as the value) |
| both | a write replaces the values its writer saw; the rest are all kept | passwords |
| newest | as *both*, shown by the writer's time, then stamp | watch position, "last used" |
| member | a set member is its own cell; adding beats a removal that had not seen it | labels, collections |
| counter | each writer keeps its own running total, under a name that begins with its log's (any other is not counted), and what it must add again after coming back with a new log stands beside that as a part of its own; the value is the sum of all | plays |

*newest* reads the writer's clock only to choose what to show among values
written apart. A write that saw a value replaces it, so a clock years ahead
pins nothing.

Deleting a record writes a *latest* field `deleted`. Edits made apart from the
deletion are kept on the record and shown with it among the deleted.

### Batches and logs

A log belongs to one writer (a device in one store). Batch `n` holds: the log,
`n`, the hash of batch `n-1`, what else its writer had seen (the highest batch
of each other log), an optional agreement to a checkpoint, and the writes. It
is sealed, padded and signed. A device applies a batch only when everything it
had seen is applied.

### Order

Git's rule (`docs/design/git.md`): each write is numbered one past what its
writer saw, with a fixed tie-break. A stamp is `(number, log, n, index)`; no
clock is read.

The number is stated in the batch and bounded: at most 2^20 for each batch the
writer says came before it. An honest number is always under that, even after
seeing a dishonest high one. A writer who states a high number wins values written apart from
theirs, which the tie-break would give them half the time anyway, and nothing
written after seeing theirs: nobody can pin a value. A batch numbered no higher than one
it says it saw is not taken, by anyone: an honest writer's never is. Checking the number against
the batches it saw would need batches that may since have been cut off or
cleaned up.

**A write that repeats one.** Bringing a deleted record back writes its fields once more,
and each such write names the stamp of the write it repeats. It is ranked by that stamp,
and between the two by its own: it stands right after the write it repeats, and before
every write that stood after that one. It keeps that one's time, too. So bringing
back never beats what a person wrote since, seen or not. A write said to repeat one
whose number is not below its own batch's repeats nothing. A count is never written so:
only its own writer writes it.

### What a change may carry besides

A change in a batch is, in this order: the table, record, field, kind, set member and
time; a byte of flags; the value, if there is one; what it replaces; and, if flag 4 is
set, the extra part. The flags are 1 (it has a value), 2 (it creates the record) and 4
(it has an extra part); any other bit makes the batch one of an unknown form.

The extra part is its length and then its items, at least one, in rising order of their
tags, each tag once. Numbers are varints in their shortest form.

| Item | Bytes |
| --- | --- |
| any | tag, length, that many bytes |
| 1, *repeats* | the number of the batch that held the first write; its log (16 bytes); its place in that log; the change's place in that batch |

A value kept in a checkpoint carries the extra part of its change, as its length and its
items after the value's bytes; length 0 if there is none. A reader **keeps an item whose
tag it does not know, byte for byte**, and passes it on in the checkpoint, so its
checkpoint is the same as everyone's. For the same reason such an item may never
change how writes merge: whatever does that needs a new batch format, which an older
version does not read and so does not agree over (Versions). An item 1 of another form
is refused with its batch.

### Rights

The **access list** is a signed, ordered chain: the account chain for a
personal store, a space's chain for a shared one. It admits logs and removes
them. A removal names the log, the last batch that counts and its hash.

- What counts is what the remover had seen. Work done apart from the removal
  does not count; it is listed to the person as not counted and kept 90 days.
- Others' work that followed a batch that no longer counts stays: what a batch
  saw is only waited for up to each log's cut-off, so nothing waits for a batch
  that will never count.
- A writer who comes back gets a new log. A log has one cut-off, ever.
- A change by a device that has since left counts for a reader only once a
  change by a listed device follows it, so every listed device must always be
  able to make one: removing the departed one's log is that change. Limits on
  what a member writes (not built) must keep this. A first try let a limited
  device change nothing, and a store where one listed device was limited by
  another, and that other by one since departed, could never agree again. Who
  limits whom comes from the space's membership, not from whichever device
  writes a link first.
- A member who may only read (an organisation's guest) is `Standing::Reads`:
  their device takes everything in and asks no box to take anything, neither a
  batch nor a link of the chain, so a box that lets them read alone is enough
  and they are in nobody's way. A writer made a reader is cut like one who
  left; what of theirs had not counted is put to them.
- Removing a member rotates the store's key (storage.md, Keys).
- Two admins removing each other apart: the chain is linear, so the second to
  reach it is refused, and by then its author may be removed. Access changes
  need the store's boxes; data writes never do.
- **The first box orders the list.** A sync is given all of a store's boxes, in
  the order every device has them, those that do not answer too, and a link is
  only ever added on the first. Two boxes that each took a different link under
  one number would leave their readers apart for good. A device that cannot
  reach the first box sends and reads as usual but cannot join with a new log:
  what it writes stays on it until it can, and the sync says so
  (`FirstBoxAway`). Losing the first box for good therefore stops changes of who
  may write until the order of the boxes is changed.
- A device that does not understand an access link stops writing that store
  until it is updated: an unknown kind of removal must never be ignored.
- **A link can grow.** It is `CRA2`, its number, the hash of the one before, whether
  it must be understood, its kind, and what that kind says, with its length. A new kind
  that need not be understood is passed over and counted by devices that do not know
  it; one that must be stops them. So a kind is added without a new form.
- **A checkpoint can be vouched for.** Where the first box lost the part of the list a
  checkpoint settled under, a device that still has it adds a link with the
  checkpoint's hash and all who could write then (records-safety.md, G2).

**When the first box is gone for good**, the next one takes its place. The order
is that of the account's boxes, which every device has from the account's own
signed records: by the box's key, those taken off the account left out. So taking
a box off is all a person does, and a box that is only away never causes it.

- *Devices hear of it at different times*, so for a while two boxes are first,
  each for some. That is the case of a first box put back from an older copy,
  which the store has to stand anyway: the list of the box that is first now
  stands, and what only the other has is said again after it, by whoever reads
  both. Every box has the whole list but for what was added since the last sync.
- *What was only on the lost box is gone.* A log admitted only there joins again
  and loses nothing. A removal only there is made again by the same rule that
  made it: whoever is off the account is closed by the next device that syncs; one
  a person pressed is noted on the device until it is on the list.
- *A new box may come first*, with nothing on it: it is given the list.
- *Tests*: `the_first_box_taken_off_the_account` and `a_new_box_that_comes_first`
  (`store/tests/boxes.rs`), random histories of two to five devices in which each
  hears in its own time, calls are lost, and the old box dies or goes on.

An earlier design had the control plane name the first box, with a number for
each move in the links' names. It is not needed: the account's records say the
same, are signed by the person's devices, and no server has a word in it.

### Checkpoints and clean-up

A checkpoint is the folded state at a **frontier** (the last batch of each log
it covers, with hash), as a paged list (paged-lists.md): the small root of the
list stands in the manifest, and the cells are in its 16 KiB pages, keyed by
table, record, field and member. Equal states give equal pages whatever their
history, so a change to few cells writes few pages, a page or two for each
level of the tree. So that a cell's key fits a page, a table's or a field's
name is at most 64 bytes and a set member at most 256; a larger value is cut
into pieces of 8 KiB.

A device keeps the pages of the checkpoint it stands on in one file of its
folder (`pages`, sealed as the boxes hold them) and reads a cell from them when
asked for; the journal names them by the checkpoint's root alone, and they are
synced before it does. In memory it holds only its latest changes: past 32,000
changed cells it puts them into pages of its own, which the journal does not
name and which are made again if lost. The next checkpoint is those pages with
the changes put in, the same list another device builds from scratch. A page
file lost or damaged is never read as less: the store refuses to open, or to
confirm a write, and [`Db::recover`] takes the checkpoint from a box again. The
read copy the app sees is a file too, read a sealed page at a time, at most
8 MB of them kept opened.

1. A device writes a checkpoint.
2. Each other open writer folds the same batches, compares, and puts its
   agreement in its next batch.
3. **Settled**: every open writer agreed. The batches it covers may go; boxes
   keep them 90 days.
4. A later checkpoint that covers those agreeing batches, and all that counts
   of every removed log, may also forget records deleted under the settled
   frontier. Every batch still to come saw
   that frontier, so none was written apart from the deletion. A batch that had
   not seen what was forgotten is not taken; its writer writes it again.

Replaced values and removed set members leave nothing behind: a device applies
a batch only after everything its writer saw, so a value once replaced cannot
arrive again. Restoring a deleted record writes its fields again where a clean-up
may forget them: not as new writes, but as repeats of the old ones (Order), so that
what another wrote meanwhile stands. A device that brought a record back and then
agrees to a clean-up that forgets it writes the rest it knows of the record in the
same way before its agreement.

A lying checkpoint never settles. A new device takes the last settled
checkpoint and the batches after it. The checkpoint carries each agreeing
batch as its writer signed it, so no one writer can hand a newcomer a state
of its own making.

**A writer that stays away** blocks settling. A writer removed on purpose
stays out; one set aside for silence may join again. After 180 days in which a device
has itself seen no new batch from it, that device removes its log at what is
held. Nothing is lost by a wrong clock doing this early: when the writer
returns it joins with a new log, takes the current state, and writes again each
unsent change whose cell nobody has changed since it saw it; the others are
listed for the person to choose. A change that creates a record now gone is
written again only if it was made having seen everything forgotten since.

### Versions

A batch and a checkpoint say their format. Unknown tables and fields are kept
and passed on. A table may name the lowest app version that may write it; an
older app shows it read-only. A device that cannot read a format does not agree
to checkpoints, so nothing it might need is cleaned up under it, and it is set
aside only by the 180-day rule.

### Boxes

A new object kind under `records/` in the owner's space. Every name below it
is a keyed hash or a number, and every object is an envelope: key generation,
signer, sealed bytes, and the signer's signature over all of it and the name.

| Name | Holds |
| --- | --- |
| `<store>/access/<number>` | one change of who may write |
| `<store>/l/<log>/<n>-<tag>` | a device's batch `n`; the tag is of its bytes |
| `<store>/cp/<access>-<after>` | the manifest of the checkpoint being agreed |
| `<store>/settled/<total>` | the newest agreed checkpoint: who agreed, and its manifest |
| `<store>/p/<page>` | one page of a settled checkpoint's list, named by a keyed hash of its own |

A box checks a put with the public key alone. It writes each name once: a
different second put is refused, except over a copy whose signature no longer
verifies. A delete moves the object aside and keeps it 90 days. So a box can
withhold or lose data but no device, not even a removed one that still signs
requests, can rewrite it. Batches are copied whole to every box that holds
records: coding a few hundred bytes into pieces costs more than it saves.

Order of release: boxes that hold log objects ship first, unused; apps write
them only to a box that says it can; the first app moves only when the oldest
supported box release can.

### Reading on the device

Reads never ask a box. The device keeps its own sealed copy:

- an append-only local log, sealed entry by entry, synced before a write is
  confirmed;
- tables in pages of about 4,096 records, held in columns (ids, stamps, value
  offsets, value bytes), each column of each page sealed by itself and read from
  the file when looked at, so a scan of one field unseals one column;
- declared indexes as sorted pages of `(value, id)`, comparing bytes;
- one word index: words for spaced scripts, pairs of characters for Chinese,
  Japanese and Korean, so it needs no dictionary;
- filters written in plain Rust. No SQL, no SQLite, no JSON, no allocation per
  field.

The word index and the indexes are built on each device and never synced.

## Using it

`commonty_records_store::app` is all an app touches: it declares tables and
typed fields, edits in one call that is written whole or not at all, and reads.

```rust
const NOTES: Table = Table::new("notes", 1);
const TITLE: Text = Text::new("title");
const TAGS: Set = Set::new("tags");

let note = db.edit(&NOTES, |e| {
    let note = e.new_record();
    e.put(note, TITLE, "Shopping");
    e.add(note, TAGS, "home");
    note
})?;
db.search(&NOTES, "shop");   // needs Indexes::words(&NOTES, TITLE)
db.sync(&keys, &boxes)?;
```

| Field type | When two devices change it apart |
| --- | --- |
| `Text`, `Bytes` | the later write wins |
| `Kept` | both are kept until the person picks |
| `Latest` | the latest by the writer's clock shows |
| `Set` | adding beats a removal that had not seen it |
| `Counter` | every addition counts |

The type fixes the merge, so an app cannot write a field two ways, and it
never sees stamps, logs, keys or files. `position(after, before)` gives a place
in an ordered list. A table declared with a higher version takes it over:
older apps show it read-only.

### The way in

**One store for each person, and one for each shared space.** Not one for each
app. Why:

- *Who may write is one question for a person's devices.* A store has one list
  of writers. With a store for each app, a removed device would have to be
  removed from a dozen lists, and until the last was done it would count in some.
- *A sync costs the same with one app or twelve.* A store with nothing new costs
  up to 20 requests. Twelve stores would make that 240, from a phone.
- *Clean-up needs every writing device to agree.* In one store any device's sync
  does it for all apps; an app that is opened once a year on a phone would hold
  up its own store for everyone.
- *A shared space has other writers and another key*, so it can't be in a
  person's store.

What speaks against it, and why it is not enough: an app reads and writes only
its own tables, but the code of one app could damage another's through a bug. So
the handle an app gets refuses a table that is not named after it
(`an_app_writes_its_own_tables_alone`). And one journal that does not open stops
all apps at once: they show their copy, and one recovery brings all back.

**What a box learns.** With one store: how many devices the person writes with
and when each sent something, in padded sizes. Not which app it was, nor how many
apps there are: the tables' names are inside. With a store for each app it would
see which of twelve scrambled names is busy at night, and could tell mail from
photos by rhythm and size. With a store for each shared space it learns that the
space exists and which device keys write in it. That is more than shared files
tell, where the order of writes is asked of the users service and a box never
sees who wrote. So nothing moves to a shared store that has to hide its writers
from the box (photos.md says what that means for shared albums).

**The device opens it, an app borrows it** (`commonty_records_store::home`).
`Home` is the store as the device holds it; `device.records("photos")` is all an app
gets (`app/device/src/records.rs`). An app says it keeps records, and what it wants
found quickly, in `Service::records`. It asks for no sync: the device makes one
behind the window after each change, each sync of the files and each signal that
another device wrote, one at a time, over all the account's boxes in the same order.

| An app can | How | What holds |
| --- | --- | --- |
| open | it does not: each app names its tables and indexes before the store opens | the first list shows from the copy on the device while the store loads |
| read | `app.read(\|db\| …)`: list, get, find, filter, search, a whole column or a few of each record (`rows`) at once | never waits for a box or a sync |
| know whether to read again | `db.turn()`: another number whenever what is read may differ, and each time the store opens | the same number is the same answer |
| judge as it writes | in an edit `e.holds`, `e.bytes`, `e.kept`: the store as it is then, what another device did and no screen showed yet included | nothing comes between the judgement and the change |
| write | `app.edit(&TABLE, \|e\| …)` | on the disk when it returns; whole or not at all |
| take back | `app.edit_undo(…)`, then `app.undo(&undo)` | puts back only what nobody wrote over since, and can itself be undone |
| hear | `Service::synced`, as for its files | an app reads again only what is its own |
| ask before it frees | `Device::heard_all`, and `records_heard` again right before | yes only if all that every device sent was read here (records-safety.md, G5) |

A lock closes it: what was read goes from memory and every handle still out
answers "locked". The folder lies in the account's own folder on the device and
goes with that when the device leaves the account.

**What a screen must show**, in one place for all apps, for the store is one
(`Device::records_shown`, `records_recover`, `records_dismiss`):

| What | From | What the person can do |
| --- | --- | --- |
| Changes that were not made again by themselves, under their app's name | `Care::unsent` | take one over, or let them go |
| A store that does not open | `Home::whole` | recover it; what could not be read is named |
| Something a box lost or holds back, or an app too old | `Care::withheld` | open the other devices, or update |
| How much is on this device alone | `Care::not_on_boxes` | wait before giving the device away |
| No box that keeps records | `Error::NoBox` | update a box |

A person sees them in Settings, Storage, under Changes (`changes.js`, by the
command `records`), and only what there is to know: on most days nothing.
`a_damaged_store_is_said_and_repaired_from_the_page` holds the repair.

`.github/tests/test_records_apps.py` holds the device to the first two.

**A shared space** is a store of its own, under the space's keys and name.
A sync cuts the log of a member or device no longer listed, at what the
syncing device has of it; rotating the key (storage.md, Keys) keeps what comes
after from them. A link a removed writer left unread is followed only if it
can hurt no one. One that can (it removes a writer still listed, or cuts off
what was sent) is taken off the first box, so it blocks nobody
(`a_removal_by_one_who_left_blocks_nobody`). Reading alone is the one limit built; a
limit on how much a member may write is not.

**The device's files.** The proofs cover merging and what may be forgotten.
They say nothing about files: what keeps a confirmed write on disk is tested,
not proved. An entry of the journal carries a sum over its kind and length and
another over all of it, so a bad length is never read as a short file. Only what
an unfinished write leaves is cut: the start of an entry, or zeros. Anything
else refuses the store, and the file is left as it is. So does a batch that
opens under no key held. One program at a time holds a lock on the folder.
Before a sync sends anything it compares the device's own log with each box's.
A box holding other batches under it means an older copy of the folder, or a
second one, wrote on: the log is closed at what the boxes hold, the device goes
on with a new one, and the changes not yet sent are made again, or kept for the
person where the same field was changed meanwhile.

**A folder that is not whole.** A copy of the folder, taken while it was
written, can lack any file. `log` names the device's log, `journal-<log>` holds
its batches, `state` all else the device alone knows, `access` who may write.
Where one is spoken of and not there, opening fails and names it
(`Missing`); no store is begun over it. `Db::recover` goes on with what there
is and names what was not there.

**The way back in.** A store whose journal will not open is opened with
`Db::recover`. The journal is set aside as it was, under a name of its own;
every entry that reads and opens is kept, wherever it lies; the stretches and
batches that did not are named to the caller; and the device goes on with a new
log, its unsent changes made again in it, numbered after all the old log had.
The old log is closed once all a box holds of it is read; if it turns out
closed below what had been sent, that part is made again too. A
key that is not held is not damage: nothing is touched. A recovery that is
stopped is finished by the next open.

**Only here.** `Db::not_on_boxes()` counts the changes made on this device that
no box has; an app says so wherever losing the device would matter. A box that
is full, or fails in the middle, does not stop the others, and the sync says so
at its end.

**What an app must call.** A change that cannot be put back by itself, because
the same field was changed meanwhile, waits in `Db::unsent()`. An app shows that
list on a screen, lets the person choose, and calls `Db::dismiss_unsent()`; when
`Db::open` fails on the journal it offers `Db::recover` and shows what it names.
Nothing opens a store without all three: `.github/tests/test_records_apps.py`
fails a crate that opens one and lacks one of the calls; for the person's store that
is the device. It sees that
the calls are made, not what the screen shows; the app's own tests show that.

**What clean-up may delete on a box.** Batches go only once two listed devices
agreed to the checkpoint over them, or the one that did is the only one listed,
so losing one device loses nothing. A checkpoint is believed from a writer
still open, or from a device still listed whose earlier log was set aside. A
device that has taken none of the checkpoints a box holds offers none of its
own. `store/tests/histories.rs` runs seeded histories of devices writing,
leaving, joining and staying away.

**Apps that merge whole files today** (`commonty_storage::merged::update`,
PR #483: Movies and Photos) move here, and their calls to it go: a record is
never kept both ways. Photos moves without an import (photos-records.md); what
follows is for the others. The import reads every version with that merge, and the
old file is still written until all of a person's devices have updated. An
app's own tie rule (Movies: restored beats moved to Trash) has to be kept by
how it types the field, and is checked when that app moves.

**Many changes go up as one.** Each write is a batch of its own on the device,
on disk when confirmed. A sync joins those that have not left the device before
sending them, so hundreds of edits are a few requests. A run is joined only
where its writer had seen the same all through it, never under a number that was
sent towards a box or that a box holds, and before a checkpoint says how much of
the log there is. The joined batch is in the same format, so older versions read
it. A crash before the upload leaves the old batches or the new, never a mix.

**No app waits for a sync.** `db.syncer()` gives a handle another thread syncs
with. It lets the store go around every call to a box, so the app reads and
writes while the network is waited for, and waits at most for the store's own
work; `db.refresh()` then shows what arrived. `db.sync()` is the same with the
caller waiting.

Joining again with a new log waits for no box either. What the boxes hold is
fetched with the old log left as it is: the app writes on into it, a log set
aside included, and batches that would fork it are not taken in. Then one local
step begins the new log, stands it on what was fetched, and makes again what was
not sent, the latest writes among it. The next steps of the sync close the old
log and admit the new one.

## What we took from others

Ideas only; no code copied.

### Loro for the merge

Loro (MIT) is approved for page text. The audit feared it picks a winner before
rights are judged. Tried with loro 1.21.2 (two devices setting one map key):

1. After importing both, the map shows the unauthorised value and offers no
   other.
2. A writer with the lower peer id wins by padding its own history first: the
   order is its to push.
3. Refusing the unauthorised update instead leaves a later, allowed write by
   someone who had seen it pending for ever: causality and effect are one.

So records merge by their own rules. Those rules are small (the table above),
judged before anything takes effect, and provable. Loro stays where it is
needed: text and trees.

### Removal

Read in code where it says so in the study (2026-12-22); Beelay's repository
could not be read.

| From | Concurrent removal, compaction, partial sync, old clients | Take | Leave |
| --- | --- | --- | --- |
| Anytype any-sync (MIT) | one linear access chain, a consensus node orders it; a change is judged at the access position its writer cites, so a removed member can cite an old one; snapshots trim memory, not storage; unknown access content already stored does nothing | a linear access chain apart from data | trusting a sequencer's signature; a position the writer chooses |
| p2panda (MIT or Apache-2.0) | strong removal: concurrent acts of the removed are filtered, mutual removals remove both; current access filters data; newer formats rejected | strong removal | the latest key chosen by timestamp |
| Keyhive (Apache-2.0) | both mutual revocations stand; a revocation records the content it had seen (its documents say nothing enforces that yet); chunked compaction is design only | the content cut-off in the removal | capability graphs and group key agreement, more than households need |
| Jazz (MIT) | classic: permission judged at the writer's own time, so writes can be backdated; keys rotate on removal; nothing forgotten | rotate with the removal, chain key versions | authors' clocks; removal by deleting a row |

### Storage and sync

| From | Take | Leave |
| --- | --- | --- |
| Evolu (MIT) | unknown columns held aside; bounded frames | range fingerprints that are XORs (a writer can collide them); history per column for ever |
| Automerge (MIT) | boundaries from hashes, so devices cut alike | whole-document snapshots; no forgetting |
| Loro (MIT) | a state at a point plus a tail; saying "too old" plainly | the caller choosing where to trim |
| LevelDB, RocksDB (BSD-3; Apache-2.0 or GPLv2) | rewrite only dirty pages; drop a deletion marker only when nothing older can exist | many levels: one checkpoint and a tail are enough |

None of the three libraries forgets history based on what every device has
seen; agreement on checkpoints is ours.

## Fuzzing

The simulator and the hostile-byte tests make their own inputs from a seed,
with no new library. A coverage-guided fuzzer (cargo-fuzz, a development-only
tool) would reach decoder paths that random bytes rarely do. It is worth asking
David for it for the nightly run.

## Status

Built: `core/records/core` (batches, merging, rights, checkpoints, clean-up,
the journal) and `core/records/sim` (devices, two faulty boxes, crashes,
removals and rejoins from a seed, against a reference model). Proofs of the
model: `proofs/model/Records`.

Also built: `core/records/store` (sealing with the store's key generations,
signing with the device key, the signed access chain, the journal file, sync,
checkpoint publishing and clean-up) and the box's rules
(`core/storage/net/src/records.rs`; a box says it keeps records in its free
space answer), tested through real box servers.

Also built: the app interface above (`core/records/store/src/app.rs`). The
read copy is kept on the device with what changed since laid after it, so
opening 100,000 records and showing a first list takes about 9 ms while the
store loads behind it; a copy that does not match the journal is passed over.
A device writes before it has reached any box, and joins at its first sync.

Also built: the way in for apps (`store/src/home.rs`, `app/device/src/records.rs`),
tested with two devices and a box that is away, old or slow
(`app/device/tests/records.rs`). Not built: the screen that shows `records_shown`,
which comes with the first app, and a shared space's store.

Also built: the 180-day set-aside and the return from it
(`store/src/rejoin.rs`), tested through a real box.

Also built: the read copy (`view`, `words`): columns in sealed pages opened
when looked at, declared indexes, the word index, changes laid over it.

Budgets held by tests, as measured in the sandbox this was built in, against a
quarter of the phone's budget, with no cipher:

| What | Measured | Allowed |
| --- | --- | --- |
| Merge 10,000 changes | 7 ms | 25 ms |
| Open a read copy of 100,000 records and list | 0.06 ms | 12.5 ms |
| Open a store of 100,000 records and list | 9 ms | 50 ms |
| Query through an index (25,000 found) | 0.4 ms | 1.25 ms |
| Query without an index | 1.4 ms | 12.5 ms |
| A small change | under 512 bytes | under 512 bytes |

A write safe on disk takes 0.2 ms in the sandbox; no phone or laptop has
measured it. Not yet held: memory (an opened page is kept until the copy is
rebuilt, and the store holds everything once loaded).

The rules that decide whether a writer had seen enough, whether deleted
things may be forgotten and how great a batch's number may be are a crate of
their own (`core/records/rules`), translated to Lean and proved
(`proofs/code/records-lean`): a yes to forgetting gives the model's clean-up
theorem its hypotheses. The fold around them is only tested.

A checkpoint being agreed is read once by each device, not on every sync.
A sync offers a checkpoint by itself once 256 batches or 1 MiB sit above the
settled one, which keeps logs short.
A settled checkpoint goes page by page: a later one sends only the pages that
changed, a device fetches only the pages it lacks, and one that holds the
checkpoint puts back a page a box lost. A page ends at about 4,096 records or
4 MiB, so no object outgrows what a box takes.

Not built: see the pull request's Handoff.
