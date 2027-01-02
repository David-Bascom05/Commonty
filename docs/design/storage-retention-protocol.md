# Retention time evidence

The retention authority, never an ordinary client, persists the exact accepted
retirement record and fsyncs it before creating an unpredictable challenge.
Three distinct pinned operators must sign bounds for that challenge. The first
accepted evidence is immutable. Its conservative upper bound starts the minimum
90-day interval. A separate fresh protected challenge obtains the current lower
bound before cleanup. Local wall clocks, uptime and client timestamps never
permit expiry. Delayed responses postpone expiry; replay cannot advance it.

The production default requires three operators, tolerates at most one dishonest
operator, and accepts a maximum radius of 300 seconds per response. Overlapping
intervals are required; accepted bounds enclose all responses rather than taking
a majority timestamp. Therefore an honest response bounds both endpoints even
if another accepted signer lies. Independence, honest clock error bounds, secure
randomness, signature security and preserved authority state are explicit trust
assumptions. Time evidence alone never proves that content has no live references
or recovery pins: those barriers are evaluated separately inside the authority.

Each retirement freezes the keys, protocols and thresholds that apply to it.
Configuration changes cannot rewrite old obligations. Online signing keys may
rotate under the pinned root's signed delegation. Losing an old authority's
availability blocks reclamation and reports a warning; it never silently adopts
a weaker policy. Permanent root-key replacement needs a separately reviewed
non-shortening migration, not ordinary configuration replacement.

## Pinned protocol and operators

The defaults in `core/storage/store/src/time_evidence.rs` pin:

| Operator | Address | Exact protocol |
| --- | --- | --- |
| Tanner Ryan | `time.txryan.com:5319` | RFC 10049 version 1 |
| SIDN Labs | `rough.time.nl:5319` | RFC 10049 version 1 |
| STUPI AB | `roughtime.se:2002` | Draft 19, wire version `0x8000000c` |

