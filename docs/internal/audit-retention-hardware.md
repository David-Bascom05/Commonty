# Retention hardware/resource audit — 2026-12-12

Scope: current working-tree `core/storage/store/src/{boxes,retention,retention_rpc,retention_lifecycle,time_evidence}.rs`, `core/storage/net/src/bin/commonty-retention.rs`, `core/storage/net/src/bin/retention/{custodian,snapshots}.rs`, and the associated service definitions. Read-only production audit; no production fixes, real ZFS operations, production data access, or claims of device throughput benchmarking. Paths/lines below refer to this working tree. P1 means a serious capacity, availability, or resource-exhaustion defect; P2 means scaling/efficiency debt worth fixing before significant use.

## Change provenance

Compared with repository HEAD, retention.rs, retention_lifecycle.rs, retention_rpc.rs, time_evidence.rs and both root custodian/snapshot modules are new working-tree additions. The canonical leak, repeat-capture amplification, global retention scans, new snapshot costs and time-maintenance costs below belong to that new implementation. Whole-file local get and a range reservation up to 1 GiB already existed in HEAD boxes.rs:261–271; the new authority RPC path exposes/amplifies them and moves memory outside the ordinary service's existing limit. This audit does not attribute preexisting local reads to the new change.

## Reproduced defects

### P1: successful expiry does not free payload storage

`retention.rs:431–472` creates a canonical `.retained-v1/objects/<digest>` hardlink plus per-name retained links and live aliases. `retention_lifecycle.rs:240–258` removes live and retained-name links after authenticated expiry, but never removes the canonical object. Repository search found no canonical-object collector. Snapshot cleanup cannot free an inode still referenced by this live canonical link.

Scratch reproduction with a 262,144-byte payload and valid synthetic, signed Roughtime responses from three independently keyed test authorities:

- Before delete: canonical link count 3.
- At signed time 1,000: pending 1, reclaimed 0.
- At signed time 7,777,002 (full 90-day interval): pending 0, reclaimed 1, no warnings.
- After expiry: live alias absent, canonical object still 262,144 bytes, link count 1.
- Owner report: payload_bytes 0; the orphan payload is now counted as system metadata (system metadata total 311,604 bytes).

Thus churn monotonically consumes payload capacity even after successful reclamation, and user-related storage moves out of that user's charge. This is not merely a retained snapshot legitimately awaiting expiry. Fix direction: authenticated, crash-safe canonical-object garbage collection that accounts for all surviving name/pin references, plus reclamation and attribution tests based on actual remaining links/allocated storage.

### P2: an identical write reads the entire payload six times

`boxes.rs:464–494` calls capture_existing, computes old_digest again, capture, and publish even when bytes are unchanged. Existing canonical and per-name links are each hashed again by `retention.rs:404–472`. A repeated 262,144-byte put produced `/proc/self/io` rchar delta **1,573,027 bytes**, or **6.00 payloads**. This measures bytes returned by read syscalls (mostly page-cache reads in this scratch run), not six physical disk reads. On a cold working set those reads also impose disk/cache pressure; on a warm set they still impose hashing CPU and memory-bandwidth work. Ancestor fsyncs and a temporary hardlink/rename occur as well.

Fix direction: one validated existing-version read/hash, an explicit immutable idempotent fast path, and durable transaction boundaries that avoid repeated ancestor flushes without weakening capture-before-publish.

### P2: every pin lookup reads every recovery pin ledger

`retention.rs:330–347` reads/deserializes every ledger and searches every dependency; invoked by every put (`boxes.rs:476`), delete (`boxes.rs:535`), and candidate version reclamation (`retention_lifecycle.rs:244`). Scratch synthetic ledgers each contain ten unrelated dependencies; lookup of an absent name yielded:

| Ledger count | rchar delta |
| --- | ---: |
| 0 | 127 |
| 100 | 94,717 |
| 1,000 | 947,018 |

