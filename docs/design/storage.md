# Storage

Status: built and tested on boxes in VMs. What is and is not yet is listed at the end.

The protection changes agreed 2026-12-12 are implemented in the working tree
and are not deployed. The [hardware audit](../internal/storage-hardware-audit.md)
found release blockers, including physical reclamation and resource amplification.
Validation evidence and explicit assumptions are tracked in
[storage implementation status](../internal/storage-implementation.md).

This page covers keeping everything an owner puts in their cloud, spread over
boxes in different places, readable by the owner alone. It sits on top of the
OS (os.md): each box gives it room on its ZFS data pool.

## Goals

- It stores everything: files, photos, songs, movies, git repositories, game
  data, backups. Services decide how they use it.
- Only the owner can read their data. Boxes, admin boxes included, store pieces
  they cannot read.
- All protected files survive losing any one home, with the metadata and
  encrypted key material needed to recover them (Home-loss protection, below).
- It is fast enough that nobody notices it: measured, not hoped for.
- It works from one box, and says plainly that one box is not safe.
- No rented servers and no paid services.

## Home-loss protection

Requirement agreed 2026-12-12. The guarantee is conditional on the explicit
failure and trust assumptions in the retention protocol and implementation status.

- All files and retained history must survive the complete loss of any one
  home, including every box and device there, provided the owner retains
  recovery credentials elsewhere. Catalogs and encrypted key material must
  survive with the pieces. This also applies to retained deletion-recovery
  data.
- Prefer spreading homes across geographic regions when possible. Surviving
  the loss of an entire region is not a requirement.
- A small fleet may start and operate at best effort, including one member
  in one home. Saves, reads and testing remain available. The fleet's owner
  is told by mail that home-loss protection is unmet, when it becomes so and
  once a day while it is, with the boxes' other alerts (os.md, Alerts).
  Members are told nothing: they cannot change it. Membership count is not
  the threshold: capacity and its distribution across homes are.
- When sufficient distributed capacity becomes available, automatically
  protect existing data and verify that the pieces and recovery metadata
  satisfy the rule. The guarantee begins after that work completes, not
  merely when a new home joins.
- Once established, the protection policy never falls back to best effort.
  Reaching it is written into the account's signed chain (a protection mark
  on a link), so a device set up from the recovery key or another device's
  approval learns it from the account whatever boxes it reaches; until then
  such a device is best effort, like the account. A device keeps the newest
  chain it has seen and never takes an older one; one that holds no chain
  yet and cannot reach a box waits rather than saving at best effort.
  New uploads, cleanup and planned placement changes must preserve it.
  A write that cannot fit safely must remain pending or be refused, with an
  explicit protected-capacity shortage; an account allowance never permits
  unsafe placement. A local pending save is not a protected upload.
- Losing a home consumes redundancy but leaves the protected data
  recoverable. Repair restores protection against another home loss; until
  then, report degraded protection explicitly. This is a physical failure,
  not permission to weaken the policy. Unlimited failures or withdrawals
  cannot be covered by a finite fleet.

Capacity accounting includes redundancy already (accounts.md, Storage
limits). With 2+1 and one piece per home, in an idealized model of freely
divisible capacity and unrestricted placement, all contributed capacity can
be used for protected stripes exactly when no home contributes more than
one third of total usable capacity. Contributions are aggregated by home,
not by member. This is a mathematical feasibility condition, not a proof
of the current placement implementation or a threshold based on fleet size.

Adding capacity in an already dominant home need not add equally much
protected capacity. Existing protection must remain enforced even if new
contributions make it impossible for every member to fill their allowance.
Contribution allowances, admission and reservations need a follow-up
design: account for finite piece sizes, metadata, retained recovery data,
working and repair space, and any rebalancing needed to find safe placement.
Do not assume a member's allowance is fully usable merely because their
contributed disks have that many free bytes.

## Emergency recovery

Requirement agreed 2026-12-12. `commonty-recover` implements offline personal
and shared recovery; validation evidence is tracked in the implementation status.

- Provide a recovery tool that takes the owner's recovery credentials and
  access to enough surviving boxes or copies of their storage disks. It
  restores files, retained history and data within the minimum deletion
  recovery period without Cloudflare, account services or a working
  Commonty app.
- All metadata and encrypted key material needed for that recovery must
  accompany the stored data. No additional secret may exist only on a lost
  signed-in device; losing every signed-in device must not prevent recovery.
- A manual emergency process is acceptable. The tool reads and exports
  files without changing the surviving storage. Normal app operation
  during every coordination-service outage is not required.

## Recovery verification

Requirement agreed 2026-12-12. Recurring verification uses three
complementary checks:

- Boxes reconstruct encrypted pieces and verify their integrity without
  decrypting user data. This checks the stored ciphertext and redundancy,
  not whether the owner can recover plaintext and its metadata.
- Synthetic tests store generated files with known expected contents and
  exercise deletion, retention, failures and emergency recovery without
  using private user data.
- While an authorized device is unlocked, it periodically reconstructs,
  decrypts and verifies a rotating sample of the owner's actual current
  files, retained history and deleted data still under protection. Exercise
  the emergency recovery path without coordination services as part of
  these checks. Temporary restored data is discarded after verification;
  plaintext and keys are not sent to boxes or operators. Reports disclose
  only verification status, not file contents or names.

Show when recovery was last verified and persistently warn when checks
fail or become overdue. If no unlocked authorized device is available,
encrypted checks continue and plaintext recovery verification waits; do
not report the encrypted checks as a successful full recovery test.
Sampling gives ongoing evidence, not certification of every file.
Implementation defaults: daily authenticated ciphertext checks, each reading at
most 256 MB and going on where the last one stopped; weekly rotating
plaintext recovery samples of up to sixteen versions and weekly generated
round-trip probes. Warn after twice the interval. Existing box-side encrypted
checks continue independently; unlocked-device schedules run on synchronization.
These diagnostic clocks never authorize retention expiry. See
[retention protocol](storage-retention-protocol.md) for persisted results and
independent expiry evidence.

## Testing a restore

A backup counts once it has been brought back. `restore::restore`
(`core/storage/store/src/restore.rs`) does that from the recovery key and the
boxes alone, holding nothing of the account beforehand. It is one piece of
code for the scheduled run and for a person who asks. The scheduled run
([restore-test](../internal/restore-test.md)) finds the boxes from the
recovery key too (`core/storage/net/src/bare.rs`): the storage Worker's signed
list, then where each answers in the boxes' own words.

