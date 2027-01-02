# Photos on Records

Status: built 2027-01-01 (`core/photos/store`: facts.rs, letting.rs, parts.rs; the
simulator named below is `tests/model.rs`). Photos' facts are in the person's Records store
([records.md](records.md), The way in) and its bytes in files. Where a section
of [photos.md](photos.md) describes a file of facts (`photos/e`, `photos/a`, `photos/ad`,
`photos/marks`, `photos/gone`, `photos/settings`, `photos/state`), this one takes
its place.

## What is a record and what a file

| Thing | Where | Why |
| --- | --- | --- |
| A photo's details, Favourite, Hidden, Trash, caption, edits, deletion | records | small, changed alone, by several devices |
| Albums, what is in them, their order; how long Trash keeps | records | the same |
| Originals (`photos/o`), pictures (`photos/s`, `h`), tile packs (`photos/p`) | files | large, or made again from the original |
| The editor's colours (`photos/colours`) | file | one short list in an order of its own, joined as a whole; Records would give it nothing |
| A collage (`photos/collages`) | file | a document of pages and tiles that only makes sense whole, joined by its own rule; its picture in the library is an entry like any other, whose `collage` names it |
| The recent cache, an import's list, what waits on this device | this device | nobody else needs it |
| Shared albums, the family library | files of their shared space | Records is the wrong base for them today: see below |

**Shared albums and the family library stay as they are.** A box takes a write to a
shared space only on the users Worker's ticket, so that it does not learn who wrote
(photos.md, Prerequisite). A Records batch goes to the box under its writer's device key
and the store's list of writers is kept by the box itself: it would learn which
devices write to the album, and when. An album entry also counts only as its adder
signed it, and the box's gate lets members read exactly what the entries name; both
stand on the entry being a file of its own. Once Records has a sealed writer and the
ticket for shared spaces, this can be looked at again.

## The tables

One record a photo, `photos.entries`, with a random id. Each fact is a field of its
own, so a favourite on the phone and a caption on the computer are both kept with no
code of Photos' own.

| Field | Kind | Holds |
| --- | --- | --- |
| `file` | one value | what its file is: fingerprint, original's name, bytes, size, kind, name, camera, place, length, source, whether the file says a date; a version number first |
| `remade` | one value | the same of a saved copy that became a file of its own: it is that from then on, but for an edit of another file |
| `files` | set | each file a saved copy ever became, as `remade` has it, for the edits that are of it |
| `made` | set | every file a saved copy was to be made, written before it is stored: one that is not its file, as after a cut-off, may go |
| `taken`, `caption`, `favourite`, `hidden`, `where` | newest | the date and its offset; the words; yes or no; a place put right |
| `own`, `right`, `date`, `stands` | newest | what the file said before the first correction; "this date is right"; the date and the place a person said |
| `said` | set | every date and place that was ever said: of two said apart the newer shows and the other is still here |
| `people`, `archived`, `with`, `bare`, `import`, `touched`, `copyOf`, `approved`, `series`, `collage`, `mark`, `film`, `looked` | newest | the facts later parts of Photos know (`Item::other`), each by itself |
| `in` | set | `library` and `kept`: see below |
| `trashed` | newest | when it went to Trash; means something only while it is there |
| `edits` | kept | the whole recipe, and before it the name of the original it was drawn on where that is not the one in `file`. Two devices' edits at once are both there: the one shown is the same on every device, the other is offered, and a save takes the place of exactly those its maker was shown |
| `gone` | kept | deleted for good: when, and by which device ("<seconds> <device>") |

**Newest** means: of two values written apart, the one written later by its writer's
clock shows, on every device. A value written by someone who saw another always takes its
place, whatever the clocks say, so a clock that is years ahead pins nothing. Taking
something off ("not a favourite") is a value too, for the store's own empty value only
takes away what its writer saw. **One value** is for what never differs.

A fact that is not in this table is refused when it is written, and said: kept nowhere, it
would be gone at the next opening. A new one is one more line in `FACTS`, and an older app
passes over the field and leaves it as it is.