Counter-reading overhead is included. These are read-byte counts, not latency measurements. A small unrelated write scales with all retained commitment dependencies. Fix direction: a durable reverse index by name/digest with explicit rebuild/consistency rules; test that unrelated history does not increase hot-path reads.

Reproduction: the one-off fixture used for these measurements was removed on 2026-12-14. Its three probes are covered by regular tests: the canonical leak by `authorized_expiry_reclaims_canonical_only_after_last_name` in `core/storage/store/src/retention_lifecycle.rs`, repeat writes by `identical_put_reads_the_payload_once` in the same file, and pin scans by `core/storage/store/tests/scale_pins.rs` and the pin audit tests in `core/storage/store/src/retention.rs`. All use temporary directories and fake authority keys, with no network traffic or ZFS calls.

## High-impact source-confirmed defects

### P1: read-only or unsuccessful expiry lookups create held ZFS snapshots

Deployed call chain: `retention_rpc.rs:309` → `boxes.rs:656–659` → root `Operation::Expiry`. `custodian.rs:89` shortcuts only an already-root-retired commitment. Otherwise `custodian.rs:92` calls `snapshots::cover` **before** checking whether a retirement proof exists (`:93`). Therefore an ordinary query for a current, unretired commitment creates a held snapshot and then returns no proof. Client recovery/history discovery can make many such queries. This claim is source-confirmed; no real ZFS reproduction was performed.

`Receipt` also creates a fresh snapshot every invocation (`custodian.rs:77–86`); certificate verification obtains its own receipt again (`retention.rs:135`, shared path `:563`). Snapshot creation has no immutable-commit idempotency key or reuse. Each successful cover invokes dataset list, snapshot, holds, normally hold: approximately four ZFS subprocesses (`snapshots.rs:113–137`), plus inventory writes. Repeated queries create repeated metadata and maintenance work even if data is unchanged. Snapshots share blocks, so this is not one whole payload copy per snapshot, but intervening metadata/data changes retain blocks and enlarge future scans.

Fix direction: prove a query has work before snapshot creation, cache/reuse held consistent coverage by immutable transaction, and make retries idempotent. CI should assert that negative lookups and repeated receipt verification do not create additional snapshots.

### P1: global root lock covers network waits and all snapshot maintenance

`snapshots.rs:25–26` takes the custodian lock and then refreshes retirements; it keeps the lock throughout all snapshot scanning, creation, old-snapshot validation, payload accounting and usage publication. `custodian.rs:249–279` calls authenticated time collection for pending obligations. Each collection allows up to ten seconds (`time_evidence.rs:224–283`); this is per obligation, not a pass budget. A large/offline backlog can occupy the lock for minutes/hours. Every receipt/expiry request requires that same lock (`custodian.rs:116`). Client timeouts do not cancel this work. Maintenance is scheduled every fifteen minutes (`os/services/storage/default.nix:543–548`).

Also `custodian.rs:223–244` may collect time while evaluating individual uncommitted versions during old snapshot release. Fix direction: fetch evidence outside the global critical section, validate/recheck state atomically when committing; budget incremental maintenance, and separate unrelated disks/operations where safety allows.

### P1: root request processing scans and rewrites global accounting for every operation

`custodian.rs:116` runs `publish_usage(cfg)` after dispatch, even when dispatch failed. `publish_usage` (`:455–486`) recursively scans every root journal, reads/parses commitment envelopes and time records, rewrites aggregate custody-usage JSON, and fsyncs it. This applies even to identity/protection inquiries. Large histories make small root requests global work while holding the root lock. Fix direction: incremental accounting committed with journal changes, plus independent bounded reconciliation. Failure to publish accounting should not turn otherwise read-only queries into storage mutation storms.

### P1: write admission performs global scans under a serialized admission lock