It takes the newest valid account chain any box has, opens every key
generation with the recovery key, takes in the devices' catalogs by the app's
rules (none of a retired device's, no version deleted for good), and picks
files: a random sample up to a number of bytes, or everything, older versions
included. For each bundle of those files it reads every piece, the spares too,
rebuilds the bundle, and compares each file with its recorded hash. Recovery
commits are not needed: they exist only with home-loss protection on.

| Threat | Met by |
| --- | --- |
| The test itself harms the account | the boxes are reached through a type that can only fetch and list; nothing is written on the device |
| A green result over a loss | every piece is read, not just enough of them; an account with no file to bring back is never good |
| A cleanup took a file's records, and it looks like one still being sent | a current file not whole on the boxes a day after it was saved has failed |
| A box lost a device's catalog | named while another box has it, if the device is on the account and knew the box |
| A box gives back an older state | each box's chain and catalogs are held against the other boxes', each catalog's mark, what other devices took in, and what the asker knew before |
| All boxes give back the same older state | found only by what the asker knew before; said as not proved |
| A write or a repair during the test looks like a fault | a fault counts only if the account stood still; if it moved, the test begins again, once |
| A log or an artifact tells of the person | what is printed has no key and no name of a file, a device or a box |
| The scheduled run is given a person's key | refused unless the users log says it is a declared test account's |
| The app's test holds up a sync or a save | it takes no lock on the storage client, and its requests are background ones |
| The key stays behind after the app's test | held by its thread alone; a lock ends it, and nothing of it is kept |
| "Good" in the app is read as more than it says | files not whole on the boxes stand beside it, and all it did not prove on its page |
| Boxes not asked, to save Cloudflare's day, look lost | then the app says "not tested" |
| The scheduled run uses up Cloudflare's day | its relay requests are capped, and what was not asked is said |

It ends in one of: good; weakened (every file came back, and something is
wrong: a missing or altered piece, a silent box, an old or altered record);
failed (a file or an older version did not come back, or a current file is not
whole on the boxes a day after it was saved); nothing to test. Without a
readable account it says why: no box answered, a wrong key, a replaced key, or
an altered record. With each result it says what it did not prove: files not
read, newer files and older versions not whole on the boxes, the loss of a
home, what others share with the account, and anything newer that every box
holds back.

A person runs it with **Test my recovery** (Settings, Account): the recovery
key typed, a random sample of at most 64 MB (32 on a phone), behind the window
(`app/device/src/recovery_test.rs`). It uses nothing the device holds to reach
or open a file; the device adds only how far it knows the others had come. The
result stays on that device, sealed, with when it was and what it did not
prove.

A silent box is asked twice, then not waited for again. The boxes know the
account by its first root, so after a replaced recovery key the account's name
is needed beside the key.

Tests: `core/storage/store/tests/restore.rs` puts in each fault;
`core/storage/net/tests/net.rs` runs it over real box servers and compares
their disks before and after; `core/storage/net/tests/restore_run.rs` runs the
scheduled command whole, against the stand-in Workers, and with a missing piece,
an altered one, an old catalog, a wrong key and a silent box.
`app/device/src/e2e_homes.rs` runs the app's test on the real path.

Files that come back are not yet apps that work. In
`app/tauri/src/e2e_every_device_lost.rs` a person has something of every kind in
Files, Photos, Pages, Passwords, Mail, Projects, Git and Music, loses every
device, and signs in on a new one with the recovery key: each app must show
what it showed before, by content. `shared` beside it does the same for spaces
of several people. What they leave out is said there.

`away` beside it is the opposite case: a device is changed offline in every
app, is off for 200 days while the person goes on elsewhere, and comes back.
Nothing it had not sent is lost, and nothing old takes the place of something
newer. The
same for a member of a shared space (`away/member.rs`), from which another
member is taken out meanwhile. The new device an Android phone, on an
emulator: `phone.rs` with `tests/android/lost.sh`, once a day in
`.github/workflows/android-lost.yml`, which opens an issue when it fails.

## How it is built

- Our own thin layer, in Rust. Nothing existing fits: the systems that encrypt
  on the owner's device and spread pieces over untrusted machines are either
  barely maintained (Tahoe-LAFS), need a heavy central service (Storj) or a
  public blockchain (Sia). We copy their designs, not their code:
  Storj's for the split between owner devices and dumb piece stores, restic's
  for packing and cleaning up, Peergos's for sharing.
- A small, pure core is proved in Lean, through Aeneas. Disks, network and the
  fast paths are ordinary Rust around it.
- No encryption of our own: proven libraries only. The proofs assume them.

## Data

- A file is cut into chunks named by a fingerprint keyed to its owner.
  Identical chunks are stored once; a box learns nothing from the names,
  which live only inside sealed catalogs. Each file and each chunk has a
  key of its own (Key hierarchy, below).
- Small files are packed into larger bundles first. Packing a git
  repository's objects together, apart from other files, is later.
- Each chunk is compressed before it is encrypted, with zstd, and kept as it
  is where that does not shrink it (photos, video and music mostly). Each chunk
  records its codec in one byte, so codecs can be added later; only lossless,
  bit-exact ones, never lossy. JPEG to lossless JPEG XL (about 20% smaller,
  the same file back) is the next one worth adding. Chunks stored before
  codecs still read.
- Each sealed chunk is padded to its Padmé length (at most 12% more), so its
  size tells a box only the top bits of how far it compressed.
- Each bundle is encrypted on the owner's device, then split into k+m pieces,
  any k of which rebuild it. Every piece carries its own fingerprint, so a
  corrupted piece is found before it is used.
- Each file records its own ratio. Changing the ratio of a folder re-encodes
  its files in the background; old pieces stay until the new ones are all in
  place.
- The default ratio is 2+1, changed per folder.
- Never two pieces of a bundle on one disk. With fewer disks than pieces, only
  as many pieces are stored as there are disks, and an alert says how many are
  missing. Below the target, as many of those pieces as fit are spare (2+1 on
  two disks is a mirror), so the most disks can fail; it takes more space until the
  target is reached. On one disk, one whole encrypted copy. The folder's
  ratio is kept as the target, and bundles are re-encoded up to it as places
  are added.

### Taking in a large file

A file saved from a reader (a film, an import, a program's Files write) is
taken in step by step (`store/src/take.rs`). It is read, cut and sealed with
no client. The client is held only to ask which chunks are new, to enter at
most 4 MiB of them at a time, each step on the disk when it ends, and at the
end to add the file. In the app a step lets whoever waits for the device go
first, so a save, a sync and a lock wait for one step at most.

- A lock or a crash leaves no file. The same file given again finds what was
  stored of it: none of that is stored or sent twice.
- Each chunk is pinned for a day from when it is entered. Pins are written
  with the whole catalog and not with the log, so a crash can lose them, and an
  error lets go of them at once. So a file that takes longer than a day, or is
  paused longer, may be refused at its end and must then be given again.
- A save of the same name made meanwhile stays beside the file. One taken in
  as a new file (`take_reader_on`) goes beside whatever has its name by its
  end, also what a sync brought in between two steps.
- One of at most 4 MiB goes in with a single step.

## Devices

- Offline first. Each device keeps the file index and the files it has used,
  saves locally, and syncs when it can. A phone does not hold every file.
- The folder stays readable for the version before this one, its unsent saves
  and locked saves with it: a save logs its bundle's whole record (a bundle
  takes at most 1024 chunks, and 192 once that many wait to be sent, which
  keeps that short), and a locked save that could not be
  taken in waits outside the inbox (`inbox-held/`).
- A change this device's disk refuses is not made: nothing later brings it
  back, except a restart right after a new catalog was put in place and its
  last flush failed twice, which may still show it. Several changes made as
  one are all made or none.
- When two devices change the same file, both versions are kept: one under its
  name, the other beside it, marked as a conflict.
- After an unlock a device takes in what the others' catalogs hold before it
  uploads anything of its own: its folder may be older than they are.
- A box keeps a sound piece it holds: other content under its name is refused,
  whoever sends it (a piece that no longer matches its own header can be
  replaced). The device then puts what it holds under a new bundle name, keeps
  its copy until that is on the boxes, and deletes nothing. It does the same
  when another device's record of an unsent bundle does not hold all of its own.
- A closed bundle gets a new name before it is sent, its file a second one: a
  copy where the file system has no links. With no links and no room for one
  copy it is sent under the name it has. A folder put back from an older copy
  may then send other content under a name its boxes know: they refuse it, but
  a box that did not have that name takes it, and the file may not read.
- The same for a stripe record: one of other content is refused, unless it
  counts, the box's account chain names the held one's signer as removed, and
  the box holds no piece only the held one names. A signer the chain never named may be a device the box has not heard of yet, so
  its record stays until a device of the owner deletes it.
- One program at a time works on a device's folder: whoever opens it to write
  holds the system's file lock in it, which goes with the process, and a
  command that finds it held says which program has it (`folder.rs`).

## Keys

- Only the owner's devices hold the keys to their files.
- Each device has its own key pair, kept in a file for now (secure hardware
  later). No device holds the master key: that is the recovery key alone.
- The owner's keys come in generations. Each generation is sealed to every
  device and to the recovery key, and seals the one before, so newer keys read
  older data and the recovery key reaches every generation.
- The owner's account is a chain of signed links on the boxes, naming the
  devices and the current generation. The first link is signed by the recovery
  key, each later one by it or by a device of the link before. Boxes take a
  device's records and requests only while the newest link lists it, and take
  a new chain only when it extends theirs (or the recovery key signed the
  branch).
- A new device is approved by one the owner already has, with a one-time code:
  it is added to the account and given the current generation.
- A stolen device is revoked from any other device: a new link without it, at
  a new generation it never had. Boxes refuse it once they have the link;
  records are signed again. Nothing is re-encrypted: what was written before
  stays under its generation, and what is written next uses the new one
  (Key hierarchy, Revoking). Until every box has the link, status says so and each
  sync pushes it again (accounts.md, Losing things).
- What a removed device had told the boxes stays: the device that removes it
  takes its last catalog in, and again from each box that has the removal,
  before it goes there. A box that was away keeps it. An hour after a device
  first sees it there, with the removal in force on that box, the files in it
  that are not known here go into one plain folder, "From phone, removed Dec
  23", under the names they had, and the catalog is deleted. It may have been
  written after the removal, and neither it nor the box tells; so nothing is
  replaced or deleted, no app is given anything (an app's files are plain
  files there), and only what the account has room for is taken, 10,000 files
  a time. A person moves out of the folder what is theirs.
- If a stolen device got onto a box that missed its revoke, or revoked the
  owner's other devices first, the recovery key takes the account back on
  every box; the devices that did it are revoked.
- One recovery key, downloaded when the owner starts, and replaced from a
  device with it (Replacing the recovery key, below). Losing it and every
  device loses the files: nobody can reset it. Emailing a locked copy may come
  later.

## Replacing the recovery key

The recovery key is the account's root: it signs the first link, may take
the account back, and every generation is sealed to its recovery half.
Replacing it moves that root to a new key and leaves the old one with
nothing it can sign and nothing new it can open.

- The account keeps its name on the boxes: the first root's public key, as
  every box's list of owners, the storage Worker and the "this box is mine"
  records know it. The root in force is a second thing: the first root
  until a hand-over, then the key the newest hand-over named.
- Vouched devices. The devices of the first link are vouched for, and so is
  any device a vouched device adds (a link it signs, not the root). A link
  the root alone signs, or an unvouched device, can drop devices, vouched
  ones included, but vouches for nobody it adds. A device is vouched for
  only while listed.
- The hand-over is a link signed by the root in force. It names the new
  root, which signs the same link too (proof that its holder made it), and
  a witness, which signs it as well: a vouched device of the link before,
  or any device of it when none is vouched (the recovery path, below). The
  witness says the owner, not only whoever holds the old key, made it. A
  hand-over keeps only the vouched devices (the witness alone on the
  recovery path, which vouches for it from then on); the app lists the
  others it dropped, to approve again. It carries a new
  recovery half, and a new generation sealed to the link's devices and the
  new recovery half only, with the one before sealed under it. It must
  move the generation. A hand-over never names a key that was ever the
  account's root, or ever one of its devices, and no link ever lists a root, old
  or current, as a device.
- A link's recovery half changes only at a hand-over, and every seal in a
  link goes to its recovery half or to one of its devices.
- From the hand-over on, only the new root and the devices count: links
  after it are checked against the new root, and boxes, the storage Worker
  and devices take records and requests from the new root and the devices
  the newest link lists. The old root is a stranger: its chain links, new
  generations, stripe and keep records, "this box is mine" records,
  requests and take-backs are refused.
- Anchored in the users log: a box and the storage Worker take a chain only
  when its root in force is the root the users log holds for that storage
  name (boxes check the whole log themselves; the Worker reads the users
  Worker's roots table, signed with the names key). An answer is used for
  10 seconds; a mismatch asks again after 2; a log that cannot be read takes
  no new chain, and the chain held stays. The users service moves the root
  only for the root in force with a vouched witness, so the old key alone
  never gets a box to take a history of its own: not one made from the first
  link on (which the first root can always sign), at a box that never held
  the account, and not a branch that would roll the owner's back.
- Linear: a box (and the Worker) never takes a branch that leaves its chain
  at or before the last hand-over it holds, with one exception, the race
  below; past a hand-over it takes extensions, and the new root's
  take-backs after it. Each box keeps the head it took (`account-head`), so
  a box that lost its chain still never goes back.
- The race: two branches of one old root may reach a box in either order,
  the owner's and a rival's (someone else holds the old key). A box holding
  one takes the other only when, at the one link where the two chains part,
  the other hands over after it, a device vouched for at that link took
  part in it (signed a link or witnessed a hand-over on it, while still
  listed there), and none took part in the held branch. Nothing else
  displaces a hand-over a box holds: not an older fork from before an
  earlier hand-over, not a fork deeper than where the chains part, not a
  device the owner revoked since. A branch a vouched device took part in is
  never rolled back. The owner's device pushes its chain at every sync, so
  it takes back every box it reaches from a branch the old key made alone.
- With the users log unreadable, a box and the storage Worker keep what
  they hold and take only an extension at the root they hold that adds no
  device (a revoke goes through), unless the last table read says the log
  moved on from that root; anything else waits for the log.
- A box that missed the hand-over refuses the old root's requests as soon
  as the users log has moved on (it reads the log's roots every ten
  seconds and remembers a root the log moved on from; with the log
  unreadable it goes by the last table it read, and a box restarted while
  the log is unreadable has none until it reads it), and its chains always; once
  it has the link, nothing the old root signs counts there, records it took
  meanwhile included. Every sync pushes the link to every box and to the
  Worker, and status lists the boxes that do not have it yet, as for a
  revoke.
- The threat, plainly. Someone holding only the old key (and devices of
  their own making), during the window before a box (or the Worker) has the
  owner's hand-over and before the users log moves: they are the root
  there, as before any replacement. They can sign requests that box takes, add a device of their own, drop
  devices, take the account back there, and hand over to a key of theirs.
  None of that is backed by a vouched device, so after the owner's chain
  reaches that box it is undone there: the owner's branch wins the race,
  and from then on nothing the old key or the devices it added sign counts.
  Removing every vouched device with the root and then handing over wins
  nothing either: the owner's devices were vouched for at the fork. Nor
  does doing it first: a vouched device does not follow a chain the old
  key alone grew from its own when that chain takes every vouched device
  away, or this device, or leaves fewer than 256 links below the most a
  box takes (`strips_vouched`, `HEADROOM`); the app says the recovery key
  was used elsewhere, and the replacement it then makes from its own chain
  wins every box by the race. A box the owner's devices never reach again
  stays theirs until one does.
- Every device lost (the recovery path). The recovery key alone signs in,
  adds a new device and uses the account; that device is not vouched (the
  root added it), so it cannot witness a hand-over while the lost devices
  are still vouched. The recovery key removes the lost devices (at the
  users Worker after the wait below; at the boxes at once), and with none
  vouched any listed device witnesses: the hand-over to a new key is then
  taken, and vouches for that device alone. Every other device is left
  out (one an old-key holder listed meanwhile among them) and approved
  again from it. A box takes such a hand-over over a rival branch the old
  key made alone only if it arrives first: neither is backed by a vouched
  device, so between them the first a box takes stays.
- The storage Worker takes an account of any length the bounds allow
  (names 64 bytes, seals 160, 64 devices, 1024 links: about 23 MB, twice
  that in hex), counted as it is read, and checks again only the links it
  does not hold already. It has no rate limit per address: every limit
  tried (per address, per /48, per owner) could shut a real owner out of a
  revoke, a shared address or a named owner being enough; a request costs
  one decode and the signatures of links nobody else holds.
- A box goes by the roots table it read within ten seconds; older, it
  reads again in the background and takes no record the root signs until
  it has; the roots the log moved on from are kept on disk.
- Room. The last 256 links below 1024 are the recovery key's alone, a
  device's link must change the generation or the devices, and at most 10
  device links come in a row before the recovery key signs one: a stolen
  device cannot fill a chain so that no revoke or hand-over can follow it.
- Checkpoints (decided 2026-12-14, David). The root in force signs a
  checkpoint: a link that keeps the devices and generation as they are,
  seals the generation again to each device and the recovery half, carries
  what the rules need of the links before it (the root in force, the devices
  vouched for, every key that was ever a root or a device) and seals every
  older generation's keys under its own (the archive). Boxes, the storage
  Worker and devices keep the chain from its newest checkpoint on (CTYACCT2;
  a chain with none keeps the CTYACCT1 layout); the links before it are no
  longer read. The bounds below count from the checkpoint, so an account
  never reaches them: there is no lifetime cap.
  - When: taking the account back, and Settings' "type it once", which the
    app asks for once the chain is past half the bounds (and only once every
    box says it takes checkpoints). A hand-over from a device after the wait (gap 1 of
    the accounts review) will count as one.
  - Old data stays readable: from the checkpoint each device and the recovery
    key open its generation, and the archive opens every older one
    (proofs/model `Storage/Checkpoint.lean`, `checkpoint_keeps_readable`). A
    device revoked before it is sealed nothing at or after it
    (`checkpoint_keeps_revocation`).
  - Trust: a holder of the links before a checkpoint checks it states them
    exactly. One who holds none, or a chain it cannot line up with, takes a
    chain from a checkpoint only when that checkpoint's root is the root in
    force of the chain it holds or the root the users log holds (boxes and
    the storage Worker ask the log; devices go by the log's root the app
    gives them, or the recovery key they were set up with). Anyone can make
    a key and sign a checkpoint with it; such a chain is never taken,
    however long (`anchored_root_binding`, `foreign_checkpoint_refused`).
  - A checkpoint pins, as a hand-over does: no branch leaving before it is
    taken.
- Bounds. A box decodes at most 1024 links, 64 devices and 65 seals a link
  and 32 hand-overs a chain (an account replaces its key at most 32 times),
  checks every signature before the chain's
  rules, and checks the chain it holds before taking the lock the other
  owners' requests wait on. A link is what its signer signed: a copy of a
  link signed again (its signer can always make one) is the same link,
  never a fork.
- The trade-offs, plainly:
  - A thief holding the old key and a device vouched for at the fork (a
    lost or stolen device not yet removed) could back a branch that beats
    the owner's recovery-path hand-over by the race alone; the users log's
    anchor refuses it, since its root is not the one the users service
    holds. At the users service that thief can still contest the removal of
    the stolen device (below).
  - A stolen vouched device can contest the recovery key's first ask to
    remove it, but not a removal another device asked (it disputes, which
    leaves it to the recovery key) nor the recovery key's decision on one.
    It cannot remove the owner's other devices at the users Worker in less
    than a day, warned on every device and by email with a hold link; the
    recovery key cancels such an ask, so the owner keeps a vouched device
    to witness the replacement. A revoke at the boxes is still at once: the
    stolen device loses new files at once, and a chain in which the thief
    revoked the owner's devices is undone by the recovery key's hand-over,
    which the users Worker allows because the owner's devices are still
    there (accounts.md, Losing things).
  - Holds and disputes do not expire. A thief with a stolen vouched device
    and the owner's inbox can hold or dispute every removal between them
    and the owner's devices, and freeze new ways and address changes on
    the account, until the recovery key decides. Without the recovery key
    that lasts: nothing is taken from the owner, but nothing more is
    granted. Expiring them would hand the removal back to whoever asked,
    the thief included.
  - Between two hand-overs both backed by vouched devices, the first a box
    takes stays. Two of the owner's own devices never make two: the app
    sends the users Worker's step first, and it takes one rotation of the
    old root.
  - Devices only the root or an unvouched device added are dropped at the
    next hand-over and must be approved again from a vouched device; on the
    recovery path, every device but the witness.
- Done means done everywhere: the app says the key is replaced only when
  every box the account uses, the storage Worker and the users Worker hold
  it, and otherwise what is left; every sync pushes it on.
- Re-sealing is a revoke's: records are signed again by the device, each
  device seals its catalog anew at its next sync, and "this box is mine"
  records move to the new generation at the next look. Bundles are not
  rewritten (Key hierarchy, Revoking).
- Crashes: once any box holds the hand-over, everything stays readable by
  the new key (its generation seals every older one) and by the devices;
  re-signing is marked on the device (`resync`) and resumes at the next
  sync, from wherever it stopped. If no box took the link, nothing changed:
  the old key still works, and the app says so.
- Signing in with the new key needs the account's name: the app finds the
  account's storage name by username at the users Worker; the storage
  command takes it as `--account`.

What a holder of the old key can still do, and cannot:

- They can read whatever they copied before the hand-over: the old key
  opens every generation up to it, so every version of every file that
  existed then, if they also kept the pieces. They can also fetch pieces
  from a box that has not taken the hand-over, or that its operator gives
  them; those hold only data written before it. Since nothing is
  re-encrypted, those pieces stay until cleanup drops them for other
  reasons (Key hierarchy, Revoking).
- They can compute chunk names: the naming key is the first master's and
  stays, so chunks written before and after still share names. It opens
  nothing; names are only stored inside sealed catalogs. The offline
  repair stand-in's key is made from it too: its receipts delete nothing.
- They hold the "this box is mine" slot keys of the generations they
  had, until the records move to new slots, as a revoked device does.
- They cannot open any generation made at or after the hand-over, so
  nothing written after it: files, catalogs, "this box is mine" records.
- Once a box or the Worker has the hand-over, nothing they sign counts
  there, and they cannot hand over again or win a box back. At the users
  Worker their key speaks for nobody from the moment it takes the step
  (accounts.md).

## Key hierarchy

Decided by David 2026-12-09, from the research in the storage key
hierarchy decision: one key per space per epoch, chained, with a random key
per file and per chunk below it, and lazy revocation. Proton Drive, Keybase,
CloudKit and Cryptomator Hub have the same shape. What makes a revoke cheap
is that old data is never re-encrypted for it.

A space is the personal storage of one account, or one shared-content
namespace (shared-content.md): an organisation's library, an album, a
private repository.

- Space keys. Each space has one key per epoch. A shared space's comes from
  the MLS exporter with the label "commonty space key", scoped to the
  namespace, key set, epoch and generation. The personal space's epoch is
  the account's key generation (Keys, above): its data key.
- The epoch chain. Each new epoch seals the key before it with
  XChaCha20-Poly1305 under the new key, the associated data
  "commonty epoch v1", the space, and both epoch numbers. So a new member,
  a new device and the recovery key, holding the newest key, read the whole
  history; a removed member, holding only older keys, reads nothing newer.
  The personal chain is the generation chain the account already keeps.
- File keys. Each file gets a random 256-bit key, and each chunk a random
  key. The file's manifest (its chunks in order, each chunk's key, size and
  keyed plaintext hash) is sealed under the file key. The file key is
  wrapped under the epoch key with XChaCha20-Poly1305 and a random nonce;
  the associated data is "commonty wrap v1", the space, the epoch, the
  file and its purpose (original, rendition, pack). Every key seals one
  kind of thing only, under its own label.
- Wraps live inside sealed manifests, never as objects of their own: a box
  that saw a wrap per file would learn how many files a space holds and
  when each was added.
- Key commitment. XChaCha20-Poly1305, as every AEAD in use, does not commit
  to its key: one ciphertext can open to two plaintexts under two keys (an
  invisible salamander). So a chunk counts as opened only when its
  plaintext hashes, keyed, to the hash the signed manifest names for it,
  and each signed entry carries `BLAKE3-derive_key("commonty file key
  commit", file_key)`, checked before the key is used. Chunks of personal
  storage are named by that keyed hash already; `crypto::open_chunk`
  checks it (since 2026-12-09).
- Signed entries. Every manifest entry and every head is signed with
  Ed25519 by the writer's device key. A device takes an entry only when that
  key belonged to a way with Write at the access record's ordered position
  the entry names (shared-content.md, Authority and ordering). A tag that
  verifies proves nothing about who wrote: every member with Read holds the
  space key and can seal. Members' public keys come only from the signed
  account chain and MLS key packages, never from a directory a server
  hands out.
- Anti-rollback. A device keeps the highest epoch and head it has seen of
  each space and refuses anything older. A writer reads a fresh, challenged
  head before sealing, so nothing new is sealed under an old epoch, and the
  Worker refuses a head whose epoch is behind the key set's.
- Dedup stays inside a space. The space's sealed index maps a keyed
  fingerprint of a chunk's plaintext (keyed with the space's naming key) to
  the stored chunk and its key. Stored objects are named at random or by
  their ciphertext's hash; a fingerprint is never a name a box sees. A
  convergent, box-visible name would let a former member and a box test
  whether a known file was uploaded. Never across spaces.
