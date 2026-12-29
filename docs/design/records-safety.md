# Records: what must be true

The properties the shared database ([records.md](records.md)) has to keep, so
that nobody loses or is shown a wrong record. Each stands first in plain words,
then exactly. **Rests on** names the assumptions below; **Code** is where it is
decided; **Today** says how it is shown now, in one of four words:

- **code**: proved in Lean about the Rust itself, translated by Aeneas.
- **model**: proved in Lean about a description of the Rust. Nothing but tests
  says that the Rust does what the description says.
- **tested**: tests or the simulator look for a counterexample.
- **not shown**: nothing would notice if it were false.

**Was false** names the bugs, numbered below, whose tests broke it until they were
mended; those tests stand in the gate now. No app stands on Records and no release
holds it, so nobody was hurt by any of these.

## What is assumed

These are the only things taken on trust. All else is to be shown.

| Name | Assumed |
| --- | --- |
| *Crypto* | Nobody signs for a key they do not hold; sealed bytes that were changed do not open; two different contents never have one hash. |
| *Disk* | What a sync reported done stays. A rename shows the old file or the new, and stays once its folder is synced. Nothing is assumed of what was not synced, or after a sync that failed. |
| *Random* | A new log's id, and a new record's, is never one that exists. |
| *Members* | The account's or space's own list says truly which devices belong. Records does not decide that. |
| *One program* | The system's file lock lets one program at a time have the folder. |
| *Keys* | The device holds the key generations its data was sealed under. |

Boxes are assumed to do nothing right, other members are assumed honest only
where a line says so, and no clock is assumed right.

*Confirmed* means that the call that wrote the change returned without an error.
*What counts* is a log's batches below its cut-off in the list of who may write.

## A. A change that was confirmed is not lost

**A1. Once a change is confirmed it is there, whatever stops the program and
whenever: by itself, with no box asked.**
Exactly: for every history and every point at which it stops, what opens
afterwards holds every change confirmed before, or opening fails and names what
cannot be read. The same holds of what a recovery opens, less what it names.
Rests on *Disk*, *Keys*, *One program*. Code: `replica.rs` `write`, `open`,
`rewrite_journal`; `journal.rs`; `rejoin.rs` `switch`, `recover_locked`.
Today: tested (`journal.rs`, `confirmed.rs`, `power.rs`, `full.rs`). **Was false**: 5, 8, 9, 74, 78.

**A2. A change is there whole or not at all.**
Exactly: after any stop, of each edit either all writes are held or none.
Rests on *Disk*. Code: `disk.rs` `frame`, `entries`; `journal.rs` `replace`.
Today: tested, for every place an entry can be cut (`journal.rs`).

**A3. Damage is said, never passed over.**
Exactly: a journal, page or file with any byte changed, or missing, is never read
as one that holds less; only the unfinished end of a last write is cut. Recovery
does without a damaged `state` or `access` as it does without a missing one.
Rests on *Crypto*. Code: `disk.rs` `next`; `files.rs` `check`; `checkpoint.rs`.
Today: tested, for every bit of a journal and a bad bit in each byte of the other
files (`hunt.rs`, `damage.rs`). **Was false**: 29, 51, 73.

**A4. After a sync to disk has failed, nothing is confirmed that rests on what
that sync was to keep.**
Exactly: from the first failed append, sync or rename, no write is confirmed until
all that is held has been written again and synced. Opening again is not enough: a
system may give back from memory what never reached the disk, and call the next
sync done. So a failure takes the file `synced` out of the folder, and a store opened
without it writes every file anew before it is written to. Where that cannot be done
(a full disk), it can be read and not written.
Rests on *Disk*, and that the program is not killed between the failed sync and the
next call, which removes the file. Code: `replica.rs` `append`, `broken`; `files.rs`
`doubt`, `write_anew`. Today: tested with failing disks in the simulator, and with each
sync of a history failing in turn and the power going at any moment after
(`power.rs`); a clean-up of old pages that fails at each of its steps (`rules.rs`).
**Was false**: 19, 42, 83.

**A5. Moving to a new log is one step: everything is under the old log or
everything is under the new one, and neither is thrown away while anything needs it.**
Exactly: at every point of `switch` the log that `log` names has its whole journal
on disk, and a journal is removed only when no name leads to it and all it held
counts elsewhere or was made again.
Rests on *Disk*, *Random*. Code: `rejoin.rs` `switch`, `carry_over`, `close_left`.
Today: code for where the old log ends (`rules::leave`: `what_stays_can_count`, each
batch that stays is on a box or can still be sent; `made_again_never_left`, none that
may have left is made again before the old log's known end, or the count is put to
the person); tested by `power.rs` and `killed.rs` for the steps, and by `deletes.rs`: an old journal
goes only once each batch in it is on this disk in the new one or was made again, and
a log the list does not name is not taken for one never sent. **Was false**: 8, 9, 34.

**A6. A step that cannot be finished changes nothing.**
Exactly: every operation that returns an error leaves held what was held.
Rests on nothing. Code: `replica.rs` `rewrite_own`, `gather`, `start_from_head`.
Today: tested for `rewrite_own` (`contract.rs`), not shown for the others. **Was
false**: 12, 67, 72.

## B. Devices that hold the same show the same

**B1. Devices with the same changes show the same records, in whatever order,
however often and in whatever pieces they came.**
Exactly: what is shown is a function of the set of batches held, the list of who
may write and the settled checkpoint. Not of arrival order, repeats, or restarts.
Two devices on different links of the list, or of which one has not yet taken the
settled checkpoint, may differ until both have synced. Where devices with different
links each settled a checkpoint, unknown to the other, all go on from one of the two: the
one that counts no log past where the list closes it, else the one made under more of the list.
Rests on *Crypto*. Code: `replica.rs` `advance`, `ready`, `chosen`; `state.rs`
`apply`. **Was false**: 17, 25, 53, 64, 65, 66, 72, 85, 112, 114, 121. Today: code for which of two
writes to a *latest* cell stands and that any order of the same writes leaves the same one,
repeated ones among them (`gives_way_eq`, `any_order_same`; given B3, and that `apply` asks the
rule each time, which is tested); model for the other kinds (`merge_any_order`, `latest_one`: that a function
of a set has no order; the loop in `advance` is where an order could enter, and it
is only tested, by the simulator).

**B2. A change is never shown before those its writer had seen.**
Exactly: a batch is applied only when, for each log, all its writer had seen and
that counts is applied. One exception, on one device and for a while: the list may name
a writer only after this device had read, and written on, a batch whose own writer had
seen that one's. What was shown and written here then stands as it did, and all is put
in order once the rest is here. The other way round, a batch that had not seen what is
first to be seen never counts, and what others wrote having seen it does not wait for
it. The device that wrote it shows it until its next whole sync, which makes it again
or asks. In both cases the device agrees to no checkpoint until then.
Rests on *Crypto*. Code: `ready`, `find_lacking`, `find_shut`, `rules::saw_all`. Today: code for the comparison
(`saw_all_spec`); tested for the rest, each check by a test of its own (`rules.rs`).
**Was false**: 18, 32.