`retention_rpc.rs:240–255` checks owner charged_usage on each named write. `boxes.rs:699–702` implements that as full retained_usage. `retention_rpc.rs:135–215` enumerates/sorts all versions, builds inode/name maps, recursively walks the entire store, opens/parses metadata ledgers, collects global inode sets and reads snapshot/custody reports. Each namespace then rereads grants. `retention.rs:262–278` may repeat usage when extending capacity grants. Mutation dispatch holds the disk admission mutex around this (`retention_rpc.rs:262–304`). Combined with the pin scan, small writes are proportional to total disk history rather than the write. Traversal also allocates metadata proportional to total retained objects and inodes.

`retention_lifecycle.rs:75–85` similarly enumerates *all* retained versions to find versions of one deleted name, so deleting many names compounds into quadratic work. Fix direction: indexed transactional accounting and per-name version enumeration, with independent integrity reconciliation rather than hot-path whole-store scans.

### P1: accepted frames and full-file responses can exceed safe memory budgets

`retention_rpc.rs:13–14,57–61` permits a 128 MiB incoming body and allocates it immediately from the announced length, before reading or checking operation relevance. Four workers (`:331–350`) allow roughly 512 MiB of incoming payload allocation alone, excluding deserialization, response buffers, scans and caller buffers. Mutation serialization does not prevent these allocations because reading happens first. A slow sender can occupy workers; socket read timeouts are not a total request deadline.

`boxes.rs:497–501` reads an entire object for get, with no stored-size bound. Outgoing server body writes are not capped before allocation; the client rejects bodies above 128 MiB only after the server has read/allocated them (`retention_rpc.rs:77–87,350`). List/versions/usage serialize full inventories without pagination. `boxes.rs:512` reserves the requested range capacity (locally up to 1 GiB, RPC up to 128 MiB), even for a tiny/short file. Fix direction: operation-specific body limits before allocation, total in-flight byte budgets, streaming responses and range capacity based on actual remaining file length; pagination with snapshot semantics.

The ordinary storage service's MemoryMax=25% does not cover these newly separated authorities: retention and root-custodian service definitions (`os/services/storage/default.nix:460–524`) lack equivalent memory controls. Merely setting a kill limit is not a correctness fix: all durable transitions must tolerate process death and admission must backpressure before exhausting the budget.

### P1: each old-snapshot release attempt scrubs the entire retained payload set synchronously

`retention_lifecycle.rs:351–392`, specifically `:383–386`, fully reads/hashes every old retained version and its matching current version. `snapshots.rs:60–73` invokes this separately for each old snapshot under the global root lock. For S old snapshots whose B retained bytes are unchanged, this implies roughly **2 × S × B application read bytes**, before root-journal checks and accounting. Hardlink duplicates under different names are not deduplicated here. These reads protect integrity, but placing a full repeated scrub in the synchronous release path makes cleanup and receipt availability scale with entire payload history. Combined with negative-query snapshot creation this is a particularly severe amplification loop. A 1 TiB dataset and 100 redundant snapshots imply roughly 200 TiB of application reads per cleanup pass by source analysis; physical disk traffic depends on cache and ZFS behavior, and was not measured.

Fix direction: separate bounded integrity scrub evidence from transactional coverage checks, prove immutable-object identity/integrity with a durable index or explicitly budget shared verification across snapshots, and ensure request handling remains responsive. Do not remove the integrity check without an equivalent safety argument. Acceptance: repeated redundant snapshots must not multiply full-payload verification or block unrelated receipt issuance for the entire scrub.

Snapshot holds are indeed released and snapshots destroyed independently (`snapshots.rs:69–73`) when release checks pass. That can free snapshot-only blocks. It cannot free the **live** canonical-object link demonstrated above; the canonical leak and excess snapshot retention are separate storage costs.

## Further scaling and failure-mode gaps