`in` says where a photo is:

| `in` holds | `gone` | The photo |
| --- | --- | --- |
| `library`, `kept` | | is in the library |
| `kept` | | is in Trash |
| nothing | yes | is deleted for good |
| anything else | | is in the library: a doubt never hides or deletes |

Moving to Trash takes `library` out, deleting for good takes `kept` out and writes
`gone`, and putting back adds both. Records' rule for sets then is the rule Photos
needs: an adding that did not know of a removal stands, whatever the clocks say and
whichever arrives first. An entry is never deleted as a record: a deleted record is
forgotten at a clean-up, and then "deleted" could not be told from "not heard of yet".

`photos.albums`, one record an album: `name`, `about`, `cover`, `by_hand` (newest),
`created` and `in` (set: `kept`). `photos.in`, one record for a photo in an album,
its id made from both, so two devices adding the same photo make one: `album`,
`photo`, `place` (a text between its neighbours', so a move writes one record) and
`in`. Deleting an album writes one field, however large it is, and its Undo one more.
`photos.aside`, one record for an edit another took the place of. `photos.settings`: one
record with a fixed id.

**A saved copy** (`copyOf`) names its original's bytes as its own file, so they are needed
for as long as it does. When the photo it was made from is gone for good, the copy is drawn
and becomes a file of its own in one write: `remade` set, its edits and `copyOf` taken off.
An edit belongs to the file it was drawn on, and names it. So one that a device saved just
then, not knowing, or on the file that another device's took the place of, shows on the
picture its maker saw: the entry is that file until the edit is drawn too, and the file is
needed meanwhile. Where it is nowhere any more, not in storage's history either, the edit is
taken off and the picture there is stays. Of two edits of different files one shows, the same
on every device; the other is not offered, for it is of another picture, and the next save
takes its place.
What is not kept: an edit *taken off* a copy by a device that did
not know the copy was drawn with it at that moment. "No edit" cannot be told from none, and
the original is one the person deleted for good.
A copy counts as left alone only where its original is surely deleted: one whose entry has
not come, or does not read, is not.

**A video that is part of a photo** (`with`) is an entry with an original of its own. It is
in no view while its photo is there, and shows by itself once that is gone.

**An import's photo is untouched** while no person changed it: a person's change of any
part writes `touched`, edits too, and an import's own changes do not. Nothing ever takes it
off, so both made apart leave it changed.

A value this version cannot read, an entry without `file`, a later version number: the
photo is shown as far as it reads, is not changed, and counts as needed everywhere
below.

## When an original may go

The bytes of `photos/o/<content>` may be freed only when it is certain that no device
still wants the photo. Everything here frees all it judged or nothing. A pass goes in
this order:

1. **Everybody was heard, now.** `Device::heard_all`: in this sitting one sync had the
   list of every box of the account and read the newest of every device they name, for
   files and for records. A box away, a batch that does not read, a newer app's batch, a
   sync that gave way: no. Not known is no.
2. **What needs it is read from the store as it is then**, not from the library in
   memory: every entry that is not deleted for good, every one that does not read, the
   changes of this device not sent yet (they are in the store already), those listed as
   not put back (`Care::unsent`), every shared album and family library this person has
   photos in, and every part of Photos that says it needs one (`parts.rs`, the one place
   for that). One of them not read, or of an unknown form: the pass ends.
3. **The deletion is a fact and old enough.** A content may go only if it has entries and
   all of them are deleted for good; a file no entry names is left alone. How old is
   core's to say, `commonty_storage::held`, for Photos as for Backups: 30 days and a step
   watched by this device, and 30 days since the date the deletion carries. What is
   watched is the *deletion*: the content with all its `gone` values. Deleted on two
   devices it is one, by the later date; put back and deleted again it is another and
   waits anew. So is the version of the file part of it: a file that came meanwhile under
   the same name starts a wait of its own, and one saved after the deletion is never judged,
   for it may belong to a photo not heard of yet. A `gone` dated in this device's future
   ends the pass.
4. **Asked again right before each one**: `Device::records_heard`, and the entry as the
   store has it then.
5. **Exactly what was judged goes**: the versions of the file seen in step 2, by
   `delete_version`, never one saved since.

Nothing is written down between the steps. Broken off anywhere, the next pass finds the
same facts and the file there or not. A freed original leaves its entry as it is, so the
deletion can still be told from "never heard of" in ten years.

**Where the certainty comes from.** Each device's changes are one numbered, chained log.
"Heard" means that as of this sync every log was read to the end its box has, so a
putting back that was *sent* is always seen. What is left is one made on a device that
was not in reach and did not know of the deletion.

Records' settled checkpoint can tell even that. A checkpoint is settled once every open
writer agreed to it, and a device agrees in a batch of its own log, after all it wrote
before. So when a settled checkpoint covers the deletion and the logs are read up to the
agreements, every device had read the deletion, and whatever it wrote without knowing of
it is here. No device can then still hold a wish to keep the photo that nobody knows of.
That is certain, and no clock has a part in it.
(Both are proven of a model: `proofs/model/Photos/Devices.lean`.)

Photos does not *wait* for it. It can take 180 days with one device in a drawer, and a
device long away holds nothing up (decided 2027-01-01). So there are two steps:

| | Needs | Afterwards |
| --- | --- | --- |
| The file goes from the library (this page) | core's hold, and everybody heard | its bytes are an old version in storage's history |
| The old version goes (storage's) | nothing does it by itself today | the bytes are gone |

The second is the one that cannot be taken back. Whatever does it one day asks for the
settled checkpoint first, or the closing of the silent device's log after 180 days.

**A device long away.** It comes back with a photo put back that the others deleted for
good and freed. Its adding of `kept` did not know of the deletion, so the photo is in the
library again on every device. Any device that then finds a photo in the library without
its original puts it back from storage's history, by itself, if

- everybody was heard (the original may be on its way),
- the entry is not deleted for good, and
- the bytes are that photo's own: its size and its keyed fingerprint, worked out anew.

Away for more than 180 days, its log was closed; what it did is then asked about
("Not put back by themselves", records.md) and not done by itself. The photo's history is
there either way.

**What guarantees the history.** Today no app lets an old version go: only the storage
command does, when it is run, and it keeps all versions of a file that does not change
often. Nothing else is counted on, home-loss protection's 90 days least of all. One
thing in core is too weak: under a folder's own rule an old version is aged by when it was
*saved*, so a photo of ten years ago deleted yesterday would go at once. No app sets such
a rule. It is mended in core for everybody: no version of a deleted file goes before the
deletion is as old as `held` asks.

## Trash

Trash keeps its setting, as the person chose it. A photo's time is over when the date it
went there is that long ago **and** this device has watched it there for so long, counted
as `held` counts, so that a wrong clock on either device empties nothing early. "Empty
Trash" and "Delete for good" take the photos shown, at once: that is the person's word.
A photo's pictures and tile go as it is deleted for good; put back, they are made again
from its original. Photos' week after the mark, its grace and its rule on how old a view
may be are gone.

Before photos leave Trash for good each part of Photos is asked which must stay
(`Part::stays`): those two approvals took between them, each for the other, are on their way
back, and a collage first keeps its own picture of a photo it shows. A part that cannot answer
keeps them all. A photo that changed after the parts were asked (put in Trash anew, hidden,
edited) is not what they answered for, and waits. A photo a collage shows and has no picture of
keeps its original (`Part::needs`).

Once a day a device does all of it: what is over its time leaves Trash, then the pass
over the originals. Only a pass that came to its end counts as the day's.

## Speed

| | At most | How |
| --- | --- | --- |
| First list, 10 to 100,000 photos | 50 ms | the months and the newest month's photos straight from the store's columns; the library the screens know is read behind it |
| A favourite on the device | 5 ms | one record written; the library in memory is in 256 parts, and a change copies one |
| A favourite sent | 512 bytes | one field of one record |

Measured at 100,000 photos on a 4-core server, one photo in five with another under it:
first list 37 ms, a favourite 1.2 ms and 275 bytes. What shows as one in the timeline
(photos-similar.md) is in it too, from what this device last worked out. The first list
reads no photo's `file` but those of the month it shows: an entry a newer app wrote, which
does not read here, counts in an older month until the library is read a moment later.

Records by itself, 100,000 records, measured: an edit 0.6 ms, a small change sent 258
bytes, its first list 2 ms.

## What a box learns

That the person's devices wrote a batch, when, and about how large: as for all records.
It does not learn that it was Photos. It sees originals freed, as before. It no longer
sees one file for each photo's facts.

## Attacked before it was built

| Attack | Outcome | Test |
| --- | --- | --- |
| A put back and B deletes for good, neither knowing of the other, clocks years apart | the photo stays: an adding stands over a removal that did not know of it | simulator: `clocks_that_are_years_wrong` |
| The entry arrives without its `in` (a batch kept back, a later version's) | a doubt: in the library, needed | `a_doubt_is_needed` |
| A box hides a device's last batches | the other boxes' names for that log disagree, or there is one box and it *can* hide them: heard says yes wrongly. The bytes are then in the history, and the putting back brings them | simulator: `boxes_that_lie` |
| A box refuses the history's pieces later | the restoring says so and is tried again; the entry stays | simulator: `several_devices_and_boxes_that_fail` |
| Two entries share one original, one deleted | the other needs it | `a_twin_keeps_the_original` |
| The same bytes added again while the deletion waits | a new entry with a file of its own: what is not in the library is never leaned on | `never_leans_on_a_deleted_original` |
| The same bytes added again under the same name just as the pass frees it | the version judged goes, the new one stays | `frees_only_what_it_judged` |
| A putting back of this device, made while the pass runs | the entry is read again right before; the change is in the store when the person is told | `put_back_while_it_frees` |
| A putting back sent by another device during the pass | asked again right before; between that question and the deleting, the history has it | simulator: `boxes_that_lie` |
| A device whose clock is in 2099 deletes for good | a date in the future ends the pass: nothing is freed for anyone until that day. Nothing is lost, and the screen names it | `a_date_to_come_frees_nothing` |
| A device whose clock is in 1999 moves to Trash | the other devices watch it there for the whole time | `trash_is_watched` |
| The file of what was watched is lost or damaged | counted anew: later, never sooner | `the_watch_lost_starts_anew` |
| The records store is empty: a new device, a recovery, a wrong folder | no entry names the originals, and a file no entry names is never freed | `an_empty_store_frees_nothing` |
| An older or newer app on another device | its batch does not read: heard says no | core: `heard.rs` |
| Killed at any write | the next pass goes on; putting back twice gives the same bytes | simulator: `killed_anywhere_with_all_of_it_at_once`; `each_step_killed_at_every_write`, each step cut at every one of its writes in turn |
| A deletion and a long-away device's favourite, caption or edit | the photo stays deleted, as only a putting back says "keep" | simulator: `several_devices_and_boxes_that_fail` |
| Photos deleted for good pile up as records | about 300 bytes each, for good. 10,000 deleted photos are 3 MB | accepted |
| Their captions and places stay, sealed, in the person's own store | a putting back needs them | question below |

What is weaker than before: with one box that lies, an original can leave the library
though another device put the photo back. It comes back from the history, if that box has
not thrown that away too, which it could do to any file.

## Questions

- Should a photo deleted for good lose its caption, place and name from the records too?
  Advice: not yet. A device that was away could then put back a photo without them. It can
  be done with the history's second step, when nothing can want them any more.
- When should storage let old versions of freed originals go, as until then they count
  against the person's storage? Advice: once a settled checkpoint covers the deletion, and
  never without one; until that is built, never.

## No longer readable

What versions before this stored of Photos' facts is not read: libraries, albums, edits
and Trash made with them are not shown. Their files are left alone: nothing erases them.
The originals are there, and can be added again.