**B3. An honest device never puts two contents under one number.**
Exactly: for a log, no two batches with the same number and different bytes are
ever sent towards a box by one copy of a folder, also when an answer is lost, the
unsent are joined, or the journal is recovered.
Rests on *Disk*, *One program*. Code: `replica.rs` `gather`, `next`; `store.rs`
`tried`, `sent`. Today: tested (`upload.rs`, `confirmed.rs`). **Was false**: 19.

## C. Merging drops nothing

**C1. Where two people change the same thing apart, a field that keeps both keeps
both, until somebody who has seen them picks.**
Exactly: for *both*, *newest* and *member* cells the values held are those written
that count and that no counting write by someone who had seen them replaces. A change
that is written again on top of what came meanwhile, however often, replaces only what
its first version's writer had seen, though the batch that holds it then says it had seen
more.
Rests on *Crypto*. Code: `state.rs` `apply`; `next`, `rewrite_own`, `rules::replaces_again`.
Today: code for what a change written again replaces
(`made_again_replaces_only_seen`; and nothing it had replaced comes back by it,
`made_again_replaces_all_it_did`), given that the first version replaces only what its
writer saw, that a value of the writer's own log was written before the change, and that
`next` replaces only what the rule says yes to: these three are only tested. Model for the
rest (`live`, `checkpoint_eq_live`); tested by the simulator for *both* and *member*
(`contract.rs`, `hunt.rs`). **Was false**: 104, 108 (until the next whole sync).

**C2. Where the later one is to win, the same one wins everywhere, a change always
beats what its writer had seen, and nobody can make a value that cannot be changed.**
Exactly: the greatest stamp shows; a batch's number is above every number its
writer had seen; and any device can write above any batch it holds.
Rests on nothing. Code: `state.rs`, `rules::most_num`. Today: model
(`latest_one`, `number_past_seen`), code for the bound (`most_num_spec`; `a_reader_goes_on`: who has read a
batch can write above it, whatever it claimed, given the reader has seen what counts
of all it had seen, which `ready` checks), tested (`inflated_order`, `rules.rs`).
**Was false**: 14, 21.