- **P2, snapshot maintenance reads payloads just to obtain sizes:** `snapshots.rs:86–92` loads/hashes entire retained blobs to call `.len()`. This occurs for snapshot-only digests, deduplicated by digest within each root. Use validated stored size/metadata for accounting; run scrub separately with an explicit rate budget.
- **P2, repeated all-history RAM allocation:** `custodian.rs:223–244` loads every commitment including envelope/dependencies into a Vec for each old snapshot, plus full new-version sets. It then searches commitments/dependencies for each missing old version. Cost can grow as old snapshots × versions × history/dependencies; root journal commitments are not compacted here. `retention_lifecycle.rs:189–205` loads all pending task records before processing, and keeps one warning string per failed task.
- **P2, per-obligation time requests throughout the entire 90-day interval:** lifecycle polling (`retention_lifecycle.rs:203–235`) creates a fresh expiry challenge and queries authorities every pass even if an obligation is far from expiry. `commonty-retention.rs:85–92` runs a disk thread, full pass, then sleeps 60 seconds. For M pending tasks this is M independent quorum queries/pass; slow tasks delay all following tasks. `time_evidence.rs:222` mentions backoff, but the caller has no per-obligation exponential backoff or due-time scheduling. Sharing authenticated freshness evidence must preserve nonce binding; introduce safe scheduling/batching deliberately, rather than silently reusing proofs.
- **P2, unbounded metadata history/inode consumption:** per-name directories, canonical objects, retirement state/proofs/tombstones and root commitment journals have no complete lifecycle compaction. Payload deletion alone would not bound these. Flat object/name directories, small atomic journal files and repeated parent fsyncs create metadata/write amplification. Reserve checks are byte-based, not inode/metadata-operation budgets; ENOSPC can also mean inode exhaustion on applicable filesystems.
- **P2, unbounded external command duration/output:** ZFS wrapper (`snapshots.rs:10–13`) uses Command::output without a deadline and retains complete output. A stalled ZFS operation can hold the root lock indefinitely; large listing output is another all-snapshots allocation. Require bounded supervision that fails closed and preserves holds.
- **P2, startup scans:** `boxes.rs:422–430` bootstrap captures every existing live filename and payload; startup requires a full walk/hash and durability work, without resumable bounded migration scheduling.
- **P2, single root request connection:** `custodian.rs:108–120` reads one accepted stream before accepting another; an authorized local service can occupy it for at least the 30-second read timeout, or longer through partial progress. Add total deadlines and bounded concurrency while retaining serialized durable transitions.

## Existing safeguards and historical context

Hardlinks normally share one immutable payload across live/canonical/retained names; this is not three mandatory data copies. Digest reading itself uses a bounded 64 KiB buffer (`retention.rs:392–401`). RPC has a bounded worker count and connection queue (16), and signed-time collection caps outstanding worker threads at 32, bounds packet sizes and ordinarily bounds a collection wait. These limits are helpful but do not bound inventories, total allocated bytes, full pass cost, or the root critical section. Signed-time failures preserve data rather than authorizing unsafe deletion.

Historical commit `c406927a` explicitly reduced unnecessary catalog/health-record flushes: “a save flushes its catalog once, and a box keeps health records and catalog marks without flushing.” Current retention introduces repeated capture/hash/flush and global-accounting work on durable paths. This is a similar resource-amplification risk, not proof the earlier fix itself regressed; volatile record paths should remain separately audited.

Existing crash/retention proofs do not establish hardware efficiency. Needed regression criteria: remaining inode/link storage after expiry, user attribution through full lifecycle, bytes read and fsync counts per idempotent mutation, zero snapshots for negative queries, bounded snapshot creation per immutable transaction, history-independent small-write work, peak concurrent allocation, and progress/receipt latency with large offline maintenance backlogs. Fault tests should cover ENOSPC/inode exhaustion and process termination at durable boundaries. These source-confirmed costs remain unmeasured on real ZFS hardware; no throughput, endurance, or maximum supported dataset size is claimed.

## Implementation remediation and validation (2026-12-12)

The observations above describe the pre-remediation implementation and retain
its original line references. The current worktree changes the following paths:

- Canonical objects are reclaimed after signed expiry and last retained/live
  reference removal. A second retained-name check preserves repaired canonical
  fallback objects; snapshot-only blocks remain a separate ZFS accounting cost.