Keys are compiled explicitly, sourced from the operators' published information
and the [Tanner Ryan ecosystem list](https://github.com/tannerryan/roughtime/blob/master/ecosystem.json),
[SIDN](https://nts.time.nl/) and [STUPI](https://roughtime.se/).
There is no key discovery, protocol negotiation, or fallback to unsigned time.
Draft 19 is explicitly supported because it also binds the entire request packet,
uses Unix seconds and nonzero error bounds, and authenticates delegated signing
keys. This is not support for arbitrary earlier drafts.

[RFC 10049](https://www.rfc-editor.org/rfc/rfc10049.html) and
[draft 19](https://www.ietf.org/archive/id/draft-ietf-ntp-roughtime-19.txt)
have distinct signature context strings. The RFC Appendix B examples carry
capitalized draft signature contexts despite the normative version 1 context
using lowercase `time`. We retain those published examples as negative fixtures
and independently verify their draft-context signatures to expose the mismatch.
We do not weaken version 1 verification to accept them. The
[reference implementation](https://github.com/tannerryan/roughtime/blob/master/protocol/wiregroup.go)
uses the same explicit distinction.

A manual one-off probe (since removed) successfully verified
all three independently pinned operators during implementation. This operational
probe is not a deterministic CI test, availability promise, or cleanup override.
Deterministic tests cover signatures, exact protocol pinning, quorum, conflicts,
nonce replay, restart, delayed anchoring, and the ninety-day boundary. The core
elapsed-time and mandatory-barrier predicates are extracted to Lean and proved.

## Client admission, verification and recovery

A protected save requires an immutable owner-signed envelope containing the
complete file-version catalog and key generations, plus exact encoded-piece
requirements. The envelope references existing encoded payloads. Each isolated
holder signs its durable local pin manifest only after accepting those bytes.
The client verifies a signed admission certificate against the entire envelope
requirements and an owner-pinned authority/place/home assignment. Metadata must
exist in two homes and each encoded group must remain reconstructible after
removing any one home. Region diversity remains a placement preference.
Actual physical home identity is an explicitly trusted owner enrollment fact;
a server or Worker location claim cannot create independent failure domains.

Only new-account initialization starts in best effort. Account recovery/import
and joining without an authoritative policy witness conservatively require
protected admission. Losing client state and reaching only a new, unlatched box
cannot reset a previous guarantee. This can leave an imported one-home account
readable but new writes pending until sufficient protected topology is restored.
The client and authorities persist protection latches. Capacity preflights request
real namespace grants; the authority rechecks actual charged bytes and all grants
atomically at write admission. Retained versions and recovery metadata count.

Best-effort admission requires a fresh receipt for the exact commit from most of
the pinned bootstrap authorities: three boxes as soon as the account has three,
one until then. They persist outside mutable placement catalogs and accompany
signed recovery envelopes. With most of them out of reach a save stays pending;
absence of a remote protection flag is never proof that bootstrap is still
allowed. Before protected admission, most of them permanently latch, each
holding the commit that protects, and sign a namespace-bound policy witness.
Any two majorities share a box, so a stale creator cannot start best effort
again through new holders after another device established protection.
Protected envelopes or their final certificates carry the witnesses, so losing
an original anchor home does not weaken the policy or need that home again.

The set changes while the account is at best effort: to three when there are
three boxes, and for a box that has not answered a device for a day, so a box
lost for good stops neither saves nor the later protection. Each set has a
number. Until a save stood under a new set, every commit also needs most of
each set it may replace, whose members refuse a commit that does not name
theirs; a box never takes an older set, or another of the same number. Two
devices that change it at once therefore cannot both win, and the next commit
replaces both sets. Of an account with one or two boxes the one witness can be
lost for good: then saves go up and read back, without a certificate.

The transition first prepares placement certificates for every retained
obligation and the current save. A preparation has `upgrade: true` and cannot
acknowledge a protected save or start retirement. Each bootstrap custodian checks
its own durable receipt inventory, independently of the daemon's object listing.
Every unexpired obligation must either have its own home-safe placement
certificate or be covered by a prepared envelope containing its exact original
signed bytes and identical encoded dependency groups. A signed claim that newer
plaintext is equivalent is insufficient. Coverage also preserves the original
bootstrap anchors, or a later set of them. A missing historical listing therefore blocks the
transition rather than discarding the custodian's obligation.

Only after this complete inventory check does an anchor permanently latch and
sign its witness. Final certificates over the same envelope bytes carry these
witnesses with `upgrade: false`; the client requires their durable distribution
before acknowledging protection. A restart after preparation or a partial latch
resumes this protocol without returning to best effort. Original retained piece
encodings are preserved during migration; additional placements may duplicate
piece indices across homes when necessary, with every copy charged. This avoids
trusting an opaque re-encoding as proof of retained ciphertext coverage.

Bootstrap cannot recover unknown history already destroyed by its sole malicious
home. It remains explicitly best effort until the complete inventory can be
protected. Independent client journals preserve acknowledged personal envelopes,
and the root custodian inventory prevents an ordinary daemon from hiding them.

The local acknowledgement covers the file catalog, account chain, key ring and
auxiliary shared-key archives. Adding a key archive invalidates the previous
acknowledgement until the new complete recovery state has durable admission.
Every revalidation first persists pending status. A failure cannot reuse an old
acknowledgement merely because the live catalog is unchanged: retained-only
history must also remain protected. The established policy stays latched.

An unlocked device runs daily authenticated ciphertext checks, weekly rotating
real-version plaintext restores (up to sixteen distinct versions per run), and a
weekly generated encryption/erasure/write/read probe. The generated protected
probe reconstructs with each home omitted in turn. Probes use ordinary charged
storage and retention rules. Failed or empty samples never refresh the last
successful verification. Status warns after twice the schedule interval. These
local timestamps affect diagnostics only, never deletion authorization.

Emergency recovery accepts recovery credentials and read-only disk copies,
without starting a Client or contacting account/network services. It recovers
historical keys, validates immutable catalogs and piece bytes, reconstructs and
decrypts every retained version into a new private destination. Alternate valid
placements for the same version are tried when an earlier encoding is missing.
Source files are never rewritten. A supplied `--time-policy` is an explicit local
trust choice; policies supplied by disks are never automatically trusted.

A protected local recovery journal may discard an expired obligation only after
receiving matching signed expiry proofs from at least two independently pinned homes.
Each proof must authenticate the exact predecessor, signed successor admission
certificate, frozen trusted time policy, post-retirement challenge and complete
ninety-day interval. A single box's signed assertion or clock is insufficient.
Absent this quorum the obligation stays pending rather than silently disappearing.


## Physical reclamation and independent snapshots

The retention daemon owns the store under a separate operating-system UID.
Storage, mail and Git writers reach it through a Unix socket; their service
accounts cannot open the retained payloads directly. Replacement publishes the
new alias durably before retiring the previous digest. Deletion records intent;
recovery pins continue to keep payloads readable. Republishing identical bytes
cancels their old deletion intent, so a later deletion starts a fresh interval.
A signed, admitted successor starts retirement of its named predecessor commits.
Before releasing their pins, the authority durably records retirement tombstones
that prevent replay from reviving an already-expired commitment.

With a commit goes what it alone had a use for: its certificates, which prove
nothing without it, and the chunks of lists that no other commit and no
certificate names. No device deletes these, so the authority does as it releases
the commit's pins, and each is held for an interval of its own. A shared space's
stay.

Network time collection happens outside the store lock. Before unlinking, the
authority reacquires that lock and rechecks the exact journal identity, live
references, all recovery pins and authenticated elapsed time. A concurrent write,
changed pin ledger, missing evidence or failed journal read holds the data.
Storage pressure cannot bypass these checks. Logical deletion can therefore
leave charged bytes for at least ninety days, and longer when evidence or
replacement placement is unavailable.

Repair of a corrupt live alias first verifies its independently pinned archive
and atomically restores the alias from those bytes. A corrupt archive blocks
destructive repair. Deleting a valid pinned duplicate leaves it retained, and
repair reports a removal only when the live alias was actually removed.

A root-owned custodian owns durable-receipt signing keys. Before issuing a
receipt it creates and holds a ZFS snapshot, verifies the exact committed bytes
and dependencies in that snapshot, and persists its own reference ledger.
A later receipt for the same commitment with an unchanged pin ledger may reuse
that held snapshot instead of creating another. It still verifies the committed
bytes and every dependency in the held view, and checks the current capture
before signing. A changed ledger, such as an extended dependency list, needs a
new snapshot. Queries that cannot produce a proof, such as an expiry lookup for
an unretired commitment, create no snapshot.
The retention daemon cannot issue a durable receipt by skipping this barrier.
Root also preserves the protection latch and shared-key continuity independently
of daemon metadata.

Releasing an older snapshot requires byte-for-byte coverage of each retained
object in a new held snapshot, or valid expiry evidence and the absence of live
references and pins. Root maintains its own signed-time acceptance journal for
retiring receipt obligations. Root independently validates each pending signed
successor transition against its original admitted envelope, then starts its own
post-acceptance challenge. The two ninety-day intervals normally run in parallel;
missed observations or unavailable signed-time services can extend retention.
Final release requires completion of both intervals. Ninety days is a minimum,
not a deadline or a promise of immediately reusable capacity. The latest commitment has no successor and
cannot expire through this path. Daemon-owned clock journals alone never
release independent root snapshot obligations. It also checks live objects omitted by the capture index: a missed
capture callback cannot be hidden by that index. Snapshot age alone never
permits release. The manager journals its registered PieceStore roots and
adopts interrupted snapshot operations conservatively. Unrelated filesystem
logs outside those registered stores are not user recovery commitments.

Capacity checks include actual filesystem free space and snapshot occupancy,
retained object versions, parity, keys, catalogs, journals and reservations.
Root custodian journal bytes are attributed to the same namespace as separate
`custody_metadata_bytes`; they never inflate another disk's physical capacity
budget. Root custody loss cannot silently initialize a replacement identity or
empty obligation ledger.
Shared hardlinks are counted once. Unique snapshot-only payloads are charged to
the corresponding namespace; filesystem block overhead that cannot be assigned
exactly remains in the system reserve. Exact attribution of shared data across
multiple users remains the separate allocation-policy work already deferred in
the storage design.


### Bootstrap and anonymous namespace continuity

A namespace which has never established protection may admit an explicitly
`protected=false` certificate with one metadata home and at least the encoded
reconstruction threshold of durably pinned pieces. Its successor can begin the
same authority-owned ninety-day interval. A client accepts one authority's expiry
proof only while it has no established latch and the old envelope, successor and
certificate are all explicitly best effort. Once latched, authorities reject
best-effort certificates and clients require the protected two-home expiry quorum.
A missing or invalid witness never means immediate expiry.

Shared MLS namespaces use pseudonymous recovery keys derived from their exporter
secrets, opaque piece names and encrypted manifest payloads. They do not fabricate
personal Accounts or disclose member identities to holders. The retention
authority issues a fresh challenge and verifies a separately issued write ticket
bound to its own public key; this is distinct from the ordinary network server's
write ticket. Users signing pins are configured independently of that server.
A names-service signature alone cannot rotate an admitted namespace's signer:
the new envelope must also carry an exact-payload continuity signature from the
previously pinned MLS-derived namespace key. Honest epoch changes retain the prior
exporter keys and can authorize this transition; a malicious names service cannot.

Daily ciphertext verification and weekly real-version plus synthetic verification
are the chosen implementation defaults for the formerly unspecified schedule.
They run when an authorized unlocked device synchronizes, with overdue warnings
after twice the interval. They are not wall-clock retention authorization.
A daily check reads at most 256 MB and the next goes on from there by name, so
what is saved meanwhile is met in its turn and no device reads a large library
each day. A piece no box has any more is no fault while the others still make
the whole: boxes make it again. A plaintext sample draws from the newest save and up to 32 older ones
in turn.

A box reads what is new to a commit. What one of the commits before it pins was
read when that one was admitted and cannot have gone since; for it the box
checks only that the retained copy is there. Rot is found by the scrubs.

Saves made before an account was protected come under the protection after the
newest one, a flush's time a sync. A device keeps which are done over a
restart, with the boxes they were brought under: they are gone through again
when one of those boxes has not answered for a day, or has moved.

Bootstrap permission is positively witnessed, rather than inferred from absent
remote latches. A new namespace pins its first durable authority before admitting
best-effort data. Every best-effort certificate needs an exact-commit receipt from
most of its bootstrap anchors. Upgrading first latches most of those and records
their signed permanent namespace-latch witnesses in recovery metadata. Later
protected commits reuse the witnesses, so losing an original anchor does not
prevent protected operation. A partitioned stale creator cannot obtain a new
best-effort receipt from a latched anchor; a router substituting a fresh authority
cannot supply the pinned anchor's signature. Imported namespaces default to
protected-or-pending until authoritative policy history is recovered.

The existing fleet-public exception remains unchanged: storage.md's public data
section covers only data shipped by the service, never data written by a member.
Personal and shared member files are covered by recovery commitments; the public
fleet pipeline is not an alternative admission path for member data.

Protection upgrades use two certificate stages over the same immutable metadata
commitment. An `upgrade` certificate proves current encoded-piece and metadata
placement, but is never a protected acknowledgement. Before signing a permanent
latch witness, each of those bootstrap authorities checks its own durable inventory: every
unexpired commitment must have protected placement evidence, or its exact original
signed envelope must be embedded in a candidate with every original encoded-piece
group protected. The client-provided listing is not authoritative. This prevents
a holder from hiding an older version during the upgrade. The final certificate
carries latch witnesses and is the only certificate accepted as final protection.
An interrupted upgrade reuses staged commitments and can continue after one
anchor has already latched; it never requires a false-mode write to that anchor.

Unlocked shared maintenance enumerates accessible namespaces and remembered signed
heads, repairs retained commitments even without a new file write, and reports
shared protection separately from personal storage. Authorized writers also run
weekly rotating real-version plaintext checks and synthetic recovery with each
home omitted. The real check includes retained and deleted versions, keeps
plaintext transient, and does not count an empty sample as success. Failures keep
the prior success timestamps and report pending verification. Namespace operations
without writer authority remain pending writer verification rather than claiming
an unperformed upgrade.


### The home assignment: one per account, and what may change in it

The assignment is the account's, not a device's. A holder keeps the newest one
it admitted and serves it beside the recovery metadata; a device takes up the
newest the boxes hold before it makes another, numbered one above it. A holder
refuses a lower number, and a different assignment under a number it has. Two
devices that make one at once are therefore both refused somewhere at worst,
and the next commit of either goes one above both.

Devices may see different homes for a while, or other names for the same. A
device signs a new assignment only where the one that stands does not serve:
another set of boxes, another account chain or, where protection counts homes,
other boxes together. So two of them settle on one and do not sign over each
other at every commit. Of an assignment a removed device signed only the number
counts, for a holder that took it goes no lower; its boxes and homes do not. A
number more than 2^32 above the newest is refused by holders and passed over by
devices: no device can leave the others none to use.

What a later assignment may change:

- A box's authority key never moves to another place once a protected save
  counted it, and a device under protection refuses another key at its place.
- Region, and the name of a home, may change.
- Boxes may newly share a home. Counting less independence is always safe.
- Boxes that shared a home in a final protected certificate share one in every
  later one. No statement, pin or device splits them: this is what keeps a box
  from lying itself into a home of its own after something was promised on it.
  A holder keeps this in `assignments/<owner>/together`. The file `bindings`
  before it was written only when a certificate was admitted, which no release
  does, and is not read.
- Before the first final protected certificate nothing was promised, and the
  assignment follows the homes as they are now learned, splits included.

A client keeps to the same rule when it places pieces: boxes a protected
assignment holds together are one home to it, whatever is observed since. The
cost: a box that moves out of a house after protection still counts with that
house. It loses redundancy, never safety. Saying that it moved is not built.

Homes are learned after the first saves as the normal case: a new fleet is
used before its boxes have seen each other. A box signs what it sees as soon
as it sees something new and then hourly, and asks once more at an address it
has just learned, so that the box there sees it.

Every device of the account commits, and not only its own saves. After a
commit that left everything protected a device puts
`index/covered.<device>.<hash>` on the boxes, the hash keyed from the account's
index key over the versions it covered. A device that syncs and finds no mark
for what it now holds commits it (hourly while that fails). Two that see it at
once both commit, which is harmless, and the mark ends it. A box can neither
read the mark nor make one up; hiding one costs a commit more.

### Chunked personal recovery metadata

Schema-1 roots remain readable. Schema-2 personal roots sign an ordered list of
metadata ciphertext digests and exact lengths. Each object contains at most
256 KiB plaintext plus the AEAD nonce/tag; associated data binds its ordinal.
A fresh random payload key is sealed separately for recovery, device and member
access. The root body and its signature bind the list and those sealed keys.

Publication writes and verifies chunks before admitting the root. Every root
receipt must pin every metadata chunk, including dependencies of embedded
original roots; certificate verification independently rejects an omitted chunk.
Protected root receipts span at least two owner-pinned homes. Metadata bytes are
ordinary charged immutable objects and share the root's retention obligations.
An interrupted preparation is never an acknowledgement. Resolvers verify exact
size, ciphertext digest and AEAD before decoding; missing chunks fail recovery.
The current compatibility Snapshot materializer has a 32 MiB decoded budget.
A future streaming catalog representation is required above that supported
operation size; this implementation does not claim arbitrary-size catalogs.

### Chunked requirement, placement and pin lists

The same mechanism carries the lists that grow with the number of bundles.
When an envelope's encoded-piece requirements, a certificate's placement
groups or a receipt's pin list exceed 1 MiB, the signed object holds an
ordered index of content-addressed plaintext chunks (at most 256 KiB each,
stored under `recovery/metadata/`) and the item count instead of the list.
Requirements and groups are in strictly increasing bundle order; pins in name
order. A receipt still signs the manifest hash of its complete sorted pin
list. Its chunks are a deterministic packing, so the committing client
recreates them from the pins it sent, checks the authority's index and stores
them beside the certificate on every metadata home. Requirement chunks are
pinned with the envelope; certificates name the envelope's own list.

Verifiers stream groups and requirements in lockstep and merge each receipt's
pins alongside, checking every chunk's length and digest, the count, the order
and the pin manifest. Memory is one chunk per list. A missing, altered or
reordered chunk fails verification; it never shortens a list. Inline lists
remain valid, and envelopes and certificates without these fields read as
before.

A commit's own pin list travels the same way. Past the inline limit the
client stores the sorted, namespace-relative pins as chunks under
`recovery/metadata/` (charged like any write) and sends a commit request
carrying only their index; the box and the authority read the chunks back,
checking each chunk, the count and strict order, and every name against the
rules an inline list obeys. The packing is the receipt's, so the receipt's
chunks are the objects the client already stored. No request, frame or
reader holds more than one chunk of the list. The authority merges it into
its pin ledger as sorted pages, one page per tree level resident, and signs
the receipt from the ledger in two streaming passes. The root custodian
records the commitment from the snapshot's ledger, not the receipt, so a
chunked receipt's pins are held there too (see storage.md, "Authoritative
state and caches").

Shared envelopes and certificates chunk their long lists alike: an
envelope's requirement groups, a certificate's placements (its requirements
name the envelope's own list) and each receipt's pins. The client stores the
chunks in the namespace (only content-addressed chunk names are writable
there) on every holder beside the metadata that names them. A chunked list
that has not been read answers an error, never an empty list, so no coverage
or placement check passes vacuously. Shared verification reads the lists
whole into memory; old inline envelopes and certificates read as before.