- Packs are per space: thumbnail packs per space and per month, each sealed
  under its own random key wrapped by the epoch key (purpose: pack).
- Albums point at the owner's copy (David, 2026-12-09). An album entry
  references the owner's file: its chunks stay where they are in the owner's
  space, and the entry carries that file's key wrapped under the album's
  epoch key. Nothing is copied or re-encrypted, and a photo takes its space
  once. The box gate lets the album's readers read exactly the objects the
  album's entries reference, through a grant per reference tied to the
  album's access record, and nothing else of the owner's space. Taking a
  photo out of the album, or a member out of the album, ends that grant at
  once (shared-content.md, Who reads and writes, rule 8). The leak, accepted:
  boxes can see that an album and the owner's library share objects.
- Links carry one file key, or one album's epoch key, after `#`: the part
  of a link that never reaches a server.

### Revoking

A revoke is an MLS Remove commit (a new key generation, for personal
storage), a new epoch and, for a shared space, a new reader key. New writes
use the new epoch only. Nothing is re-encrypted and nothing re-wrapped:

- Personal storage: revoking a device or handing over the recovery key no
  longer rewrites every bundle. Bundles keep the generation they were sealed
  under and open through the chain.
- Shared content: a write after a removal no longer re-encrypts the
  namespace first (`reseal_chunks` before writes is gone).
- Optional, per space, for whoever wants it: re-encrypting the old data in
  the background (`Content::reseal`, `Client::reencrypt`). It is never
  required and never blocks a write.

What a removed member can still read, plainly: whatever they fetched
before, and any old ciphertext a box gives them together with an old key
they kept. Honest boxes refuse them within 10 seconds (shared-content.md,
Who reads and writes, rules 2 to 4; Placement, for personal storage), and
that gate, not re-encryption, is what protects old data. A box that colludes
with them is the accepted residual risk; re-encrypting would only have
helped against a box that was honest, threw the old pieces away, and only
then turned. They never get a key of an epoch at or after their removal, so
nothing written after it.

### What a device that left had signed

Decided 2026-12-28, not built yet. A record signed by a device (a branch, a
release, an edit of a page) counts while the account lists that device. When
the device leaves, the device that takes it off writes one more file: a line
that says which of its records count from then on. What the person made stays
theirs, and what is signed with that device's key afterwards counts for
nothing, whatever date it carries.

**What it says.** "Of what this device signed, these count": the account, the
device's key, the number of the account's link that took it off, and the
BLAKE3 hashes of the records, each hash of the whole record as stored. No
dates, and no names of repositories or pages. A line holds at most 100,000
hashes; more records make more lines, and what counts is every line's hashes
together. A line is never changed or taken back; one found later is added.

**Where it is.** `.commonty/left/<device key>/<hash of the line>`, sealed in
personal storage like any file. For a public repository the hashes of its own
records are also in a line at `git/pub/<repo>/left/<hash>`, for the boxes and
for readers. It names no private record, and not that there are any.

**Who signs it.** A device the account lists, under the label "commonty left
v1". Usually that is the device that took the other off. When a device that
signed lines leaves in turn, its lines count no more, and nothing is confirmed
on its word: not what it said of others, and not what it may have said of its
own records before it left. Each app looks again at the devices its lines were
about and says in a line of its own what it finds there. Of a public record,
the old line helps only where the boxes named that record when the line's
signer was taken off. A line that cannot be read keeps that look open: the
work is not done until it was read.

**When it is made.** What the list holds of the device's records, its last
catalog taken in (Revoking), is read before the link is made. The removal
never waits for the line. It is written down on the device first, so an app
closed part way or offline finishes at its next sync. A record of that device
that turns up later is kept and does not count; the app shows it and asks.

| Taken off by | Who makes the line |
| --- | --- |
| Another device | that device, at once |
| "Forgot PIN" | the same device under its new key, before the old key is cut off |
| The recovery key | the first device after it, from what the boxes hold |
| Earlier than this, or by an older app | the next device that is unlocked and sees a device without a line |

In the last two cases the line comes late, and takes the list this far: in
personal storage, every record in the account's list once the device's last
catalog is taken in from the boxes that have the link. A box refuses the
device from the moment it has the link, so nothing in that list is younger. A
catalog found on a box that did not have the link yet adds nothing to a line:
its files go to the plain folder (Revoking). A public record counts when two
boxes in different homes hold it, or this device already held it. For any
other the person is asked once, with what it is and when it was seen. Where branches moved on since, the
branch stays where it is and the older push is offered beside it.

**Until there is a line.** Records of a device that left with no line yet are
shown as waiting, not as gone: a repository, a branch or a release says "Signed
by a device that left. Waiting for one of your devices to confirm it", with the
device's name and the button that does so on a device that can. Only what the
person turned down when asked is no longer shown.

**A name made again.** Where a repository of the same name was made after the
device left, and shares no id with the earlier one, the line does not name the
earlier one's records: neither covers the other. The earlier one stays stored,
and Git's front page says so. In doubt they are taken as two. Each device's
settings are compared by themselves, by their id, or without one by their
number and date: that one device's are of the repository there now says nothing
of another's. Settings lying in another repository's folder count for nothing.
What a box holds under a name it has still to remove is never of a repository
made since under that name.

**Nothing is freed for not counting.** That a record does not count is no
reason to delete, purge or write over anything. A cleaning, a move, a rename or
a deletion that works from what counts stops while a record there does not, and
says which. What is stored under a name and not under its hash (a secret, an
environment, a repository) is not replaced by a new one of that name either:
the person is asked first. A record turned down stays stored as well, until
the person deletes the repository it is in.

**What counts afterwards.** A record counts when its signer is listed now, or
when a line by a listed device has its hash. Each app keeps its own rules for
which counting record is the newest. The line starts nothing new: a device
that left makes no push, run or edit through it. Core has one function for
it, "does this hash count for this device?", and each app asks that.

**The four that use it.**

- Git: branches, the repository's own record, issues, pull requests, reviews
  and comments, releases, packages, CI runs, checks, caches, pinned actions,
  secrets, environments and images. Comments are stored in batches, and a line
  has the hash of each batch. An organisation's repository
  needs no line: its access record tells in order when a device had Write
  ([shared-content.md](shared-content.md)).
- Pages: the edits and snapshots of a device that left, for a device that did
  not have them yet. The rule that nothing is taken after a removal stays and
  is asked second ([pages.md](pages.md)).
- The warrant of a run on the box ([ci.md](ci.md)): the results of a run stay
  when the device that signed its warrant leaves, since the line has the
  warrant's hash. Starting a job asks whether the device is listed now, and
  no line changes that.
- The recovery keys of shared spaces (`shared-keys/<device key>.sealed`): the
  line has the hash of the last archive the device kept. Reading them back
  takes those of listed devices first, then those a line has. One that
  disagrees with a key already taken is left out by itself, and the rest is
  taken.

**An older app or box.** Nothing stored changes its form or is written again.
Both read only the folders they know, so they pass over the line and judge as
they do today. For them the device that makes the line also stores the newest
record of each public repository and branch once more, signed by itself: an
ordinary next record. Releases and runs of a public repository are seen by
other people once the boxes know the line. In a private repository an older app shows less than there is, as before
any line: a repository whose record that device signed is missing from its
list, and a branch it pushed last stands where a listed device pushed it last,
or is missing. Nothing is lost by that; the app shows all of it once updated. A
push from it to such a branch is a push like one made apart: both stay, and an
updated app shows them side by side. An older app that deletes or purges
a repository takes the line in it along; the one in personal storage stays,
and the next device puts the public one back where the repository still is.

| Threat | Met by |
| --- | --- |
| A record signed after the removal, with an older date | its hash is in no line; dates are not read |
| A box adds such a record before a late line is made | two boxes in different homes, or the person is asked |
| A box hides a record while the line is made | the other boxes and the device's own copy; found later, it is asked about |
| A removed device makes its own line | lines by listed devices only |
| A cleaning takes what does not count for rubbish | nothing is freed or written over for not counting; it stops and says which |
| A box shows an older device list | as today: a reader keeps the newest list it saw |
| A device that does not know of the removal yet takes a new record in | it does so until it has the link, as today; the line does not have the record |

### Threats and what meets them

| Threat | Met by |
| --- | --- |
| A removed member reads new data | a new epoch they never get; the chain only seals backwards |
| A removed member fetches old ciphertext | the box gate within 10 seconds; a colluding box is accepted |
| A server substitutes keys or wraps (Nextcloud, Tresorit) | keys only from the signed chain and MLS; wraps sealed with their context |
| A member injects or alters files (Sync, pCloud) | signed entries checked against Write at the ordered position |
| Chunks dropped or reordered (Seafile, pCloud) | the signed manifest's chunk list and each chunk's hash |
| A key switch (invisible salamander) | the plaintext hash check and the key commitment |
| A server rolls back the key list or a head | monotonic epochs and heads, ordering receipts, challenged reads |
| Confirming a file through dedup | no box-visible convergent names; dedup inside a space only |
| Weak wrapping (MEGA) | AEAD only, labels per purpose, no key used for two things |
| An album reader reaching the owner's library | grants per referenced object only, ended with the reference |

### Moving to it

No re-encryption at all:

- The current generation key is the personal space's epoch-0 key (and each
  older generation the epoch it was); old bundles keep opening through the
  existing chain. New files get file and chunk keys; old ones move to the
  new form only when cleanup repacks them anyway.
- Shared namespaces: old chunks keep opening with their epoch's exporter
  key, from the key archive. Old data has no file keys, so re-wrapping it
  alone is not possible, and not needed.
- A migration cut off halfway leaves every file readable: an old chunk
  opens under its epoch's key, a new one under its file key, and both are
  reached from the newest key through the chain.

## History

**Not in a release yet** (proposed 2026-12-23, for David to decide). Releases
are built without home-loss protection: no recovery commits, no mark on an
account, and a box deletes when told, as release 0.46 does. A deleted file
stays in its owner's history (every version for 30 days, one a day for a year,
then one a month), and nothing yet stops an unlocked device from purging that.
Pieces are spread over homes as before, with no guarantee. The switch is
`protection::ON` in `core/storage/store/src/protection.rs`, compiled in; the
rules below are what holds once it is turned on, and its tests build with it.

Deletion-recovery requirement agreed 2026-12-12. The implementation and
validation evidence are tracked in [storage implementation](../internal/storage-implementation.md):

- Deleted data remains recoverable for at least 90 days after deletion,
  including the metadata and encrypted key material required to restore it.
  The period starts at deletion, not at the file's creation or last edit.
- There is no override of this minimum, including for the account owner.
  Permanent purge, history thinning and cleanup must not bypass it. A
  compromised authorized device must not be able to erase both live data
  and the retained recovery data. Protection against faulty releases and
  malicious boxes must be addressed by the recovery design, within the
  available failure tolerance.
- The deletion interface remains to be designed. Retaining data through
  the same unrestricted deletion authority is not sufficient.
- One exception, decided 2026-12-14 (David): public plaintext. A public Git
  repository's copy (`git/pub/<repo>/`) is purged with its retained versions
  when the repository goes private, on a purge a device of the owner signs
  (git.md, Purging the public copy). Nothing else can be purged that way;
  encrypted data keeps the 90-day minimum. The cost is known: a box cannot
  read the encrypted copy, so it cannot check that one was written, and a
  compromised device of the owner can purge a public repository's history
  from the boxes. Filesystem snapshots taken before a purge still hold the
  public copy until they expire.

### Immutable commits and retained references

Design agreed 2026-12-12. The concrete protocol, trust boundaries and
retirement evidence are specified in [the retention protocol](storage-retention-protocol.md).

- Store encrypted bundles once under the applicable erasure code. Live
  files and recovery history reference the same stored data; a second full
  erasure-coded recovery copy is not required by this mechanism.
- Every protected save creates an immutable commit preserving the file's
  encrypted metadata, key references and references to its data. All these
  dependencies must be durably stored with the required home-loss
  protection before the save is reported as protected. Updating a catalog
  must not overwrite its only recoverable previous version.
- Treat data, metadata and encrypted key material as one complete recovery
  commitment (agreed 2026-12-12). Publishing pieces alone or a catalog alone
  is not completion. A partially completed save remains pending protection;
  interruption preserves the previous protected version, if one exists.
  Preserve the dependency set through retention: recovery references must
  keep the necessary metadata and encrypted keys alive with the data for
  the entire minimum recovery period. The commit and recovery protocol must
  establish these conditions without requiring a second full file copy.
- A live reference keeps its data indefinitely. Deleting or replacing a
  file, or removing a version through history thinning, retains a historical
  reference and its recovery dependencies for at least 90 more days. This
  is not expiry 90 days after the original write. Longer retention policies
  continue to apply.
- The transition from a live reference to a retained historical reference
  must be durable and leave no gap in protection. A missing or failed
  deletion transition retains the existing reference and data; it may
  waste space but must not lose the recovery copy. There is no separate
  copy-on-delete job whose failure could leave a deleted file unprotected.
- Ordinary clients cannot physically delete or overwrite retained objects.
  Retirement starts a durable waiting period that cannot be shortened or
  backdated by the requesting client. The retention protocol specifies the
  authenticated time bounds and independent authority transitions.
- After the retention period, a historical reference may be removed. Data
  is eligible for reclamation only when no live or retained commit needs
  it, and no upload or other protected operation pins it. Shared chunks
  remain while any such reference needs them. Cleanup must establish these
  conditions before freeing space for reuse; uncertain state retains data.
- Cleanup authority must be restricted separately from ordinary writes and
  logical deletion. Repair, repacking, ratio changes and account erasure
  must preserve retained references and their recoverability too.
- Space is approximately the erasure-code overhead applied to unique
  retained content, plus metadata, padding and packing overhead. At 2+1
  the coding factor is 1.5, not a mandatory 3 for duplicate live and recovery
  stores. Changed and deleted unique data still consumes capacity during
  retention and must be included in accounting and reservations.
- This mechanism does not protect against privileged software destroying
  every holder's disks. Release isolation, rollout limits and protection
  against correlated destruction require the separate OS and release
  boundaries below. The trusted kernel and root custodian remain explicit
  assumptions; references and retention alone do not establish isolation.

### OS enforcement of retention

Design agreed 2026-12-12. NixOS service isolation and the independent root
custodian implement these boundaries; validation is tracked separately from
mechanism implementation.

- NixOS declares separate service identities, filesystem permissions and
  systemd sandboxing so ordinary application and storage-service code
  cannot directly overwrite or unlink committed protected objects, destroy
  recovery snapshots, or release their holds. Writable staging is separate
  from committed storage.
- A small, separately permissioned retention component controls admission
  to committed storage and physical reclamation. It enforces retained
  references, the minimum recovery period and safe cleanup. Nix itself
  does not evaluate the 90-day rule: the OS enforces the permissions that
  prevent ordinary code from bypassing that component.
- Filesystem snapshots provide an additional recovery layer with separately
  controlled deletion. ZFS holds alone are not time-locked retention: an
  identity allowed to release them can remove that protection. Snapshot
  capture and expiration must preserve the same recovery guarantees, not
  merely keep snapshots for 90 days from their creation.
- An ordinary storage update must not be able to weaken these permissions
  or replace the retention component unchecked. Changes to the enforcement
  component and OS policy require separate review and validation, alongside
  the existing staged release process. Test that a deliberately destructive
  storage process cannot overwrite protected objects or remove recovery
  snapshots through filesystem access or the exposed service operations.
- This adds protection against buggy or compromised ordinary services
  without requiring a second full copy of unchanged content. It does not
  guarantee survival of a privileged OS change that removes the boundary,
  a defect in the enforcement layer itself, or destruction of every
  holder's underlying disks.

### Authoritative state and caches

Rule (David, 2026-12-13): the file system is never put at risk.

- Anything authoritative is kept in our own file format. That covers pin
  ledgers, root commitments and their membership, namespace and lifecycle
  records, queued-upload records, and anything else whose loss or corruption
  could lose data or wrongly allow a delete. Our format means whole-file
  `atomic_write` (temp file, flush, rename, directory flush), crash-fault
  tests at every write step, strict no-follow reads on root paths, and an
  independent audit before any destructive decision.
- Caches are rebuilt from the authoritative files at start and are never
  trusted for a delete decision. They are our own paged files too: the pin
  reference index (rebuilt on a disk's first open in each process), the
  root custodian's commitment index (likewise), both `reference_index.rs`,
  and the app's outbox name index (`paged_set.rs`, rebuilt from the staged
  sources and intent files at app start). A cache that changes writes each
  change as a new level of pages under its small root, and levels merge as
  they grow.
- SQLite is allowed for one thing only: the accounting (usage) cache, in the
  process's private cache directory, created empty by every build.
- No authoritative structure has an entry cap. Lists of any length are
  sorted, content-addressed pages (`paged.rs`): a small root names its top
  pages by digest, a lookup reads one page per level, and a full read holds
  one page per level. A list's pages are written and flushed before the
  record that names them, so that record's atomic write is the commit point;
  older generations are removed only after it. A crash at any step leaves
  the previous record whole, and a rerun completes or collects what was
  stranded.

The pin ledger (format 2) is a manifest at `.retained-v1/pins/<key>`: name,
digest, page generation and the dependency tree. Its pages are under
`.retained-v1/pin-pages/<key>/<generation>/`. A retirement names a ledger
by its manifest's digest. A ledger migrated from format 1 (one JSON file
holding every dependency) keeps that file's digest as `legacy`, so records
made before the migration still name it until the ledger next changes. The
root custodian's commitments (format 2) page their dependencies and, once
retired, their membership hashes the same way under
`commit-pages/<key>/<generation>/`. Both migrations run at start, one
atomic record at a time. They are idempotent and resume where a crash left
them. Format 1 stays readable, streaming, so snapshots taken before the
migration still verify.

Accounting is a cache. The store is the only writer of its disks: every
write, rename and removal it performs notes the path, and the next
accounting slice re-examines just those paths and their parent
directories. A slow, paged, resumable walk of the whole tree catches
anything else, such as an out-of-band change, on its next pass. The first
pass is the build, and no total is exposed before it completes. No kernel
watch is held per directory. Canonical collection, which removes the last
copy of a payload, also waits for a full pass begun after its sweep
started, so an alias that the store did not note still holds the payload.

### Verifiable retention time

Design agreed 2026-12-12. The [retention protocol](storage-retention-protocol.md)
specifies pinned operators, exact wire protocols, fault assumptions and
conservative time bounds. Expiry is independent of ordinary system time.

- Use signed time evidence from multiple independently operated external
  authorities, with pinned and authenticated identities. Roughtime supplies
  signed bounds within the complete retirement and expiry protocol.
  Specify the quorum, maximum faulty authorities and acceptable time-error
  bounds explicitly; signatures authenticate statements, not their truth.
  Counting arbitrary fleet boxes as time authorities is not sufficient.
- Neither client timestamps nor a box's OS, BIOS/RTC or bare TPM clock
  reading authorizes expiry. TPM-signed clock values alone are insufficient:
  authorized software can advance Clock, and power loss, resets and drift
  require handling.
- Bind retirement evidence to the exact immutable retirement record and
  its accepted transition. The protocol must prevent precomputed evidence,
  delayed submission, replay or backdating from starting retention before
  the transition actually commits. A time signature over a proposed record
  alone does not establish when that transition happened.
- Cleanup requires independently verifiable evidence that at least 90 days
  have elapsed after committed retirement, accounting conservatively for
  the time bounds at both ends. Time authorization is necessary but not
  sufficient: all live-reference, retained-reference and pin checks still
  apply. Repair or migration must preserve the retention obligation.
- The isolated retention component verifies the evidence itself; it does
  not accept an application or peer's claim that the period elapsed.
  Persist the retirement and evidence so restarts, rollback attempts and
  authority-key changes cannot shorten an existing obligation. Define safe
  key rotation and authority replacement before enabling reclamation.
- Missing, conflicting or insufficient evidence gives one deterministic
  outcome: no physical reclamation. Retain longer and report blocked
  cleanup and its capacity impact. There is no fallback to unsigned time,
  a box's clock, an administrator override or early deletion under storage
  pressure. Ninety days is a minimum, not a promise of reclamation exactly
  on day 90. Time-service outages must not prevent reading retained data.
- Prove that within the stated authority-fault and clock-error assumptions,
  no accepted expiry is early. Test forged and replayed evidence, malicious
  authorities, forward/backward local-clock changes, restarts, delayed
  retirement commits, authority outages and key rotation. This does not
  prevent a malicious box from destroying its own disk; such destruction
  remains a storage failure covered only within the redundancy tolerance.

Prior art:

- [Roughtime (RFC 10049)](https://www.rfc-editor.org/rfc/rfc10049.html):
  signed, challenge-bound time intervals and multi-server inconsistency
  evidence; external honesty assumptions still apply.
- [NetApp ComplianceClock](https://kb.netapp.com/on-prem/ontap/DP/SnapLock/SnapLock-KBs/Why_is_there_a_time_difference_between_system_clock_and_SnapLock_Compliance_Clock):
  retention time separate from ordinary system time; physical-appliance
  outages delay expiry rather than shorten retention. This trusts the
  appliance and is not directly the trust model of a household box.
- [TPM architecture](https://trustedcomputinggroup.org/wp-content/uploads/TPM-2.0-1.83-Part-1-Architecture.pdf):
  timing components, clock adjustment, reset and accuracy limitations.

### Retained data accounting and capacity

Requirement agreed 2026-12-12. Physical namespace accounting and atomic
reservations enforce these local limits; contribution entitlements and
cross-account allocation remain a separate follow-up.

- All stored data attributable to a user counts toward their usage: live
  content, retained history, deleted recovery data, parity pieces, catalogs,
  manifests, encrypted key material and other associated stored metadata.
  Shared stored bytes must not be counted repeatedly merely because several
  versions reference them. Cross-account attribution remains part of the
  contribution and allocation follow-up; it must not leave stored bytes
  unaccounted for.
- Logical deletion does not free the charged storage. Space is released
  only when retention allows it and cleanup safely reclaims the stored data.
- Reserve working capacity for metadata, repair and cleanup. Warn before
  protected capacity is exhausted and stop new uploads before they endanger
  existing protection. Neither storage pressure nor an account limit may
  shorten the minimum recovery period or permit unsafe placement.
- This does not settle the deferred contribution/distribution policy or
  promise that all nominal account allowances can be filled regardless of
  the capacity available in each home.

### Existing behavior

Existing history behavior (subject to the retention requirement above):

- Configurable per folder.
- The default keeps everything forever, and thins large files that change
  often: every version for 30 days, then one a day for a year, then one a
  month. Large is 8 MB or more; often is at least once a week over the last
  13 weeks. Deleted files are kept the same way.
- The current permanent-purge operation needs deliberate confirmation and
  records a deletion that syncs, so another device cannot bring the file
  back. Confirmation alone does not protect against malware using an
  authorized device's credentials; this path must be changed to enforce
  the minimum recovery period above.
- Cleaning up chunks no version uses has a write barrier: an upload pins a
  chunk before it relies on one already stored.
- An alert says when history takes a lot of room: 1 GB or more, and half of
  everything the owner stores or more.

## Placement

- Each next piece of a stripe goes to the most separate place still to be had,
  in layers: a region holding no piece of it yet; else a home (household)
  holding none, in any region; else a box holding none, in any home; else a
  disk holding none. Within a layer, the region, home and box holding the
  fewest pieces, then the disk with the most room. So a box never takes a
  second piece while a box without one could, and losing a whole box (its power
  supply, a theft, a fire) loses at most one piece wherever there are as many
  boxes as pieces. Never two pieces on one disk.
- A box with several data disks is several places, one a disk (os.md, Disks):
  disk 0 is the place the box always was, the others places of their own. A box
  that does not say which disks it has is one disk. One storage server serves
  them all, under the box's one key: every request names its disk, and the
  box answers which disks it has, with each one's room and whether it is up.
  A disk is up while its pool says it is whole; one that fails is a place that
  is down: its pieces are repaired elsewhere (onto a disk holding none of the
  stripe, the box's own others included) and the box serves the rest.
- A box's region is where Cloudflare sees its connection, when the box
  connects to the storage Worker: a US Census region (northeast, midwest,
  south, west) in the US, the country elsewhere, never a city. A box cannot
  set it. The Worker signs it, and keeps no address.
- Homes are worked out by boxes and devices, never by a Worker, and nothing
  about them reaches Cloudflare (decided by David on 2026-12-19,
  [addresses.md](addresses.md), Homes). A box that takes a connection from
  another box sees its address (an IPv4 address, or an IPv6 /56, the prefix
  providers usually give a house), keeps it in memory for 24 hours, and
  signs that two other boxes came from one address, or that a box reached
  it from its own house network. No statement says boxes are apart: homes
  are the linked groups of the last 14 days' statements, a box observed
  alone is a home of its own, and a box nobody observed is in the shared
  unknown home. A lying observer can only merge homes, which spreads pieces
  less, never further than is true; a box cannot place itself.
  Carrier-grade NAT can make two houses one home, the same way.
- The fleet's owner can put a box in a home itself, signed by one of its
  devices with an opaque id; that wins. The name stays on its devices.
- Statements travel in the reach book (transport.md), box to box and box to
  device, sealed whenever they pass through Cloudflare. Devices and boxes
  place pieces by the regions the Worker signed and the homes they compute
  from signed statements; a box with neither counts as the unknown region
  and home, shared with the other such boxes. The region and home in a
  box's or device's settings count only offline and in tests.
- Reads come from the nearest pieces.
- Large files (over about 64 MB) put one data piece on a box in the owner's
  own home, for speed, when that box has room: not if it is fuller than the
  fleet's average or past its fill limit (90%). Small files ignore ownership.
  The rules above always come first; this only picks which piece is local,
  and a change is kept only when the stripe is spread no less. The owner
  names their home on the device, by one of its boxes.
- A box holds anyone's encrypted pieces and is not set up with an owner. Each
  owner's pieces and records are kept apart, and checked against that owner's
  own account.
- A box serves every current member: an account the users Worker's names
  log, checked whole by the box itself (Removing a member), holds with a root
  in force, by its storage name. A removed member's root is no key at all
  there, and once the box has seen the removal it never serves them again,
  whatever a later read says. A new member is served from the first read of
  the log that holds them (a name the box does not know reads the log again,
  past the users Worker's kept answers, once the last read is 5 seconds old;
  since anyone can send such a name, a box does this six times, then once a
  minute, so a new member waits a minute at most), and a removed one is refused from the first
  read that says so (each repair round reads it, and so does every check of
  a root). With the users service away a box goes by its own copy of the
  log, signed by the service: for reading one day from the service's last
  answer, for saving five minutes. It writes down when that was and how long
  the log was, so a restart in between changes nothing; a copy that does not
  go as far counts from its own signed time. A clock set back does not
  lengthen it; one that stood still while the box was off (a dead battery and
  no network time) does, by that long. A box with no copy, or
  an older one, serves no member until the service answers. Besides, a box
  serves the owners its own sealed secrets list (the admin's, from before the
  users service: storage accounts no account of the log holds), and none it
  saw removed. Nothing else adds an owner: no Worker's word, no other box.
  The storage Worker serves the same: the members of the users Worker's
  signed roots table, and the owners its settings list. Upload tokens, later,
  bound how much each member stores (accounts.md, Storage limits); they do
  not decide who is a member.
- A member's device learns the fleet's boxes from the storage Worker: each
  box's name in the fleet and the network key its TPM key bound (the
  binding the box gave the Worker, and the TPM's signature over it), each
  signed by the Worker's key, which the device knows from fleet.json and
  checks. Anyone may ask: names and network keys say nothing of whose a box
  is. A device given a box's TPM key checks the TPM's signature too. A Worker
  that lies can name a box that is not the fleet's; it gets pieces it cannot
  read and can withhold them, which costs availability within the ratio,
  as dropping the relay's traffic already can, never what is in the files.
- With fewer places than pieces, pieces share regions, homes or boxes, never a
  disk, and an alert says what is missing until there are enough. On one box,
  the ratio only protects against a disk failing.
- Each box's alerts (missing pieces, files below their ratio, history's room)
  come as numbers its box report reads, from its own repair rounds and from a
  record each owner's device signs at every sync; nothing names an owner or a
  file.

## Uploads of a locked phone

What a box does for a phone's add key ([add-key.md](add-key.md)). No phone
makes one yet: this is the boxes' part, `core/storage/net/src/adders.rs`, by
the rule in `core/storage/store/src/adder.rs`.

The phone's side is in two files of storage and one of Photos. In
`core/storage/store/src/granting.rs` an unlocked phone signs its add key's next
grant and picks up to three boxes, in different homes where it can. In
`core/storage/store/src/sending.rs` a locked one sends a file to them part by
part, the header last, and goes on where it stopped. Once all of those boxes
hold it, or two for a day, the phone drops the file's key. It reaches a box
directly or over the transport (`core/storage/net/src/drops.rs`), never through
the Cloudflare relay.
Photos puts the two together in `app/photos/src/photos_locked.rs`. What a
locked phone needs lies in `photos/locked/` under a key of the phone's own: the
add key, its grant, the boxes' addresses, our relays and the account's chain
to show them, the backup's settings, what was sent, and a record of each file on
its way. A run opens a transport of its own with the add key
(`app/device/src/adding.rs`), makes connections with those boxes alone, and
closes it at its end. An unlock makes a new grant once the last
is a day old, and looks at each file sent while locked: filed in, it counts as
backed up, also if its photo was deleted since; half sent, or at no box whole
for a week, it is given up on the list first and then sent by the unlocked
phone. Until one of these is so the unlocked backup leaves the file alone. A
run and that backup take turns by a lock on `photos/locked.turn`. No
phone has such a key yet (`Phone::keys`), so none of this runs.

- One of the account's devices puts the grant at `adders/<add key>` in the
  account's space, signed by the phone it is for. The box takes it only from
  a device that is in the account now, and only with a higher number than the
  last it saw of that phone. The newest grant of a device in the account
  can't be deleted, so an old one can't be shown again.
- The key may put a part at `drops/<its own key>/<item>/<part>`, and ask
  whether a part there is whole by its length and hash. A part is never
  changed. For anything else it is answered as a key nobody knows. The grant
  is looked at against the newest account link for every request.
- The parts of all the account's phones count together against the grant's
  half, each phone's against its own limit, and a box more than 90 % full
  takes none. The count is read from the disk after a restart.
- A connection of an add key is for these requests alone: the feed and every
  other protocol close it, and it ends when the grant no longer stands.
- Nothing of it comes through the Cloudflare relay.
- The account's devices list, read and delete parts as they do all else in
  their space. They put none there.

How an unlocked device files them in is in `core/storage/store/src/filing.rs`,
and for Photos in `app/photos/src/photos_filing.rs`: at an unlock and every few
minutes, each upload a step on. It finds the finished uploads of add keys that a device
of the account granted, and reads each part from any box that has it whole.
The names of those filed in, or given up by their phone, are kept for each add
key in `.commonty/phone-uploads/<add key>`, a file every device writes; a name
on it stays on it. The parts go only while that list is whole at the boxes and
the other devices were told of it.
A photo gets its id from the add key and the item's name, so two devices that
file it in make one. It goes on the list once its record and original were read
back whole from the boxes. Until it is added its parts are on the device's disk
as the phone sealed them, in `photos/filing/`.

## Removing a box

- A member takes one of their boxes off their account from a device of
  theirs (the app's Hardware tab). Its "this box is mine" record says so at
  once (accounts.md, Privacy), so none of the member's devices puts a new
  piece of theirs there.
- At each sync, a device of the member moves the member's pieces off it:
  each piece is read from the box and checked whole, written where
  placement picks (never a disk that holds another piece of the stripe,
  never a removed box, which repair never rebuilds onto either) and checked
  whole there. Only then are the stripe's
  records written without the box and its copy there deleted. The record
  stays, marked removed, so no device of theirs puts a piece there again;
  adding the box back replaces it.
- Nothing is deleted that is not whole somewhere else. A box that is away, a
  copy that does not check out, or no room elsewhere (three boxes at 2+1,
  say) leaves the piece where it is; repair throws away a bad copy and
  rebuilds it as before, and the next sync tries again. What the member
  uses does not change: the same pieces, elsewhere. Nor is a copy deleted
  whose going would leave two pieces of a stripe on one box alone: it moves
  too. A box that does not answer is asked once in a pass and left out of it; it
  hears of the new record from the others when it is back. The copy goes only
  once boxes with enough pieces for the file hold that record. While a removed
  box keeps pieces, the Hardware tab says to leave it on.
- It stops storing that member's pieces only. Other members' pieces stay:
  only their owners decide where their copies go, and their devices are not
  told the box was removed, which would say whose it was. If the box then
  leaves the fleet, repair rebuilds their pieces as for any box that fails,
  within their ratio.
- What a device put on the box for the owner's others to take in (`drops/`,
  add-key.md) is in no catalog and nothing moves it. Until a device has taken
  it in, the box counts as keeping something, as with a piece that has not
  moved. A box that does not answer keeps what it last said.
- It is not private from boxes: a box keeps each owner's pieces apart, so
  the removed box, and the boxes the pieces go to, see that one owner's
  pieces leave it (accounts.md, What is proved).

## Removing a member

Revised with David 2026-12-06; not implemented. This replaces the existing
blanket read/write refusal and fixed local deletion timer.

The 2026-12-12 retention requirement also applies to account removal. An
export deadline or terminal account-purge decision cannot authorize early
physical reclamation. The current implementation blocks account erasure
until independently verified retention authorization is available; see
[implementation status](../internal/storage-implementation.md).

- A checked admin ban blocks the member's uploads immediately but permits
  downloads of their existing files for 30 days. Any current admin can
  extend that deadline with a signed, ordered account-log operation. No
  extension restores uploads or jobs (accounts.md, Bans and download access).
- Each box checks the users log and the storage identity it binds to the
  account. Authorization distinguishes content writes, reads needed for
  export, credential maintenance and internal repair; it cannot be one
  boolean that refuses the whole account. The relay, account-chain checks,
  catalog and piece endpoints must all honor this distinction.
- A banned member can authenticate and recover the keys needed to read
  their existing files. Restrict credential-maintenance mutations to their
  security purpose; they must not become a path to uploading new content.
  Keep catalog and generation history needed for export until expiry.
- Healthy boxes continue repairing the banned member's existing files
  throughout the download period, including extensions. Repair writes only
  reconstruct already-authorized data; member uploads remain refused.
- The ban's export deadline is shared checked state, not 30 days after each
  box first notices it. Deletion checks the latest accepted extension under
  a specified freshness/serialization protocol. A stale or disconnected box
  must defer irreversible erasure when it cannot establish that the deadline
  is current. Define the race between extension and deletion before enabling
  cleanup; a previously fetched log alone does not solve it.
- After the deadline, and only after every applicable retention obligation
  is verified to have expired, cleanup may erase that member's encrypted
  pieces, records and staged uploads. It erases no other member's data and cannot
  revive a ban or shorten a deadline by replay. Extensions cannot restore
  bytes already erased. The user's own downloaded copies are unaffected.
- The banned member's boxes count as leaving immediately, even while their
  account can download. Stop placement and jobs there, revoke participation,
  and repair every affected member's pieces without the ordinary failure
  delay. Never assume those boxes remain connected, cooperate with a drain
  or erase themselves. Admins resolve ownership locally from encrypted
  moderation records (accounts.md, Ownership and moderation).
- Removing a box from one member's personal placement preferences remains
  the per-member drain above. A physical box's departure or fleet revocation
  affects every member whose pieces it held (os.md, Removing a box).

## Closing an account

Decided 2026-12-19 (accounts.md, Closing an account); built
(`net/src/closed.rs`, `store/src/time_evidence.rs`).

- A closed account is served for reading and repair for 90 days and
  refused every write (the users log's policy, as for a ban's download
  time). Its own boxes leave the fleet at once.
- A box erases the account's space on each of its disks (every piece,
  record and catalog, so its files, their history and deleted versions, its
  mail and its public Git copies) and the pieces other boxes sent for it
  only when both hold: the users log it checks whole holds the account's
  expiry, which the users Worker writes only once its log time passed the
  deadline and after which nothing restores it; and signed time says 90
  days passed since this box first saw the close.
- Signed time is Roughtime from the pinned operators, with the same
  operators, quorum, radius and checks as the retention design's signed
  time (storage-retention, Verifiable retention time). When a box
  first sees a close it writes it down (`closed.json`, beside the piece
  store), then makes a fresh challenge: the operators' latest upper bound
  is its start, no earlier than the close. Erasing needs a second fresh
  challenge whose earliest lower bound is 90 days past the start. The
  policy a close started under is kept with it, so a settings change cannot
  shorten it. No quorum, disagreeing answers or operators it does not pin
  erase nothing: the space waits and the round says why. The box's own
  clock is never asked, and the users Worker's clock alone erases nothing.
- A box that first sees a close late (it was off, or joined later) counts
  from then; a restore drops the note, and a later close counts again.
- With home-loss protection the piece server holds no right to erase. The
  retention service reads the same log and counts its own signed 90 days,
  and then takes away the account's files, their kept versions and every
  record about them. Its root custodian does both again for itself, and only
  then lets the account's snapshots go and drops what it signed for it; it
  signs nothing more for an account it closed. The account's 90 days are its
  deletion's 90 days. Cut short, each finishes at its next pass.

## Repair

- Each piece's stripe record carries a list of where its siblings are. What
  the owner's device signs is what cannot change: the bundle, ratio, sizes
  and every piece's fingerprint and Merkle root. The list of holders changes
  as boxes rebuild pieces, which they do without any key, so it is a hint,
  never proof: a box checks a sibling by reading its piece against the signed
  fingerprint, and readers join the lists of every valid record. Each box
  checks the siblings of the pieces it holds, on the other boxes as the
  storage Worker's signed boxes list names them (boxes are data: a box's
  settings name no peers), refreshed hourly; a box the list drops is out of
  repair's fleet and no peer to the piece servers from then on.
- A box reads each of its own pieces in full once a week, each at its own
  moment in the week, so a round reads only the pieces whose turn fell since
  the last round began; the rest have their header checked against the
  signed fingerprint and their length, and are read in full when those look
  wrong. The first round after the piece server starts reads every piece in
  full, so what changed while the box was down is found at once. ZFS
  checksums cover silent rot in between. A piece found bad is thrown away and
  rebuilt.
- A device lets its cached copy of a bundle go only once every piece's header
  and length check out on a box that holds it, never for a box's word that
  it has the name.
  A fixed rule picks one surviving holder to rebuild a missing piece, and the
  rebuilt piece is only kept under a lease for that piece, so two boxes that see
  different silences never both rebuild it.
- Only the owner decides that a copy goes. On sync, the owner's device checks
  the copies itself and signs a record of where each piece is kept. A box
  removes its copy only when the newest such record leaves it out and keeps
  the piece on a box with a higher number, whose copy the box checks first.
  Never for the Worker's word, another box's list, or an older record.
- Copies only give way to higher numbers, so two boxes never remove their
  copies for each other, even when two devices sign different records at
  once. The highest copy of a piece stays until its box fails.
- Rebuilding is arithmetic on encrypted pieces: the box doing it reads nothing.
  It learns where an owner's pieces are and how large, not what is in them.
- Boxes send each other encrypted pieces, to signed requests only. A box
  signs the addresses it answers on directly (its house address, and a
  global IPv6 one) in its reach record, which boxes hand to each other and
  to devices (transport.md, Finding each other); devices and boxes try
  those first, where the Noise handshake checks the box's key, and the
  Cloudflare relay only when none answers, so traffic inside a house costs
  no Cloudflare request per piece (docs/internal/cloudflare-budget.md).
  Next, direct connections between any two boxes or devices wherever they
  can be made ([transport](transport.md)), the Cloudflare relay as the last
  resort, and only within its hard budget: a box 10 frames a minute and 200
  a day, a device 10 and 100, urgent frames only while the fleet is quiet
  (docs/internal/cloudflare-budget.md, Per path caps). A request the budget
  holds back counts as the box not asked, never as a piece lost: repair
  leaves that stripe for a later round and rebuilds nothing for it.
  A connection carries nothing new to trust: the peer's key is
  checked against the signed boxes list or the account, and every request
  and answer is still signed and every piece encrypted by its owner.
- A request is taken once (its nonce) and only within two minutes of the
  box's clock either way, so a sender's clock may be up to two minutes off.
  The nonces a box took go with a restart, so it takes nothing signed at or
  before the second it started; it says that second in its refusal, signed,
  and a sender whose clock is behind signs again just after it, once.
  The room to remember them is shared out: the members' and the fleet's own
  boxes' are apart, and within each nobody holds more than is still free, nor
  ever finds less than 1/128 of it (`server.rs`, `REQUEST_ROOM`). A member's
  devices count as one, so no member locks out another, nor repair.
  A device several accounts list is refused only when all of them are full, so
  listing somebody else's device cuts nobody off.
- A box that falls silent: files left with no spare piece are repaired after
  10 minutes, others after about a day. When it returns, each rebuilt piece is
  there twice. The older copy's box stays the kept one while its copy is
  whole; a rebuilt copy on a box with a lower number goes after the owner's
  next sync, one with a higher number stays as a double.
  A box that only the Cloudflare relay reaches carries few pieces a day
  (docs/internal/cloudflare-budget.md): what is lost comes before looking
  after what is not, and the box says how many pieces it is behind and which
  box only the relay reaches.
  A box that answers without a piece it was to hold may have lost them all, as
  one with a new disk has. The box that finds this asks at once for what else it
  is to hold, of the stripes whose rebuild falls to the asker, and rebuilds what
  is gone; the record of a rebuild tells the stripe's other holder, which does
  the same. Four pieces found in a row end it, and another box's word does not
  begin it again for a day. Behind the relay alone, 12 pieces are back within an
  hour or so, and 36 mostly so, the rest when the next day's frames begin.
  Only a box's own answer makes a piece lost: the word of another box costs a
  few questions and nothing more (`service.rs`, `search`).
  A round in which this box may not ask, its relay budget spent, adds nothing
  to a box's silence. A box off the list, or a disk its box names no more, is
  silent from its last answer like any other.
- A box that holds only doubles of a stripe counts as one that holds nothing:
  when no other has room, it takes the next lost piece, and its doubles stay.
  After twice the wait any holder does the rebuild. If the room is on that
  holder itself (no box gets a lease for its own disk), it counts its own
  double as the piece and puts the lost one where the other copy is.
- That can leave a box with two pieces, one of them also elsewhere. No copy is
  let go for a box that holds another piece of the stripe, and two pieces that
  are on one box alone are spread again once a box has room.
- For 20 minutes after a box sent a rebuilt piece, no other piece of that
  stripe is taken from another box, which picks again in its next round
  (`server.rs`, `arrives`): it may have picked this one before it heard. That
  memory is gone when the copy is let go, and when the box starts again.
  Boxes of 0.46 find no room there; a newer one does it for them after twice
  the wait.
- A round ends whatever the other boxes do. One that stops answering while it
  runs, or costs it a minute in vain, is not asked again in it: each piece of
  it then counts as not answered for, as after an ask in vain. Only a small question left unanswered does that,
  never a whole piece that did not get through a slow line. After 10
  minutes, time lost in vain aside, nobody is asked, and the next round goes
  on at the stripe where this one stopped; those left say `waiting`. For four
  boxes the worst is 43 minutes, all others hanging in the middle of it: the
  first asks 6, the round 10, 7 for each of the three, a last late answer 6.
- Repair is throttled so it does not swamp a home connection.
- A Cloudflare Worker checks without tracking every piece: it asks random
  boxes to prove they hold random pieces, grants the repair leases, and raises
  an alert when a box fails its checks or repair falls behind. It can read
  nothing, and it cannot get anything deleted: a Worker that lies can only
  delay repair, waste work or raise false alerts. It never sees a stripe:
  a piece is named to it only by an id derived from its signed fingerprint,
  so it cannot tell which pieces belong together nor learn homes from which
  boxes never share one ([addresses.md](addresses.md), Repair). A check is answered with a random part of the piece and its path to
  the piece's Merkle root, so a box that kept only fingerprints fails.

## Speed

Each of these is a test the code must pass. Those one machine can measure
run in the `storage-speed` check, those over a network in the
`storage-speed-net` VM test; each is checked against a yardstick measured in
the same run (plain TCP, the cipher alone, a plain read), so a slower machine
does not fail them and slower code does. Reading from boxes elsewhere is
measured through the relay, not checked. Numbers: core/storage/BENCHMARKS.md.

| Measure | Target |
| --- | --- |
| A file already on the device | Disk speed |
| Reading from boxes in the house | What the network allows (about 110 MB/s on gigabit) |
| Reading from boxes elsewhere | What their upload allows, nearest pieces first |
| A movie starting | Under a second, anywhere |
| Saving | Done on the device at once; uploading follows |
| Reading or saving while an upload runs | Never waits on it: the app's uploader holds the client only between its steps (`core/storage/store/src/upload.rs`), and a sync uploads at most 10 s |
| Listing 10,000 files | Under 100 ms, from the local index |
| Encrypting and splitting | Over 1 GB/s on a laptop: never the slow part |
| A device back after a week away | Caught up within seconds, files aside |
| A sync with nothing new | The same work however many files there are |

What a sync works out from the whole catalog is kept until the catalog
changes (`store/src/memo.rs`). Still growing with the files, but not at every
sync: the catalog told again each hour, and the copy of it made at most once
a minute, while the app reads it, to note when boxes last answered.

## Reading on the device

Getting anything from storage is instant and never asks every box
(2026-12-20, after Photos went blank while uploads ran, Movies waited on
box answers, and Developer settings and Computers waited behind the startup
sync). Three rules, each a test:

1. Local first. Everything a screen needs to draw is on the device: the
   catalog (lists, versions, settings files' places), and the bytes of small
   state files (settings, kept allows and switches, catalogs of a service,
   library indexes, Projects' changes: files up to 4 MB in the folders the app
   names). Those
   bytes are kept as the sealed chunks the boxes hold (`keep/` beside the
   catalog, at most 32 MB, oldest read first out), so they are encrypted at
   rest exactly as the bundle cache is, and a chunk is named by its hash, so
   a kept copy can never be another version's. What an app cannot open
   without (`keep_always`: Passwords' records, not its attachments) never
   makes room for others while it is current, and is not counted in the
   32 MB; read from what is Kept on this device it is copied here, so letting
   go of that does not take it away. Library files (pictures,
   videos, documents) are kept only as Kept on this device says, and in the
   apps' own bounded caches.
   After each sync the small state files that changed are fetched in the
   background and the window is told (`commonty-changed`); a screen reads
   again from the device.
2. The sync never holds reads. The client goes out for a sync as before,
   but first leaves a read copy behind: the same client, its catalog shared
   (copied only when the sync first changes it). Every read runs on the
   client at home or on that copy, never while holding the device's state,
   and never waits for the client to come back. A plain file saved while the
   client is out goes into the device's inbox (as saving while locked does,
   sealed to the account), is read back from memory at once, and is taken in
   when the client is back. Only plain screen state goes that way (the apps
   shown and their order, Photos' and Movies' preferences): a key, a counter,
   a grant or a record of who may do what goes into the catalog on the disk
   before it counts. No change is refused for a sync: while one waits, the
   sync begins no call to a box and leaves the one under way to end by
   itself, its answer noted and "not asked" told to the sync, so the client
   is home within a call's look (20 ms) and the sync goes on at the loop's
   next look. After five passes in a row that gave way, the next may keep a
   change for a second at most, so a sync ends however often something
   changes. Every wait on the window's path has
   a bound: a box read the window asked for gives up after 15 s with "the
   boxes did not answer".
   Nor does a change of a record several devices write (`merged.rs`) wait for
   a box: what a person changed is saved on the version it was made from, or
   joined with what is there if that is on this device, or else saved beside
   it as another device's change would be, and joined at the next update.
   Work behind the person (`update`) reads with no client held and writes
   only if nothing arrived meanwhile.
3. One box. A piece is read from the nearest box that holds it, by the
   reach book's guess and then measured round trips; a box that fails or
   sends a bad piece goes to the back, and only then is the next tried. A
   whole bundle is rebuilt from the k nearest pieces. The holder lists are
   asked of the boxes nearest first, one at a time, stopping once a read
   succeeds.

What still asks every reachable box, and why: the sync (each device's
catalog may be newest on any box, and this device's catalog is told to all
of them so any one can be lost), uploads and repair (pieces go to distinct
places by the placement rule), and the account chain (the longest valid
chain wins, so it is read from all and checked). None of these is on a
screen's path.

### Threats and proof obligations

| Threat | Met by | Proved / tested |
| --- | --- | --- |
| A long sync or upload blocks a screen | reads on the read copy, no wait on the client | `Storage.LocalRead.read_finishes`, `old_read_starves`; `reads_stay_instant_during_a_sync` and `_during_an_upload` (under 50 ms) |
| A deadlock between reads, saves, the sync and uploads | the state lock held only for O(1) steps, never across a wait | `Storage.LocalRead.never_stuck`; `a_change_waits_one_sync_step_at_most` |
| A screen shows older state than it showed before (rollback) | read copies only replace older ones; kept chunks named by hash; catalogs taken only by higher seq | `Storage.LocalRead.read_not_older`, `read_mono_reach`; `no_rollback_across_syncs`, `read_copy_is_the_client_as_it_was_and_writes_nothing` |
| A box serves a stale or changed kept file | kept bytes checked against the catalog's chunk hash and key | `Storage.Integrity.read_correct`; `kept_chunk_tampered_is_refused` |
| The background refresh never catches up | a finished sync's copy holds every version the boxes signed | `Storage.LocalRead.refresh_converges` |
| Reading one box trusts it | every piece checked against the signed fingerprints, next box on failure | `Storage.OneBox.read_verified`; `one_box_bad_piece_falls_back`, `no_box_answers_is_an_error` |
| Reading one box loses availability | the next holder is tried until one honest box answers | `Storage.OneBox.read_available`; `one_box_falls_back_to_the_next` |
| A read asks every box | ranked holders, stop at the first success | `Storage.OneBox.asks_only_until_good`; `one_box_read_asks_one_box` (requests counted per box) |
| Kept state is a library copy | 4 MB a file, named state folders only, 32 MB bound | `keep_is_small_state_only` |
| A security counter, key or grant rolled back by a crash before the inbox is taken in | only plain screen state is deferred; the rest is saved into the catalog first or refused, and the kept Allows' key rotates only after its generation is saved | `a_security_counter_never_waits_in_the_inbox` |
| A save while the client is out is lost or read stale | sealed into the inbox first, read back from memory, taken in after | `reads_and_saves_during_a_sync`, `a_save_during_a_sync_survives_a_quit` |
| A screen waits on the network before drawing | screens read storage commands answered from the device | walk steps `DrawsFromDevice*` (every other command slowed 3 s, each screen drawn within 300 ms) |
| The read copy outlives a lock | dropped at the lock with the client; every copy of the sitting revoked, so one still held by a read under way or the refresh decrypts nothing more (checked before each chunk, key or plan), and the generations' keys wiped when the last holder lets go | `lock_drops_the_read_copy`, `lock_stops_reads_and_the_refresh_under_way`, `a_revoked_copy_decrypts_nothing_more` |

## Kept on this device

"Keep on this device", for every app: a folder in Files today, an album, a
film or a page as each app comes to it. One piece does it (`app/device/src/
here.rs`, over the store's `here.rs`), so an app never downloads, counts or
makes room by itself.

- An app says one thing only: which stored files a thing of its own is now
  (`Service::kept_files`), from what the device has. That is asked again after
  every sync, change and unlock, so what is added to a kept folder follows by
  itself. A rename or move made here carries the thing along; one made on
  another device is followed by the files that were in it (a file's size and
  its first chunk). What is deleted is no longer kept, and is again once it is
  put back.
- What is held is the chunks as the boxes hold them, sealed under their own
  keys, in `here/` beside the catalog, each named by its hash. So every read of
  any app finds them with no box and without knowing of this, each is checked
  at every read as a box's answer is, and the lock needs nothing more: without
  the catalog's keys they open for nobody.
- What was opened lately stays too, without asking: files up to a quarter of
  the limit, within what the apps' own caches leave of "Keep recently viewed"
  (at least a quarter of it). The least recently read go first; at 0 nothing
  stays.
- What is kept never goes to make room. Everything else does: when the disk has
  less than a twentieth of itself free (at least 1 GB, at most 10 GB), what was
  opened lately goes, and what is still to come waits and says so. No save
  waits for any of it.
- It comes behind the window, four chunks at a time, after whatever a person
  waits for. Where a box does not answer it stops, and goes on at the next
  sync.
- On a phone it goes on with the app in the background until Commonty locks,
  and after the next unlock from where it was. A network that counts what is
  used is left alone unless the person allows it (Settings, Storage).
- The list of what is kept is this device's alone, sealed to its key, in two
  copies (`kept-here`). Settings, Storage shows all of it, how large it is, and
  lets go of it.

App 0.14 reads neither `here/` nor `kept-here`; nothing it reads is changed.
`here/` is not `keep/`, which that version cuts to 32 MB.

A shared space's files are read another way and kept as shared-content.md says
(With no connection), on the same list.

### An app's Download button

An app writes one function and places one element. It never downloads, counts,
seals or makes room.

1. The device part: `Service::kept_files(device, id)` answers the stored names
   of the files that the thing `id` is now, from what the device has: a song's
   one file, an album's songs, a playlist's, a page's with its subpages. None
   where there is no such thing. A choice of quality is made there (the small
   copy on a phone). `id` is the app's own and must outlive a rename; a thing
   kept by its name says so with `Device::here_moved`.
2. The screen: `here.button(things, { small, label })` from `app/web/here.js`,
   `things` being `[{ app, id, title }]`. It is the kit's `c-keep`, and says
   the same everywhere: Download with its size, how far it is with a cross that
   stops it, what it waits for, Downloaded. What does not fit the disk is said
   at the press, before anything comes.

   `here.item(things)` is the same as a line of a menu, `here.mark(thing)` the
   sign beside a name, `here.stateOf(things)`, `here.keep(things)`,
   `here.letGo(things)`, `here.sizeOf(things)` and `here.watch(f)` are for a
   screen that draws its own.

A whole list is one call, all of it or none. An album or a playlist is better
kept as one thing than as its songs: then what is added to it later follows.

The window's command `here`, which the above uses, `action` being one of:

| `do` | with | answers |
| --- | --- | --- |
| `list` | | `{ things: [{ app, id, title, files, bytes, have, gone }], lately, waits, busy }`; `files`, `bytes` and `have` are null until the device has looked |
| `keep` | `things` | the same; an error, and nothing kept, if one of them is not there |
| `letGo` | `things` | the same; it also stops what is still coming |
| `size` | `things` | `{ bytes, have, room, fits }`: all of it, what is here already, what this disk still takes. A file in two of them is counted once |

`waits` is `{ why: "nothing" | "boxes" | "mobile" | "room", need, free }`. The
page hears of every change as `commonty-changed` with `here`. From the device:
`Device::here_keep`, `here_let_go` (Movies removing what was watched).

Reading it takes nothing new: `Device::get_file`, `plans::read` and every other
read find what is here first.

While locked: `Device::here_file(app, name)`, asked while unlocked, gives a
`HereFile` for a file that is all on this device. It holds that file's chunk
keys alone, asks no box, and reads on after the lock; the app lets go of it
when its design says. Only the apps in `WHILE_LOCKED` get one: Music, for the
queue that plays (music.md, Playing while locked). Another app is added there
only once David has said yes to what it opens while locked. A file from before
chunks had keys of their own has none to give, and stays closed.

### Threats

| Threat | Met by | Tested |
| --- | --- | --- |
| Someone with the disk reads what is kept, or what it is called | chunks as sealed as on a box; the list sealed to the device key | `it_is_sealed_on_the_disk`, `the_list_is_sealed_and_kept_twice` |
| A changed or swapped chunk on the disk is shown | opened with its own key and name, refused, asked of a box again | `a_spoiled_copy_is_refused` |
| A removed device keeps the files | `here/` and the list go where the device learns it left | `nothing_of_it_stays_once_the_device_left_the_account`, `forgotten_nothing_stays` |
| It can be read or changed while locked | the command is refused, and no read copy outlives the lock | `what_is_kept_opens_with_no_box_and_after_a_restart` |
| An app reads more than it may while locked | only an app on the list gets a file, and with it that file's own keys | `a_file_that_is_here_is_read_after_the_lock`, `a_whole_list_is_kept_in_one_call` |
| A full disk stops a person's save | room is left for everything else, whatever is kept | `some_of_every_disk_is_left_free` |
| What is kept is thrown out for room, or because an app could not say what it is | only what is not kept is counted; nothing goes until every app has answered | `what_is_kept_never_makes_room` |
| It runs up a phone bill | waits on a metered network, and where the phone cannot say | `nothing_comes_over_mobile_data_unless_allowed` |
| An earlier version finds its files changed | everything new lies beside them | `an_earlier_version_finds_its_files_as_they_were` |

## What is proved

Every change to these rules is proved safe before it is relied on. Proving
the code shows it does what it says. These show that what it says is
right: properties of the whole system, modelled in Lean, with boxes failing,
devices offline and messages late or out of order. 1, 3, 5 and 7 come first:
they are where real systems have lost data.

Nothing is lost:

1. Durability: with pieces placed by the rules, losing any m places leaves
   every file rebuildable.
2. Repair never makes things worse: no step lowers a file's spare count, even
   interrupted, even with a Worker that lies.
3. Repair finishes: with enough healthy boxes, every missing piece is rebuilt,
   by exactly one box, while boxes come and go.
4. Changing the ratio is safe: old pieces stay until the new set is complete,
   even if it stops halfway.
5. Cleanup never removes what is still used, an upload in flight included,
   with packs per space and album entries that point at the owner's copy.
6. Thinning history never removes the newest version or anything in the 30-day
   window.

Devices agree:

7. Syncing converges: devices that have seen the same changes end with the
   same index, in whatever order they arrived.
8. Keeping both never loses a version: every save from every device survives,
   under its name or as a conflict.

Only the owner reads, and nothing is faked:

9. Boxes and the Worker learn sizes, counts and locations, and nothing else,
   assuming the encryption library is sound.
10. A changed piece is found before it is used.
11. The recovery key alone recovers everything; without any key, nothing can be.
12. A box missing part of its pieces passes N random checks only with a
    probability that is provably small.
13. Replacing the recovery key: once a box or the Worker holds a hand-over,
    no step it takes accepts anything the old root signed, against
    everything a holder of the old key alone (and devices of its own
    making) can offer; a hand-over a box holds is displaced only by the
    race, at the one link where two chains part, by a branch a device
    vouched for there took part in, over one none took part in (no two
    accepted successors otherwise; removing every vouched device with the
    root wins nothing; a backed branch is never rolled back); a box anchored
    in the users log keeps what it holds against anything offered at a root
    the log does not hold; and every
    generation made after the hand-over is sealed only to the new recovery
    half and the devices.

Keys (Key hierarchy):

16. Epoch secrecy: a member removed at epoch e never gets a key of an epoch
    at or after e, and no write accepted after the removal is sealed under
    an epoch before e.
17. Readability: every file stays openable by every current member and by
    the recovery key through the epoch chain, a migration cut off halfway
    included.
18. Revoking re-encrypts nothing: a revoke and the next write touch no
    stored chunk, and everything readable before stays readable.
19. Authenticity: every entry a device takes was signed by a way with Write
    at its ordered position, and every chunk it takes matches its committed
    hash and key commitment; an album reader reads exactly the objects the
    album references, and nothing once the reference or the member is gone.
20. Dedup stays in a space: it never points at another space's chunk, and
    still never loses an original.
21. Anti-rollback: the epochs and heads a device takes never go backwards.

Removing a member:

14. Revised target, not yet proved: a ban refuses uploads but permits export
    and internal repair until the checked, extendable deadline. Erasure
    requires current authorization past that deadline, never ignores an
    accepted extension and changes nothing of any other member. The existing
    removal proof covers the superseded fixed-grace policy only.
15. Current implemented membership gate, under the old removal policy: a box
    serves the current members and the owners its own list names. A write
    reaches an owner's space only when the last checked log holds that owner
    with a root in force, or the list names them, and the box never saw them
    removed. A retired root cannot confer membership again through a stale
    table or restart. A box with no list that has read nothing serves no one. The revised policy must split upload and export authority.

Reading on the device:

22. Reads never wait on the sync: a read finishes, with the answer or a
    deadline error, within a bound whatever the sync, uploads and saves do,
    and nothing gets stuck (`Storage.LocalRead.read_finishes`, `never_stuck`).
23. No rollback: a read is never older than what the device confirmed, reads
    only move forward, and after a whole sync every read holds the boxes'
    signed state (`read_not_older`, `read_mono_reach`, `refresh_converges`).
24. One box at a time costs nothing: it returns only data matching the signed
    fingerprints, and reads whenever k pieces each have an honest holder
    (`Storage.OneBox.read_verified`, `read_available`).

Not proofs, and as important:

- Deterministic simulation: thousands of boxes, failures, slow links and
  crashes in one program, each failure replayable exactly. Every check runs
  three fleets of 1,000 to 5,000 boxes.
- Crashing a box at every point of a write, and checking nothing is corrupted.
- The speed targets, on every change.

## Privacy of the fleet's own files

- The fleet's repository and releases are public. They hold nothing that ties
  a box to a person or a place: disks by random partition ids, opaque box
  names, and owners' storage keys only in a box's sealed secrets, where a box
  that predates the users service lists them; members it learns from the
  users log. The `public-facts` check keeps it so (accounts.md, Privacy).

## Public fleet files

The one exception to "nothing is stored unencrypted" (David, 2026-12-09):
public data the service itself ships, today the map's planet file
(photos.md, Map). Never a member's data, never anything a member wrote.

- Written by the fleet owner's device or a release job, which hold an admin
  key fleet.json lists. The file is cut into 4 MiB chunks; each chunk is
  split 2+1 into pieces named by their own BLAKE3 hash, stored in a
  fleet-wide `public/` area on the boxes, outside every owner's space. It
  is counted to the fleet, not to any account.
- A record, `public/records/<name>`, signed by that admin key, names the
  file: its version, size, whole-file BLAKE3, chunk size, and each chunk's
  BLAKE3 with its pieces' hashes and the boxes they were put on.
- The check: a box takes a piece into `public/` only when a record it
  holds, signed by a key fleet.json lists as an admin's, names that piece's
  hash, and takes a record only with that signature. So nothing unencrypted
  is stored outside a signed public record, and a member cannot use
  `public/` for their own data. The client writes plaintext only through
  this path.
- Any member's device and any peer box reads `public/` with no key. A
  device checks each piece against its hash and each chunk against the
  signed record before it uses a byte, and keeps recent chunks in its cache.
- A record replaces the one a box holds under its name only when its
  version is higher (the same bytes again change nothing), so an old signed
  record cannot be put back. A box keeps the record's fields alone, as
  parsed; one with fields outside the signed record is refused.
- Repair: any member's device or box, with no key, re-reads the pieces'
  presence weekly (`commonty-storage public check`; the app on a computer
  does it by itself) and writes any missing piece again from the other two;
  `--full` reads every piece whole. A chunk it cannot make whole is
  reported.
- Refresh (`commonty-storage public refresh`, quarterly), with one trust
  path, the admin's signature over content the admin's own device has read
  back (coordinator's decision, 2026-12-09):
  - Only a stager an admin named may stage: the admin signs a list of keys
    (`public stagers`, its own namespace) with the boxes it owns that have
    room for the planet (100+ GB), for 90 days at most a year; its
    account's devices are named only when it asks (`--devices`), since a
    device keeps no large data (David, 2026-12-10); boxes and devices both check
    stagings against it. A newer list replaces an older, and each box keeps
    the highest version it took, never deleted, so a box that lost its list
    is not given an older one; a list past its time counts as none. (A
    signed list rather than the account records: a box cannot tell from
    them which account is the admin's.) The refresh downloads on one of David's
    own boxes, which as his hardware is the stager.
  - The stager downloads the new planet and stages it: its record, signed
    with the stager's own key, at `public/staging/<name>/<its key>`, and
    every piece where the record says (`public stage`).
  - A box takes a staging record only when a named stager signed it and
    sent it as itself, only for `planet.pmtiles`, at most 32 MiB, naming at
    most 256 GiB a stager and 512 GiB on the box in all, and only at a
    plausible version, failing closed: an eight-digit date that is a real
    day, newer than the signed version and not after the day after
    tomorrow, and never giving a piece a signed record names another
    length. Staging again keeps the first date. Every piece a box takes is
    exactly as long as its record's chunk gives each piece, signed records'
    lengths first.
  - The admin's device (`public sign`) shows the staged version and its record's digest, then
    fetches Protomaps' own list of its builds over HTTPS
    (build-metadata.protomaps.dev/builds.json) and refuses unless the list
    names the build of that date with the record's size and whole-file
    BLAKE3 (its `b3sum`), so a stager can only ever stage Protomaps' file;
    it then reads every chunk of exactly that record back from the boxes, checks
    each piece and chunk, the whole file's BLAKE3 and its PMTiles header,
    and only then signs that record with the admin key and publishes it.
  - Staged pieces that are not signed, and their records, are dropped after
    7 days, as is a staging whose stager an admin no longer names. Unsigned bytes therefore sit on the boxes for at most that
    long, bounded as above; this is the cost of not needing the admin key
    where the file is downloaded.
  - With the admin key at hand, `public put` (or `refresh --key`) plans,
    signs, stages at `public/staged/<name>` and uploads in one go; the
    glyph pack goes up that way. The box keeps a record it replaced in
    `public/retired/` for a week, so a device reading the old version is
    never cut off mid-read, and its repair rounds then drop that record and
    every piece no published, staged, retired or waiting staging record
    names.
- Delivery (David, 2026-12-15): the map is part of Commonty, arriving
  with the release like everything else, never a step anyone takes in the
  app. `commonty map`, run with each release by whoever holds an admin key,
  puts the GitHub release tagged `map` up: the planet's record, made by
  reading Protomaps' newest build once straight from Protomaps (kept
  nowhere) and checked against Protomaps' build list (size and `b3sum`) and
  its PMTiles header; the glyph pack the flake builds (`map-glyphs`) and its
  record; and `map.signed`, the index naming each file's version, record
  and where its bytes are, signed under its own namespace
  (`commonty-public-index`). Every record names the boxes the storage
  Worker lists then, spread 2+1 evenly. A newer planet replaces the
  published one at most every 28 days; a file whose bytes and boxes did not
  change keeps its signed record.
  - Every box reads the index every six hours (`publicIndex`, from
    fleet.json's first release source). For each file, of the boxes its
    record names that answer, the one with the most free space fetches: it
    stages the signed record on every box, then for each chunk not yet
    whole reads that range from where the index says (Protomaps for the
    planet), paced (10 MB/s), checks it against the record and puts its
    pieces where the record says, through each box's gate, its own
    included. Once every chunk is whole the record is published and the
    old version retires for a week. A stopped fetch picks up at the next
    look; nothing is staged unless every box named keeps a tenth of its
    disk (at least 10 GiB) free past its share.
  - A box that holds the published version puts back what a box lost from
    the other two, and the record on any box missing it.
  - The keyless staging below stays for a fleet without a release; the
    app no longer signs anything.
- Readers take the newest record any box holds. Chunks are read from the
  two data pieces, the parity piece only when one fails, and kept in a cache
  on the device sealed with a key of its own and named by a keyed hash. The
  cache is the device's recently viewed cache: within the person's cap
  (Settings, Keep recently viewed, 200 MB unless changed), the least
  recently used chunks going first. A device never downloads or keeps the
  whole file.

## Later

- The boxes list's freshness by trusted time: the Worker signs the list's
  date, and a box stops taking a list older than a day by that date rather
  than by when its own clock says it heard it (core/storage/NOTES.md).

- How much a friend's box stores for others, against what it is given.
- Moving data from the old system.
- Packing git repositories' objects together. Bundles have no kind today
  (the catalog would need one, and a second open bundle), and a repository
  saved at once already lands in bundles of its own; it is worth it once a
  git service keeps repositories here.

## Built and not yet

Built (`core/storage/NOTES.md` has where it differs from this page):

- Chunks, zstd, Padmé padding, encryption on the device, k+m pieces.
- Placement in layers (a new region, else a new home, else a new box, else a
  new disk), proved on the code (proofs/code, `place.choose_layered`); the
  ratio below the target; the local data piece of large files in the owner's
  home.
- A box's data disks as places of their own, in the pure core and on the wire
  (`disks.rs`, proved: disk 0 is the box's old place, a box's disks are
  distinct and map back to it, an old box is one disk, one failed disk loses
  at most one piece); a box serving them all, each with its own repair that
  sees every disk of every box; devices and the storage Worker asking each
  box's disks and checking pieces on the disk that holds them.
- Device keys, generations, approving a device by code, revoke, the
  recovery key, the account chain on the boxes, replacing the recovery key
  (`Client::hand_over`; `commonty-storage devices replace-recovery --boxes-only` at the boxes alone). The storage command takes a recovery key only on stdin (`-`) or from a file only its owner can read (`@<file>`), never on the command line, where the process list and shell history would show it.
- History, thinned by age and by how often a file changes; logical purge
  and deletions that sync. Retained recovery commitments remain subject to
  the non-overridable minimum recovery period.
- Sync with conflicts kept, offline first; saving while locked.
- Cleanup with the write barrier, and repacking.
- Repair with leases, the owner's signed keep records, a repair budget.
- Range reads from the nearest pieces, decoded from parity when nearer.
- The relay, signed requests between boxes, and the storage Worker's spot
  checks, leases and where boxes are.
- Every current member per box, from the users log checked whole
  (`net/src/removed.rs`, `RootGate::member`), and the owners its secrets
  list. The storage Worker serves the members of the users Worker's signed
  roots table. Proved in the model (15).
- The fleet's boxes, signed by the storage Worker (`boxes`), which the app
  adds to a device's catalog at sign-in and every sync.
- Removing a box from an account: the member's pieces drained off it, losing
  nothing (`Client::drain`, `mine::settle`).
- Closing an account: a closed account's space erased on every disk once
  the users log holds its expiry and signed time (Roughtime, pinned
  operators) says 90 days passed since the box first saw the close
  (`net/src/closed.rs`, `store/src/time_evidence.rs`).
- The old removal policy: boxes read and check the names log, refuse the member at
  once and erase their pieces after 30 days (`net/src/removed.rs`); the
  storage Worker refuses them from the users Worker's signed table
  (`GET /v1/removed`) and forgets their rows after the grace. Proved in the
  model's earlier version of 14; this is not the revised export policy.
- The history warning in the device's status; box alerts as JSON
  (`commonty-storage-box status --json`) for the box report.
- The speed targets as checks on every change (`storage-speed`,
  `storage-speed-net`).
- The key hierarchy for shared content (`core/accounts/keys/src/content.rs`):
  the epoch chain in the manifest, file and chunk keys, signed entries
  checked against Write at their position (`entry_policy`), key
  commitments, anti-rollback of epochs (`content::monotone`), a revoke that
  re-seals the manifest alone; re-encryption only on request
  (`Content::reencrypt`). Proofs 16-21 and proof 5's per-space packs and
  album references in the model (`Storage/KeyHierarchy.lean`), and the
  chain walk, anti-rollback, sealing under the current epoch and an
  album's grant on the code (`AccountsProofs/Epochs.lean`).
- The key hierarchy for personal storage: chunks sealed under random keys
  of their own, kept in the sealed catalog; older chunks move over when
  cleanup repacks them; a revoke, a hand-over and a take-back re-encrypt
  nothing (`Client::reencrypt` only on request); a file's chunks handed to
  whoever it is shared with by reference (`Client::shared_chunks`,
  `crypto::open_chunk_hashed`). Model: `Generations.lazy_revoke_safe`.
- Albums' references at the box gate: a writer names the bundles of its own
  space an album points at (`Users::content_refs`, the users Worker's
  `content/refs`), and boxes serve exactly those to the album's current
  reader key (`net/src/shared.rs`, `read_ref`;
  `an_album_reads_exactly_what_it_references_until_it_stops`).
- The proofs of 1-13 and 15 and the earlier version of 14 in the model,
  and of the core's code; crash tests at
  every write step; seeded simulation, three fleets of 1,000-5,000 boxes in
  every check.

Not yet:

- Albums in Photos on top of the references (photos.md, Sharing).
- The revised download-only ban, extendable deadline and safe expiry
  protocol; immediate fleet departure of a banned member's boxes.
- Upload tokens, which bound what each member stores (accounts.md).
- Expiry of a lost device: it is retired by hand.
- A removed member's "this box is mine" slots are not refused: slots are
  anonymous, so the Worker cannot tell theirs, and they go only once left
  unwritten (a week, or a month once proven). A removed member's device that
  keeps writing them keeps them, as anyone may hold rationed slots, until
  upload tokens or a proof of membership (accounts.md, Not yet).
- Boxes learn of removals from the OS release that gives them the users
  service (fleet.json's `usersOwner` and `adminKeys`); boxes before it serve a
  removed member until then.
- Holder lists are not signed per box: a lying box can cost availability,
  not data, until the owner's next keep record.
- A box that gives no answer to reads of keep records is left out of the next
  passes, however it answers for its room: asked for one record after a minute,
  then after twice as long each time up to an hour, and back at its first
  answer.
- Device keys in secure hardware for the storage command: the app's are
  (app.md), the command's are in a file.
- Packing git objects; sharing, a friend's box, moving the old system's
  data: later.

## Bounded hardware work

Protection is an admission guarantee, not a promise to reconstruct every unchanged file on every save. A client may reuse a previously verified immutable commitment for the exact same state and authenticated holder topology. A cached admission must not be presented as a new integrity scan. Edits, topology changes, failed admission and failed diagnostics invalidate the applicable cache; scheduled scrubs bypass cached integrity facts. Local history summaries must be authenticated and reconstructible from the immutable envelopes. Recovery and transition staging process encrypted catalogs individually rather than retaining every catalog in memory.

A box that stores needs at least 2 GiB of memory. Within the storage quarter of memory, one request reserves room for four copies of a 30 MiB frame out of a sixteenth of RAM, and below about 2 GiB not even one fits. The box capability rule (`os/services/storage/capability.nix`) gives storage only to boxes whose reported memory reaches the floor. A box that runs below it anyway keeps running: its authority answers every request `unavailable` before reading a body, its server answers busy, and its status carries an alert. It never crash-loops, and the protocol limits stay the same on every box.

All storage processes, including privileged retention and snapshot authorities, share the existing aggregate 25%-RAM/no-swap budget. Incoming work reserves bounded memory before reading a frame, retains its reservation through blocking work and response transmission, and has a whole-frame deadline. Each box admits against its own budget. A request that finds the box full waits, unread, for a bounded time and then gets an explicit `busy`, which callers retry later; a busy box is never reported as missing data. Queues, nonce history, inventories, erasure jobs and maintenance batches have explicit entry/byte/work bounds. An operation that cannot fit reports pending or unavailable; it cannot weaken protection, discard history, extend an acknowledgement to an incomplete save or shorten retention. In particular, a resource failure is not evidence that a disk is empty or an obligation has expired.

The current recovery protocol admits serialized envelopes up to 8 MiB, within the transport's 30 MiB frame limit including separately checked request overhead. Small personal snapshots retain the schema-1 inline encoding. Larger personal snapshots use schema 2: encrypted metadata chunks of at most 256 KiB, in the order the signed root lists them, with their key sealed there for the recovery key, device and member key. Chunks are cut by content and equal content under the account's present key is an equal chunk, so a save stores the few that changed; a box can tell which chunks two commits share, and nothing of what is in them. Every metadata holder must pin every referenced chunk, including chunks referenced by embedded original envelopes, before a certificate or acknowledgement is valid. The catalog materializer has a separate 512 MiB decoded operation budget; chunking removes the former 1 MiB inline ceiling without making catalog heap growth unbounded. Embedded history still counts toward the root envelope ceiling. The personal inventory has a 65,536-envelope bound, and an emergency export lists at most 8,388,608 versions. Exceeding those bounds is an explicit capacity/admission error. Catalogs above the decoded operation budget still require a streaming catalog representation; increasing that budget alone is not a scalability fix. These limits are new operational restrictions on the unreleased recovery implementation and must be reported when comparing implementation with the earlier specification.

Resource regression oracles are part of mandatory release validation: unchanged saves and maintenance do no payload I/O, a small edit does not reread unrelated immutable payload, throttled repair does not reconstruct first, simultaneous degraded readers share reconstruction, oversized work is refused before amplified allocation, and authenticated expiry actually releases the last eligible inode. A change backlog past its byte budget rebuilds incremental accounting from the files rather than allowing stale undercounts. Maintenance remains resumable and bounded; local scheduling time never substitutes for independently authenticated expiry evidence.

The [hardware remediation record](../internal/storage-hardware-remediation.md) tracks measured evidence and remaining validation. Physical-drive latency, endurance, thermal behavior and power-cut testing remain empirical results and must not be inferred from functional proofs or synthetic resource tests.