- Identical publication hashes its captured inode once. Per-name history lookup
  replaces whole-history delete scans. SQLite rollback-journal reverse indexes
  batch dependency updates durably before publishing authoritative ledgers;
  random completion generations detect interrupted publication. Destructive
  negative decisions still independently scan authoritative ledgers.
- Linux accounting watches directories before enumeration, advances in at most
  256-entry/25ms slices, and reports pending instead of exposing partial totals.
  Inotify overflow, unknown watches and watched-directory removal invalidate
  the cache. The process supports at most32 active roots and100,000 indexed
  entries, additionally bounded by min(128MiB, RAM/32, effective cgroup/8).
  Exhaustion is an explicit resource error; active roots are not evicted into
  repeated cold scans. Namespace queries copy only the requested usage row.
- Indexed lexical pagination avoids repeated whole-directory scans. Whole
  retained-history vectors have a16MiB budget with streaming visitor alternatives.
  Local wholeblob reads have an80MiB historical compatibility ceiling; authority
  frames are30MiB and metadata64MiB maximum, checked before unbounded allocation.
  RPC serialization stops at its limit; workers/queues/deadlines are bounded.
- Negative expiry queries do not snapshot. Repeated unchanged receipt queries
  reuse the held immutable view, while checking current capture integrity before
  signing. Receipt coverage resets only its own dependencies. Periodic coverage
  reset examines outstanding absence clocks instead of every retained object.
- Snapshot cleanup handles at most two old views per pass, outside the signing
  lock for payload/source audits, paced at10MiB/s with8MiB burst. Immutable
  replacement verification is shared and checkpointed. Root-private keyed MACs
  bind each verified path/digest to exact dataset/snapshot GUIDs and root ledger
  and capture generations. Untrusted or stale SQLite memo rows are cache misses,
  never deletion authority. Pending maintenance persists the held replacement
  view across interruptions. Final deletion rechecks generation, GUID and hold.
- Destroyed-view checkpoint rows are compacted in bounded transactions (128 rows,
 2048 rows per worker pass). Expired root envelopes are removed after independently
  verified expiry; signed proof/antirollback and dependency obligations remain.
- Time-service calls run outside the root signing lock, three jobs per pass with
  rotating disk priority. Completed inbox evidence is not fetched again. Local
  retry timing only throttles work; it cannot authorize expiry. Periodic retirement
  refresh parses at most16 commitments per disk/pass. ZFS commands have a10s
  deadline and bounded stdout/stderr; killed or failed commands leave holds as
  the authoritative safety state.

Regression evidence before final checkpoint edits:78 store unit tests passed,
including700-file accounting reconciliation, exact inode deduplication, watch
invalidation, paginated inventory, canonical collection and an intentionally
corrupted reverse index that must not authorize deletion. Root checkpoint tests
now exercise persistence/restart, forged MACs, wrong key and changed dataset,
snapshot, ledger and capture identities. Final unit and ZFS VM results are
recorded by the coordinating audit after those runs finish. The VM additionally
asserts no new snapshots after repeated receipt and unsuccessful expiry queries.

### Remaining workload limitations and unmeasured behavior

These bounds are explicit implementation limits, not a claim of arbitrary-scale
performance. A single blocking filesystem syscall may exceed a25ms accounting
slice. Daemon destructive audits now retain an authoritative directory cursor across
eight-ledger/4MiB slices, recheck publication generation, and discard all progress
on restart. One oversized legacy ledger can exceed the4MiB target up to its64MiB
read ceiling; a process-wide audit-reader mutex prevents parallel ledger buffers.
Canonical final-reference audits advance256 name directories per slice; kernel
notification generations detect captures added/removed during traversal and cache
rebuilds invalidate the evidence. The final unlink rechecks generation under the
authority lock. Lifecycle task scheduling reads only its selected directory entries
and reports its pending count explicitly as a lower bound, with reconciliation
pending kept visible. Root snapshot/source-ledger checkpoint extension is tracked
by the network/root-custodian audit owner. Root coverage work can scale with
outstanding absence clocks, and root dependency/proof tombstones persist after
envelope compaction. No HDD latency, peak RSS under mixed maintenance load, or
large-history metadata throughput benchmark has yet established production SLOs.