**C3. Everything counted is counted once.**
Exactly: a counter shows the sum of all amounts whose edit was confirmed and
counts, each once: through merging, checkpoints, a lost answer, a recovery, a new
log. Where a device cannot tell whether an amount already counts, it asks: so too while a
box has a checkpoint under keys the device has yet to get. The question goes by itself once
the amount is seen to count.
Only a log's own writer can write its count. **One exception**: a record put back
while a clean-up forgets it loses what others had counted on it. **And one place that
trusts the device's own clock**: a folder put back from a copy, whose later self's
counts are under a checkpoint, adds what it counted after the last of those. Had its
clock been set back meanwhile, such a count may be there twice. What it counted until
then may be in them or not, so it asks.
Rests on *Disk*, *Crypto*. Code: `app.rs` `count`; `replica.rs` `unsent`,
`own_total`, `along`; `rejoin.rs` `remake`, `move_on`. Today: tested, in the simulator too.
**Was false**: 2 (too few), 6, 28, 70, 77, 80, 81, 87, 88, 92, 94, 95, 99, 102, 116, 117 (twice), 22, 41 (another's overwritten), 100 (lost).

**C4. *Newest* shows the one written last by the writers' own clocks, and a wrong
clock costs nothing but that choice.**
Exactly: the clock decides only which of the values left by C1 is shown first; none
is dropped by it, and a later write by one who saw a value replaces it.
Rests on nothing. Code: `state.rs` `shown`. Today: tested; ignoring the time
altogether goes unnoticed. **Was false**: 7 (a change made again lost its time).

**C5. A list always has room.**
Exactly: for any two places in an ordered list that differ there is one strictly
between, and finding it ends, in time and size bounded by theirs. Two devices may
pick the same place; the records then stand in the order of their ids, and asking for
a place between them ends too.
Rests on nothing. Code: `app.rs` `position`. Today: tested. **Was false**: 1.

**C6. Several changes made in one edit are seen as one.**
Exactly: no reader on any device ever sees some of an edit's writes without the
others. **One exception, which an app must know**: when a device comes back with a
new log, each unsent field is judged by itself, so part of an old edit may be made
again and the rest put to the person.
Rests on *Disk*. Code: `advance`, `Db::edit`, `remake`. Today: tested on one device
only; the exception follows from the code and has no test.

**C7. Bringing a deleted record back never beats what a person wrote.**
Exactly: a field written once more as a record is brought back stands right after the write
it repeats. It gives way to every write that stood after that one, whether the one who
brought it back had seen it or not, and whatever the numbers of the batches; and a clean-up
that forgets the deletion takes with it nothing that whoever brought the record back had
seen when agreeing.
Rests on nothing. Code: `rules::gives_way`; `put_back`, `kept_back`. Today: code for the
order (`back_gives_way_to_newer`, `back_gives_way_to_who_saw`, `back_stands_where_first_stood`); tested that
these fields are written so and that the clean-up loses none (`hunt.rs`). *newest* fields
go by the writer's time, which a repeat keeps: tested. A set member taken out, or a field
that keeps both changed, while another brings the record back can stand again beside the
new state. **Was false**: 111.

## D. Clean-up throws away nothing that is needed

**D1. A checkpoint with what came after it is the whole history.**
Exactly: folding the batches above a frontier onto the checkpoint at it gives the
cells that folding all batches gives, for every kind of field, less only the
records that D3 lets go.
Rests on *Crypto*. Code: `checkpoint_of`, `refold`, `checkpoint.rs` `tree`. Today:
model for *both* and *latest* (`checkpoint_eq_live`, `checkpoint_eq_latest`), under
the hypothesis `closed`, which B2 has to give; tested by the simulator.

**D2. Batches go only once every writer who may still write has agreed to the
checkpoint over them, having made the same one itself.**
Exactly: a device drops a batch only under a settled checkpoint that each open
writer named, by hash, in a batch it signed.
An agreement by one who had not seen all of it is none. After each settled checkpoint
a writer agrees to one, and goes over to a lower one only once the first can never be
agreed by all, so no two are settled after the same one under one list. Under two, where a
device had not heard that its log was closed, there may be: then B1 says which stands, and
what the other alone counted is made again by who wrote it (E1).
Rests on *Crypto*. Code: `settle`, `verify_manifest`, `agreed`, `rules::may_switch`.
Today: code for going over (`may_switch_spec`), and that two are then never agreed by
all (`never_two`; that a writer keeps to it is its hypothesis, so a dishonest one can
still stall clean-up, as it can by not agreeing at all); model
(`deletes_only_covered`); tested (`lying_checkpoint`, `rules.rs`). **Was false**: 16, 31.

**D3. What was deleted does not come back by itself, and nothing else is forgotten.**
Exactly: a record is forgotten only if it was marked deleted under a settled
frontier that every open writer agreed to and all that counts of every removed log
is covered; and every batch still to count saw that frontier. A record returns
only when someone restores it or writes it anew.
Rests on *Crypto*. Code: `rules::may_forget`, `Cells::forget`, `unsent`. Today: code
for the condition (`may_forget_spec`, `forgetting_is_safe`). That a writer who agreed keeps
having seen the frontier is no longer assumed: it follows from what `saw_all` answers
for each batch (`agreements_settle`). That the fold asks it of each batch is tested.
Restored while a clean-up forgets the record, it comes back with the fields the
restorer saw then or when agreeing to the clean-up, and what others wrote since (C7).
**Was false**: 16, 23.

**D4. A box is told to drop something only when what replaces it is whole on that
same box, can be read by a new device, and is on another listed device too.**
Exactly: before the first delete, the box has given back a settled checkpoint that
opens, is signed, covers the batches, carries every agreement and whose every page
opens and is the page its name says. That a name is there is not enough. A page that is
not what it is called is taken away and the true one put there. This has one device
read the whole list back from each box once for every settled checkpoint. A member who
may delete can still delete afterwards; the box keeps what goes for 90 days.
Rests on *Crypto*. Code: `store.rs` `publish`, `held_elsewhere`. Today: tested,
with one member lying about the checkpoint and about its pages. Deleting what is not
held elsewhere goes unnoticed. **Was false**: 11, 15.
Once a day a device reads back the batches it holds above the checkpoint, and puts
again those that went bad, and a share of the checkpoint's pages, so that all are read
within a week. **Was false**: 24, 39.
A box lets go of what it was told to drop 90 days later, by its own clock, which the
asking device's own has to agree with (`net/src/records.rs`). **Was false**: 35, 36.

**D5. What is kept grows with what is live, not with how long it has been used.**
Exactly: with every open writer syncing, or silent for less than 180 days, a store's
size on a box is bounded by a multiple of its live records and the changes of the
last agreement and 90 days.
Rests on nothing; one writer can hold it up for 180 days. Today: tested
(`growth_levels_off`). Not a matter of loss, and last to be proved. **Was false**:
20, 31, 33, 50.

## E. A device that comes back

**E1. Nothing a device wrote while away is dropped without a word.**
Exactly: when a device takes a new log, each confirmed change of the old one either
counts, is made again, or waits in `unsent()`, in every case: silence, removal, a copied or
older folder, a recovery, and a log that turns out to have been closed lower. So a change
is safe only once it is in a log that still counts, not by having reached a box. What
another self of the folder wrote past the end of their log is made again too, since that
self may be gone; what it had counted is asked about. While a box has a checkpoint that
cannot be read for want of new keys, what of an earlier log counts is not judged: it waits.
A question goes by itself once what it asks about shows.
Rests on *Disk*. Code: `unsent`, `remake`, `remake_other`, `close_left`, `shut_since`,
`answered`, `rules::make_again`. Today: code for which batches of an earlier log are made
again, whatever checkpoints settle, however often it syncs and whenever a batch comes to
light: at a sync that has it and finds that it does not count, it is made again or asked
about, or was before (`counts_or_made_again`), never twice (`made_again_once`), and not
while it counts (`what_counts_stays`). That proof takes from the code around it, which is
only tested: that some sync does have the batch, that where the log ends is told right, that
each batch the rule names is then written or asked about, and that just those are noted as
made. Tested beside that
(`histories.rs`, `copies.rs`, for one *latest* field; `hunt.rs` and `between.rs` for
counts). **Was false**: 2, 4, 26, 32, 37, 38, 44, 45, 46, 47, 48, 51, 52, 53, 54, 58, 60, 63, 67, 69, 70, 78, 80, 81, 84, 86, 89, 93, 98, 101, 103, 105, 115, 122, 123, 107, 113, 118 (the last three: asked needlessly). **Known and open**: a
device silent for 180 days is closed while it is sending. Its next sync makes that part
again; if its folder is lost whole before then, nobody does. And where a checkpoint
settles without a device that joined just then, and that device leaves the account before
its next sync, nobody makes its changes again. A device whose first sync falls into a
clean-up is asked about the notes it wrote before, though nobody touched them.

**E2. A change made again is the same change.**
Exactly: it has the value, the kind, the amount and the writer's time of the first,
and stands after what its writer had seen and nowhere above what was written later
by someone who had seen it.
Rests on nothing. Code: `remake`, `raise`. Today: tested for the time
alone (`hunt.rs`). **Was false**: 7.

**E3. A change made again does not overwrite what its writer had not seen.**
Exactly: it is made again by itself only where every value now in the cell, and any
deletion of the record, was seen when it was written; else the person chooses.
Rests on nothing. Code: `unsent`, `fetch`. Today: tested. **Was false**: 89.

**E4. A folder that was copied, restored or run twice harms no one: both copies keep
what they wrote, and every other device goes on.**
Exactly: two batches under one number are both kept and noticed by their own device
at its next sync that reaches both; the log then ends where the one that is not there to
ask ended, and the other makes again what it wrote (E1); until then every other writer reads and writes
as before.
Rests on *Crypto*, *Random*. Code: `chosen`, `ready`, `forked`, `own_differs`.
Today: tested for the copies themselves (`copies.rs`) and for a third
device that had read past the fork (`hunt.rs`). **Was false**: 3.

## F. Who may write

**F1. What a removed writer does afterwards has no effect, and cannot be made to
look earlier.**
Exactly: what counts of a log is the chain of batches ending in the one the removal
names; batches past it, or others under the same numbers, change nothing shown.
Rests on *Crypto*, *Members*. Code: `access.rs`, `chosen`, `chain.rs`. Today: model
(`removed_no_effect`); tested (`removed_writer`).

**F2. A removal takes away nothing the remover had seen, nor what it can tell it has
not.**
Exactly: every batch the remover had applied still counts. While a box holds something of
the removed writer that cannot be read here (a batch or page gone bad or lost, one under
a key that has not come, one that waits for another), the removal waits: a device that has
it puts it back, and a later sync removes the writer by itself. After 180 days it is
removed as it stands, as a silent one is. What is waited for is fixed when the wait
begins, by the name of the last batch there is a sign of: names tell bytes, and each
batch names the one before. So nothing that writer puts on a box meanwhile is read here,
and it is closed at that batch. A file that does not begin as one of that writer's batches
does is no sign. A last batch lost whole on every box leaves no sign, and is not waited for.
Rests on *Crypto*. Code: `remove`, `drop_departed`, `close`. Today: model
(`accepted_stays`: what was applied stays); the waiting is tested (`hunt.rs`,
`deletes.rs`; that one who left can use no wait to write on: `hunt.rs`). **Was false**: 55, 62.

**F3. Who may only read changes nothing and stands in nobody's way.**
Exactly: no batch, agreement or link signed by a reader changes what another device
holds, and no agreement waits for one.
Rests on *Crypto*, *Members*. Code: `store.rs` `read_only`, `drop_departed`;
`rules` of the box. Today: tested (`readers.rs`).

**F4. A dishonest member can write badly, but cannot make others lose, hide or
stop.** A member may write any value, which others can see and undo.
Exactly: whatever a listed member signs, every other device keeps its own confirmed
changes and all it had applied, can go on writing, and never deletes on that member's
word alone.
Rests on *Crypto*. Code: `ready`, `settled`, `publish`, `read_chain`. Today: tested
by a member in the simulator that keeps to no rule, and by `rules.rs` check by check.
**Was false**: 3, 11, 14, 15, 16, 17, 21, 22, 49, 59, 61, 112. A link by a
member since removed that nobody had read is followed only if it leaves out nothing of
what another wrote, and removes nobody still listed; otherwise it is taken off the box.

## G. A box can delay, and nothing more

**G1. A box cannot change, invent or move a record.**
Exactly: every batch, link, page and checkpoint taken was signed by an admitted
writer for that store, log and number, or is the page its hash names.
Rests on *Crypto*. Code: `envelope.rs`, `seal.rs`, `chain.rs`, `checkpoint::gather`.
Today: tested (`codec`, simulator). Taking a wrong page goes unnoticed.

**G2. A box that withholds shows an earlier state, never a wrong one, and what it
withholds it cannot take out of the middle.**
Exactly: whatever a box answers, what is applied is closed under B2, so it is a state
some honest history could have had at some moment. In particular a box can:
hide the newest batches of a log, or all of one; hide that a writer was removed, so
that writer goes on counting on the device it lies to; hide a settled checkpoint;
or show two devices two different ends of the list, if it is the first box.
Rests on *Crypto*. Code: `ready`, `read_chain`. Today: tested in the simulator (lost
batches, wiped boxes) and with a box that answers anything (`liars.rs`); a first box
put back from an older copy (`hunt.rs`): its list stands, and each change of who may
write that only a device or another box has is made again after it. Another box's list
is written over only once it says nothing more (`deletes.rs`); one that only a removed
device stays as it is. Where the box lost a link and a new device put its own there, those that
follow nothing any more are said again after it, by whoever syncs next. A link that no
device holds either is gone, and with it who wrote under it. **Was false**: 25, 28, 37, 38, 56, 57, 64, 65, 67, 68.
Where a checkpoint had settled under the part of the list the box lost, a device that
joined meanwhile takes it on the word of one that comes back: a link that names the
checkpoint and all who could write then. It is taken only if each of them signed for it,
one of them still writes (a log closed for silence, or
as its device moved to another, counts while that device is listed), and whoever writes now and is not named has nothing under it:
neither changes it holds nor changes it says are forgotten. Nor may it state an order
number past the bound every batch keeps to, nor hold a value under a batch it does not
count, or a count under another's name (tested). What it says a writer removed since had
written, a device that has not got those batches cannot check: that too is the word of
the listed device.
Proved on the code (`vouched_spec`, `vouched_did_settle`, `a_lie_names_no_writer_away`):
such a checkpoint did settle, **if the link names all who could write then**. That is the
word of the listed device that made the link, by *Members* and nothing else. If it leaves
someone out, that one is neither writing now with anything under the checkpoint nor
taken for having agreed; what a removed one wrote and this device shows also stops it
(tested, not proved). Tested in `deletes.rs` and the simulator's `rules.rs`.

**G3. A person is told when a box withholds, as far as a device can know.**
Exactly: a device can know when a batch, link or checkpoint it holds names one the
box does not give, or when a box no longer gives what it gave before. It cannot know
that a box hides the end of a log nobody else has told it of; another box, or another
device, shows that.
Rests on *Crypto*. Code: `Replica::waits`, `sync_at`, `withheld`. Today: tested
(`deletes.rs`) for two: changes that others here build on and no box has given for a
day, and a settled checkpoint without all its pages, said at once. It says that a box
lost it or holds it back, for a device cannot tell which. **Not built**: that a box no
longer gives what it gave before is put right and not said, for a box has no name here
to remember it by. No app shows it yet.

**G4. A box reads nothing and learns only sizes and times.**
Exactly: it sees the scrambled name of the store and of each log, how many objects
each has, their padded sizes, their signer's public key and when they came.
Rests on *Crypto*. Code: `seal.rs`, `envelope.rs`, `codec::padded`. Today: tested
that names and contents are sealed; the design of what it sees is records.md, Boxes.

## H. Nobody waits

**H1. Writing and reading never wait for a box or a sync, and no act of another
device or box makes a write fail.**
Exactly: on a device that belongs, `edit` ends in time that does not depend on any box,
and fails only for its own disk, a change too large, a missing key or a table a newer
app has taken over.
Rests on *Members*. Code: `syncing.rs`, `next`, `keep_writing`. Today: tested
(`nowait.rs`, `one_fault.rs`: each call to a box goes wrong in turn; `between.rs`:
others act at any call). **Was false**: 3, 5, 21, 26, 32, 71, 75, 79, 82, 84, 85, 86, 91, 97.

**H2. Every sync ends, and enough syncs bring everything over.**
Exactly: with boxes that answer or fail, `sync` ends after a number of calls bounded by
what there is. Once faults stop, and every device syncs with a common box that keeps
what it is given, a bounded number of rounds leaves all showing the same, each
confirmed change counting or named by E1.
Rests on a common box that keeps what it is given. Code: `store.rs` `sync_at`. Today:
tested (the simulator's `check`, `cost.rs`). **Was false**: 18, 24, 27, 33, 56, 57, 60. A box that answers without end is not shown.

**H3. A person can see what is on this device alone.**
Exactly: `not_on_boxes()` is zero only if every confirmed change was accepted by a box.
Rests on nothing; a box may lie about having kept it. Code: `not_on_boxes`, `sent`.
Today: tested (`nowait.rs`, `upload.rs`).

## I. What is shown is what is held

**I1. The read copy, its indexes, search and totals answer exactly as the store
would.**
Exactly: after `edit`, `refresh` or opening, every read through `Db` equals the same read
made over the store's cells.
Rests on *Disk*, *Crypto*. Code: `view.rs`, `app.rs` `follow`, `copy`; `changed_since`.
Today: tested (`view.rs` against the obvious way; `between.rs` compares every record of
the copy with the store's cells after each step of its histories). **Was false**: 10, 43,
76, 90, 96, 106, 109, 110, 119, 120. Where a page of the copy
turns out bad, what is read comes from the store. **Was false**: 30.

**I2. A read copy that does not belong to the journal beside it is never shown.**
Exactly: a kept copy is used only if it was made from exactly the journal and list there.
Rests on nothing. Code: `app.rs` `copy::stamp`. The journal is
synced before a copy says it belongs to it. Today: tested by `power.rs`. The stamp
compares the length and the first and last 4 KiB, not all between: a journal of the
same length that differs only in its middle would pass. **Was false**: 13.

## J. Bad bytes

**J1. No bytes from outside crash the store or take unbounded time or memory.**
Exactly: every decoder ends for every input, without panic, in time and memory bounded
by a fixed multiple of its length; so do all folds of what it lets through.
Rests on nothing. Code: `codec.rs`, `batch.rs`, `chain.rs`, `envelope.rs`,
`checkpoint.rs`, `view.rs`. Today: tested on made-up bytes (`hostile.rs`). **Was
false**: 1, by two honest devices.

## K. Versions

**K1. An older app harms nothing it does not know.**
Exactly: unknown tables and fields are kept, merged and passed on byte for byte; a
batch, link or journal entry of an unknown form is never dropped as if it were
nothing, and nothing is agreed to be cleaned up over it.
Rests on nothing. Code: `decode`, `Replica::open`, `Chain::take`. Today: tested for
fields and for what a change carries besides (`hostile.rs`); that a newer app's writer is not taken for silent (`hunt.rs`). Not shown: a
batch of an unknown form is not taken, and nobody is told. **Was false**: 27.

**K2. An app writes records only to boxes that keep them.**
Exactly: a box that did not say so is given no batch and counted on for nothing.
Rests on nothing; a box may lie. Code: `takes_records`. Today: tested for
the app's own connection (`net.rs`). A store that does not say keeps none, so one that
stands before another and forgets to pass the question on is written nothing. **Was
false** in the app's connection: the answer unsaid was yes.

## The bugs mended, by what they broke

1 to 11 are the hunter's numbers; from 12 on they are this page's own. The tests are
in `hunt.rs`, `copies.rs`, `one_fault.rs`, `power.rs`, `killed.rs`, `threats.rs` and the simulator's `rules.rs`.
Each was red before its mend.

| # | Broke | In a sentence |
| --- | --- | --- |
| 1 | C5, J1 | The place between two equal places was looked for without end |
| 2 | C3, E1 | A log closed below what was sent: later counts overwrote instead of adding |
| 3 | E4, F4, H1 | A fork of one device's log stopped another that had read it from writing |
| 4 | E1 | A count that could not be made again was dropped without a word |
| 5 | A1, H1 | Set aside and stopped mid-sync: opened without its changes and took none |
| 6 | C3 | Sent, not answered, recovered: added again |
| 7 | C4, E2 | A change made again was given the time zero |
| 8 | A1, A5 | Killed after the new log was named, the next change of log deleted the journal in use |
| 9 | A1, A5 | The new log was named before its journal was on the disk |
| 10 | I1 | A change made again in a sync took a number the read copy had passed |
| 11 | D4, F4 | A name was taken for a checkpoint, and the batches under it were deleted |
| 12 | A6 | Changes that could not be written again yet were let go of in memory |
| 13 | I2 | After a power cut the read copy showed another's change the journal had lost |
| 14 | C2, F4 | A removed writer's very high number, seen by one device alone, took that device's later changes with it |
| 15 | D4, F4 | False pages under a true checkpoint: the batches went, and a new device read nothing |
| 16 | D2, D3, F4 | An agreement by one who had not seen the checkpoint counted, and its later changes stood on what was forgotten |
| 17 | B1, F4 | A change could replace one its writer had never seen: devices showed different values by order of arrival |
| 18 | B2, H2 | Batches another claimed to have seen were joined into fewer, and that one waited for good |
| 19 | A4, B3 | What the disk may not have kept was sent: opened again, the device could write another under its number |
| 20 | D5 | A checkpoint of nothing was offered, and stopped every later one and a newcomer |
| 21 | C2, F4, H1 | A claim to have seen past a closed or forked log gave a number no reader could write above |
| 22 | C3, F4 | A member could write another's count |
| 23 | D3 | A record put back during a clean-up came back without some of its fields |
| 24 | D4, H2 | A batch that went bad on a box was never sent again |
| 25 | B1, G2 | A box put back from an older copy, and written on: two devices were parted for good |
| 26 | E1, H1 | A sync that stopped as a device joined hid what it had written and refused its changes |
| 27 | H2, K1 | A device with a newer app was closed as silent |
| 28 | C3, G2 | A stray file on a box read as a fork, and a count was added twice |
| 29 | A3 | One bad byte in `state` or `access` locked the store, and recovery too |
| 30 | I1 | One bad byte in the read copy hid every note until it was made again |
| 31 | D2, D5 | Two checkpoints settled after the same one: neither device cleaned up again |
| 32 | B2, E1, H1 | A device that joined while the boxes had lost the store could not write any more |
| 33 | D5, H2 | A new writer was to see first a batch that was then joined into another |
| 34 | A5 | Its list of who may write lost, a device took its old log for one never sent, and deleted the journal |
| 35 | D4 | The older checkpoint went before every page of the new one was read back |
| 36 | D4 | Dropped twice under one name in one second, only the later copy was kept by the box |
| 37 | E1, G2 | Where the first box was new, another box's list was written over, though only it said who had joined |
| 38 | E1 | The other boxes heard of a change of who may write only at the device's next sync |
| 39 | D4 | A page of a settled checkpoint that went bad on the box was never put right, and a new device showed nothing |
| 40 | G2 | A first box that lost all twice beside a second one held links of two lists for good (mended with 37) |
| 41 | C3, F4 | A member could write over what another had counted before it joined again |
| 42 | A4 | Opened again after a failed sync, a store went on over what the disk never got |
| 43 | I1 | A read copy that could not be replaced was added to, and then passed for the present one |
| 44 | E1 | On a folder put back from an older copy, a change written before the next sync was lost where a checkpoint had settled over its number |
| 45 | E1 | A sync that learned only midway that its own log was closed ended well, with changes past the end that nobody counted |
| 46 | E1 | On a folder put back from an older copy, a change was lost where the others had meanwhile closed the log on batches the folder did not hold |
| 47 | E1 | On a folder that came back older and damaged, what was written next stood below what the device had written before, and was not said |
| 48 | E1 | A change that was sent, left out where the others closed the log, and lost here to a damaged journal was not made again, though the box still held it |
| 49 | F4 | A member could vouch for a checkpoint of its own making that said the others' changes were forgotten, or stood above any number they could write |
| 50 | D5 | One stray name beside the settled checkpoints, before the first, and none was ever offered |
| 51 | E1, A3 | A large change of a store on no list yet, read back while its log was left, did not open and was taken for empty: gone without a word |
| 52 | E1 | A log closed below what a folder since put back had sent: the box still held it, and nobody made it again |
| 53 | B1, E1 | A log closed below what had settled on its own device: that device stood on its checkpoint alone, and showed what the others did not |
| 54 | E1 | A sync ended well though its log had been closed by a device since removed: with the folder lost before the next sync, what it had sent was nobody's |
| 55 | F2 | A device that could not read all yet (a page or a batch gone bad on the box) removed a writer, pressed or by itself, at what it had read: the rest, which others had, went |
| 56 | G2, H2 | The box lost one link of who may write, and a new device joined there: the devices that knew the list never synced again |
| 57 | G2, H2 | A link left over on the box after a lost one, which nobody here had read, stood in the way of every later change of who may write |
| 58 | E1 | A device taken off the list by hand, its account still there, was not told which of its changes no longer count |
| 59 | C3, F4 | A member could vouch for a checkpoint that held values under another's name, a count too |
| 60 | E1, H2 | While the first box's list lacked a writer, a device wrote on top of what it had seen of that one: neither that nor anything it wrote later ever counted |
| 61 | F4 | One who had left could set a lost phone's log aside at nothing, in a link nobody had read, and could block every later change with a removal |
| 62 | F2, G2 | A stray file among a removed writer's batches held the removal up for half a year, and then what had been put right meanwhile was left out |
| 63 | E1 | A log closed below what had settled of it, where the others stand on that checkpoint too: its device made nothing again that was gone, and asked the person about all that stood |
| 64 | B1, G2 | A vouched checkpoint was refused where every writer that had agreed to it had moved to a new log since: that device showed older values for good |
| 65 | B1, G2 | A checkpoint settled under a list with a link by one who left: a device that did not take that link never read the checkpoint, and showed older values for good |
| 66 | B1, F2 | What listed devices wrote on top of batches of one who left was waited for by a device that takes nothing more of that one |
| 67 | A6, E1, G2 | A link said again after the box had lost it counted as said without being read back. Lost once more, the store did not open, a lost phone's notes were gone for all, or a count stood twice |
| 68 | G2 | One byte of a link read wrong took a good link off the box |
| 69 | E1 | A person was asked about the version of a table, which is the app's own note, and about values that stand already |
| 70 | E1, C3 | A folder put back from before a checkpoint asked for the same amount twice, and for amounts that stand |
| 71 | H1 | The same folder took in what its later self had written past where they parted. Its sync broken off there, it could write nothing |
| 72 | A6, B1 | A link that could not be written down on the device once was taken for held: what others wrote was not shown, or what it wrote reached no box, and each sync said all was well |
| 73 | A3 | The disk full in the middle of a page: what was written behind that half was not found again, and the store did not open |
| 74 | A1 | The disk full in the middle of a journal entry: the store did not open to be read until there was room |
| 75 | H1 | A device read, and wrote on, what stood on the changes of one it did not know yet. A sync broken off just after it learned of that one: its own notes were gone from the screen and it could write nothing, until the next whole sync |
| 76 | I1 | The read copy could not be added to once, and could the next time: opened again, what was written in between was not shown until the next sync |
| 77 | C3, E1 | Several changes made while no box answered went up joined into one. A folder put back from before that took them for another device's: the person was asked to add an amount that stood already |
| 78 | A1, E1 | A folder put back from an early copy, and a later checkpoint settled in the middle of its first sync: of its own batches only the last was left on the box. What was written after that sync took a missing one's number, was thought sent, and was lost |
| 79 | H1 | The same, the sync broken off there: a few writes later the device refused to write |
| 80 | C3, E1 | A folder that had sent several changes joined into one was put back from before that. Where a checkpoint had settled over them, a play was counted twice, nobody asked |
| 81 | C3, E1 | The same, with no checkpoint: the person was asked to add plays that stood, together with those that did not |
| 82 | H1 | A call to a box that panicked ended the whole app, not only the sync |
| 83 | A1, A4 | The disk refused a sync as old pages were cleared out, and that was passed over: pages named by a later checkpoint were not on the disk, and once the power went the store did not open |
| 84 | E1, H1 | A device joined while a checkpoint settled that did not know it. Its next sync broken off: its own notes were gone from the screen, not asked about, and it could write nothing |
| 85 | B1, H1 | The same, for a device that had read the new one and written on that: its notes were gone for everyone, and it could write nothing, until the new one came back |
| 86 | E1, H1 | A folder put back from before it joined, its sync broken off once it had read the list: the same |
| 87 | C3 | A folder's first changes were written again on top of others' before they went up. Put back from before that, its play was counted twice |
| 88 | C3 | A folder put back twice, from two copies: what the first had made again in a new log, the second made again too, and a play was counted twice |
| 89 | E1, E3 | A checkpoint settled while a folder put back read the box: its words from before stood over the ones written since, or were written over, and nobody was asked |
| 90 | I1 | A folder put back read its own later changes back from the box, and what they stand on was not there yet: what others wrote was not shown until the store was opened again without its read copy |
| 91 | H1 | The same, where the checkpoint over what they stand on was under keys it had not been given yet: it refused every write |
| 92 | C3 | A play before a copy was made and one after went up joined into one, and a checkpoint settled over them. The folder put back, its play from before the copy was counted twice |
| 93 | E1 | A device's earlier log was closed and all of it counted. Then a checkpoint settled among devices that had not heard of that log, for want of the new keys: a page in it was gone for everyone, and nobody was asked |
| 94 | C3 | The mend of 92 looked for the play under the number it has in the folder; joined into one, it has another there. It was counted twice still |
| 95 | C3 | A folder put back synced where the first box was away: what it held was joined before it could be sent, and was then no longer told from what its later self had sent. A play was counted twice |
| 96 | I1 | A checkpoint under keys a folder put back had not been given yet counted other batches of its own than those here. It took those that follow for its own next ones, and its own notes were not shown until it had the keys |
| 97 | H1 | The same, where something was written before the first sync: every later write was refused |
| 98 | E1 | The last links of the list were by a device since removed. A folder put back moved to a new log without them, so it took no checkpoint settled under them, and wrote its older note over the newer one |
| 99 | C3 | A box held a batch of a folder's later self past a gap: that the play held here had been sent with it was not seen, and it was counted twice |
| 100 | C3 | The mend of 92 took a play for counted by its time alone. Of two copies of one folder, only the second knew of a play; a checkpoint settled over what the first had sent, the second was put back, and the play was gone without a word |
| 101 | E1 | Two boxes, and two selves of one folder had each reached another of them. The log was closed where they part, as if each were there to make its own again: what the self before the copy was put back had sent was gone for everyone |
| 102 | C3 | A play made again in a new log no box had heard of, and then in another, kept only that one's name for where it came from. Put back from a second copy, the folder did not know it again, and it was counted twice |
| 103 | E1 | Notes sent under new keys were shut out by a checkpoint of those who could not read them. Their writer makes such notes again; put back from a copy, it took them for someone else's, and they were shown on no other device |
| 104 | C1 | What a new device had written before it joined was written again on top of what came meanwhile, and replaced all of that though its writer had never seen it: of two passwords set apart one was gone, and a tag put back was taken out |
| 105 | E1 | A note reached a box while its log was being set aside, and its folder was put back from a copy made before it had that log. The note was on the box and nobody made it again |
| 106 | I1 | Of two batches under one number a device had read the one that does not count. Once it read the other its records were right, but the app's read copy went on showing what the first had written, such as a deleted note |
| 107 | E1 | One taken off the list, whose folder was put back, was asked about a note of its own that counts: it had been sent in a batch with others |
| 108 | C1 | A folder was put back from a copy and its next sync broke off. A password written then stood under the number of one its earlier self had sent, which another device had replaced: that hid the new one until the next whole sync |
| 109 | I1 | A record was written on where it had been deleted, on a device that had not cleaned it up yet. Once it had, its records showed it, but the app's read copy went on hiding it there for good |
| 110 | I1 | A record was brought back while a clean-up forgot its fields: the records had lost its name, and the app's read copy went on showing it |
| 111 | C7 | A deleted record was brought back while another device renamed it: its old name was written anew and beat the new one everywhere, or a clean-up forgot the new one with the deletion |
| 112 | F4, B1 | A member said they had seen a batch, under a number no higher than that one's. The device that wrote it did not take theirs, all others did: from then on it did not show what the others wrote. The mend for 108 did that |
| 113 | E1 | A writer who could only read for a while was asked about what they had written before. Let in again, their device made it again itself, and the question stayed: a play added on it would count twice |
| 114 | B1 | A device with the new keys closed another's log, unheard for want of them, and each settled a checkpoint by its own list. Each kept its own for good: what one wrote never showed on the other |
| 115 | E1 | A note reached a box, without an error, as its log was being closed, and its folder was put back from an older copy. The box had the note past the log's end, and nobody made it again or was asked |
| 116 | C3 | A play was made again as a folder that had been put back moved to a new log. Others then settled a checkpoint that knew of neither log, and the play was made again a second time |
| 117 | C3 | A folder put back could not read, for want of new keys, the checkpoint that counted its play. It took the play for uncounted and added it again |
| 118 | E1 | The same, but asked about: once the keys came the play was seen to count, and the question stayed for good |
| 119 | I1 | A checkpoint settled in the same sync in which a device's own log changed under it. Its records were right, but the app's read copy showed one play too few until a later sync |
| 120 | I1 | A device whose log was closed might not write for a while. Opened anew once it might, its records showed again what it wrote past that end, and the app's read copy did not |
| 121 | B1 | The mend for 114 had a device refuse a checkpoint that counts more of a log than the list does, even one that went on from its own. All others stood on it, and that device showed less for good |
| 122 | E1 | Only the second box answered as a tag was sent, its log was closed unheard, and its folder was put back from before the tag. All of that log was noted as made again before the device had read what that box had: the tag was gone everywhere |
| 123 | E1 | A folder was put back twice. What it wrote in between went out under a log that the others' checkpoint then shut out. That log was still open, and only closed ones were looked at: the note showed nowhere, at least until the log would be closed for silence |
| 124 | C1 | A folder was put back from before a password it had sent. It counted a play, then set another password: a play of its own stood at the place of the first password, which was taken for one it had seen. Only the second was left |
| 125 | C1 | A log was closed unheard for want of new keys. A tag added in it was seen and taken out by another, and its writer, moved to a new log, added it again: the tag was back everywhere. A removal now keeps naming what it took out, and what one names is not made again |
| 126 | C3 | A folder was put back, read a play of its earlier self from the first box and played again; the next sync found only the second box, where that self had written on. What it had read back from a box was not taken for sent, so the new log began with nothing and added both plays to the one that counts |
| 127 | C1 | A folder was put back and sent other batches under the same numbers. A device without the new keys had read those that count nowhere now, and wrote on top of them: what it wrote was shown to nobody, and it could not write any more. It now goes on in a new log and makes its changes again |
| 128 | C1 | A checkpoint shut out a log that held a play read back from the box and one written since. Both were made again as one amount, and going over the old log then wrote only the one from the box under the same name: the other play was gone, and nobody was asked. An amount made again no longer goes down |
| 129 | C1 | A note was held by a later self of the folder and by the one put back, and counted in the later one's batch, so the new log did not make it again. With the new keys that batch turned out to lie past where its log was closed, and the note was passed over as written here and made again already. What was not made again then is made again now |
| 130 | C1 | A later self of the folder had sent another batch under a number, which a checkpoint counted and the box let go. Put back, the folder sent a note under that number, and as the box showed only this one, it was taken for the one that counts: the note was gone. Where the log was closed on another batch, what the box holds proves nothing any more, and all from there is made again |
| 131 | C3 | A log was closed unheard, and the others stood on the first checkpoint its writer had settled while that one had settled a second: a play the first counts was added to itself once more in the new log. What stands there as in the device's own checkpoint now counts already; where another amount stands there, the person is asked |
| 132 | C1 | A folder was put back twice from one copy, and each of the two selves before had reached another box, under the same number. One counts; the other, which had synced without an error too, was made again by nobody. It is made again now, or asked about |
| 133 | C1 | A folder was put back, read its note from the box, and was opened again. A checkpoint of one without the new keys then shut its log out, and as the note was not read in this run nor sent from here, the device did not move to a new log: the note showed on it alone, and nobody was asked |
| 134 | C1 | The log of a device that had left was closed by another, while this device still went by its note to read nothing more of it. It lacked the last batch that counts, so all that stood on it was hidden for one sync more, its own notes too. Once a log is closed, all of it that counts is read |
| 135 | C3 | A folder was put back from a copy that held a play made again already in a later log of its own. The part of that log which holds it was under a checkpoint of keys not here, and the play was added once more. Where part of such a log is not here, the person is asked now |
| 136 | C1 | A folder was put back without the new keys, and sent a note under a number a settled checkpoint covers. Put back once more, only the box had it: nobody read it, and the next clean-up took it off the box with the batches that count. What goes now is what the checkpoint counts, told by its last batch; the rest stays, and its device makes it again |
| 137 | C1 | A device wrote on what one self of a folder had sent, where another self's counts. It began again in a new log, but never closed the old one, as not all of that counted yet; it never could. What a second device had written on top of it waited for good. Such a log is closed now where it stops counting |
| 138 | C3 | A device without the new keys took a tag out that stood in a log closed under them. Its writer, who had not heard of that yet, made the tag again in a new log, and it was back for all. Who took it out sees that it is the same one, and takes it out again |
| 139 | C3 | A log was closed low by a folder put back from a copy. Its writer had settled a checkpoint that counts more of it, and took that for all that counts; a later one, under keys it did not have yet, counted more. The plays between the two were added once more. While such a one is on a box, the person is asked |
| 140 | C1 | A device had read what one self of a folder sent under a number, and another self's counted there, which said something else. What the device wrote after that was made again in a new log, and took the place of what it had never seen, unasked: a value kept beside others, or a text. Seen is now what stood in the batch it read, not the number |
| 141 | C1 | A sync broke off after it had read that what the device wrote stood on another self of a folder, and before the device had begun a new log. Until a sync went through it showed none of that, and refused all it was to write. It begins the new log by itself now, with no box |
| 142 | C2 | Of two selves of a folder the first batch of one came alone, and counted as long as what follows was not here. That then named the other's, but the first was not taken back until the app was opened again: it showed something else before than after |
| 143 | C3 | A device wrote on a batch that can never count, as its writer stood on the self of a folder that does not. Until that writer came back and closed its log, the device showed none of what it wrote after, and could write no more |
| 144 | C4 | Plays were made again under the new keys, past where their log was closed. A checkpoint of those who lack the keys then counted them where they were first written: each counted twice. What such a checkpoint counts is taken off what was made again |
| 145 | C5 | The list closed a log at what this device wrote, but a checkpoint had taken its first batch off the box and another self of the folder had one there under the same number. Put back, the device took all its plays for uncounted and made them again |
| 146 | D2 | A folder was put back from a copy and lacked the new keys. It saw that the others had settled something it could not read, and still closed their logs after half a year at the little it held. What had been settled past that was then nobody's: a note it had itself synced was gone everywhere, or the devices never came together again |
| 147 | C1 | A folder was put back and went on in a new log while the first box was away. What a box already had of the old log was left there, but noted as made again. Those without the new keys then settled past that log: the note was gone on every device and nobody was asked. What is taken to count is noted by itself now, and made again once it cannot, with no box |
| 148 | C1 | A device with new keys closed the logs of others and settled a checkpoint; those without the keys settled another beside it that counts past those ends. Once all had the keys, who stood on the second stayed on it for good: what it wrote showed to nobody else, and nobody was asked. It goes over to the one the list does not contradict now, in a new log, and makes its own again there |
| 149 | C1 | A folder was put back from a copy and settled what an earlier self of it had written. On going over to another settled state that does not count it, only what the journals held was made again; the batches were gone from the boxes, so a synced note was gone on every device and nobody was asked. It is made again from the settled state left behind now |
| 150 | C1 | A folder was put back from a copy whose first batch had been sent, settled and cleaned off the box since. Not able to read that yet, it sent that batch joined with a new note under the same number. Once it had the keys, the first note was seen to count, and the new one taken to count with it: gone on every device, nobody asked. What comes after the last that shows is made again now |
| 151 | C1 | A folder ran as two selves, put back from two copies. The one had written a line anew and not sent it; the other found the older line on a box and made it again, ranked higher as it came later. The older showed everywhere, and nobody was asked. A device writes its newer line again now where an older one of its own stands over it |
| 152 | B1, G2 | Those without the new keys settled a checkpoint that lacks some batches of a log since closed. Its device had moved to a new log and could make them again, but the others refused that checkpoint for hiding what a removed writer wrote: the devices stayed apart for good. It is refused now only where that writer has no open log |
| 153 | C3 | A folder was put back while the first box was away, and made a play again in a new log, as the list it knew did not name the old one. The first box did, and had the play: it counted there after all, and was made again once more on top. A play made again is told now from the one it came from too, not only from others made again |
| 154 | C3 | A folder put back found its own first batch on a box and took it to be the one that counted. An earlier self had left it there; another, joined with more, had counted and was gone into a checkpoint. The play in that was made again. Where a checkpoint counted another, what lies on the box tells nothing now |
| 155 | C1 | A line was written, the folder copied, and the line written anew: both went up as one. Put back from two copies in turn, the folder found on a box what the first had left there alone, the older line, and made it again: it replaced the newer on every device, and nobody was asked. An older line is not made again now where the same device has written a newer one |
| 156 | C1 | A folder was put back empty after its password was sent and settled, and wrote another, having seen none: that went up under the next number of the same log. Put back once more, it made the second again from the box as if that had replaced the first, which was gone on every device, and nobody was asked. A batch that does not stand on the one that counts below it is no longer taken to have seen that one |
| 157 | C1 | The same, where the batch that counts was still on the box and held the first one joined with the password. It was put beneath the second to make that again, and passed for what that had gone on from. What a batch goes on from is told by the name it gives, not by the number |
| 158 | C1 | A folder was put back from before it had read another's password. Its own later batch came back from the box, and says it had seen that; the password itself was in a checkpoint under keys not here yet. A password written then, its log closed for silence and all made again, took the other's away everywhere, and nobody was asked. What is not here counts as seen now only where a change names it |
| 159 | D3 | A device without the new keys deleted a note and settled that alone, until nothing told of it any more. The others had closed its log and stood on what it had settled before. Once it had the keys and went over to theirs, the note was back on every device, and nobody was asked. What it had settled as gone is asked about now, wherever its log was closed |
| 160 | C3 | A log was closed below a play, which its device made again in a new log. Then the first counted after all: the one who had closed the log had left before, or a checkpoint of others counted more of it. The play counted twice for good, where the new log was closed too by then. A part made again from a count that holds the same last change adds nothing now where the sum is made, so nothing need be written |

Two devices offering a checkpoint at once was told as an error; nothing was lost.

Added because a bug or a published fault fitted none of the first list: A4, A5, A6,
B3, C5, D4 as it reads now, E2, F4, G3, G4, H3, I2, K1, K2.

## What was dropped or changed, and why

- *"A box can never silently hide."* False for any system with one box: the end of a
  log that nobody else speaks of cannot be missed. G2 and G3 say what can be known.
- *"Same batches, same records."* Needs the same list and settled checkpoint too (B1).
- *"Several changes made as one are seen as one."* True but for a device's return (C6).
- *"A sync always ends."* Only against boxes that answer or fail within a time (H2).
- *One order that all devices agree on, or reading the latest everywhere.* Not promised,
  and cannot be with writes that wait for nobody.

## What others got wrong

Read for their faults; nothing copied.

- Published merge algorithms, some with machine-checked proofs, were later shown
  wrong because the proof assumed a kinder network than there is
  ([Gomes and others, 2017](https://arxiv.org/abs/1707.01747)). So the network here
  is part of what is quantified over, and each hypothesis of a theorem is listed.
- PostgreSQL took a second sync to disk as proof after a first had failed; the
  system had already let go of the data
  ([PostgreSQL wiki](https://wiki.postgresql.org/wiki/Fsync_Errors)). A4.
- Merging assumes honest writers; one that says different things to different devices
  breaks that ([Kleppmann, 2022](https://martin.kleppmann.com/papers/bft-crdt-papoc22.pdf)). E4, F4.
- A server that forks its readers can be found out only when they compare
  ([SUNDR, in Li's thesis](https://cs.nyu.edu/web/Research/Theses/li_jinyuan.pdf)). G2, G3.
- Two inserts at one place in an ordered list get one key, and nothing fits between
  ([Wallace](https://madebyevan.com/algos/crdt-fractional-indexing/)). C5.

## Order of proof

Losing data first: A and E, then D, C, B; then F, G, I. For each, the deciding
step moves into `core/records/rules` as plain functions, is translated and proved
there, and the fold around it calls it. What stays on the model is said here, line
by line. A sentence found false is changed here and in the report, never quietly.