A missed-capture file with no independently established obligation cannot safely
be assigned an expiry date. Its older held snapshot remains protected indefinitely
and consumes capacity until coverage is repaired. This is an intentional fail-closed
storage-pressure condition, not permission to delete unknown obligations. Recovery
readiness and release gates must not be cleared merely because efficiency unit
tests pass; final VM/runtime evidence and the outstanding workload limitations
must remain visible in the release review.

Latest daemon validation:81 store unit tests passed, including bounded independent
pin-audit resumption, source mutation invalidation, canonical-reference sweep
yielding, and a new repaired alias invalidating the kernel-observed generation.
Hot pin-index misses now advance bounded independent reconciliation and report
WouldBlock until complete rather than scanning all historical ledgers in one
request. Personal schema2 signed metadata chunks must be included in both admission
pins and root-issued receipts; omission is rejected before acknowledgment.

Stale daemon reverse indexes now rebuild into a separate SQLite file in bounded
8-ledger/4MiB slices, then atomically replace the active index only after source
publication generation still matches. Foreground admission reports pending while
this runs; the maintenance worker advances every25ms. Interrupted scratch files
are disposable. Active and scratch DB/journal bytes are attributed to their
namespace owners, and aggregate admission conservatively rounds shared bytes up
relative to individual namespace rounding. The new regression
`stale_reference_index_rebuild_is_bounded_and_atomic` requires partial rebuilds
not to publish a current index and complete rebuilds to restore indexed lookups.

Canonical sweep generations are scoped to the target digest (at most64 active
observer tokens per root). Unrelated publication therefore does not repeatedly
restart collection on a busy disk. Newly discovered or moved matching retained
aliases advance the token; observer replacement, notification overflow or watch
loss invalidates prior evidence. Regression coverage includes unrelated writes,
new detached fallback aliases, moved aliases and deterministic injection of the
kernel QUEUE_OVERFLOW flag through the production notification handler.

For root-owned immutable snapshot audits, PinAudit additionally exports an opaque
checkpoint containing source device/inode, Linux directory cookie, publication
epoch, target-set hash and bounded positive evidence. The root implementation
must authenticate this checkpoint before resume; ordinary daemon audits never
trust unsigned persisted negative evidence. A changed source, target set or
inode rejects resume. Tests resume after exactly eight of seventeen ledgers,
verify all eventual evidence and verify a completed checkpoint needs zero source
reads. Root MAC integration, per-snapshot scope binding and final VM evidence
are owned by the root-custodian audit agent.

Reference-index removal/reassignment deletes the specific zero-weight owner row
inside the existing transaction; it never scans all owners to compact one ledger.
Daemon maintenance releases up to64 unused SQLite pages on the normal60s pass,
with an API maximum256 pages. It does not vacuum on hot writes or every25ms audit
slice. The corresponding regression covers owner replacement/removal and refuses
zero or oversized compaction budgets. These final refinements await the final
consolidated test run recorded by the coordinator.

Protection-upgrade inventory now streams certificates and authoritative local
commitments. It retains at most100,000 verified ciphertext digests rather than
all certificate/envelope payloads. Exceeding that capacity is an error, never
truncated coverage. Each candidate placement proof is verified once; exact prior
coverage uses the same factored namespace/account continuity, sequence, bootstrap
anchor and dependency-requirement predicates as the single-envelope API. Personal
schema2 metadata-holder checks remain part of that placement verification. Upgrade
regressions compare both APIs for valid history, absent ciphertext, replaced
requirements and dropped anchors. Root callers reuse one coverage set across
streamed root commitments.
