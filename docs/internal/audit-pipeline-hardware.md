# Storage pipeline and shared-content hardware audit

Audit date: 2026-12-12. Read-only review of the current working tree, including uncommitted retention implementation. No production changes. Scope: upload/direct/pipeline/piece/erasure, legacy repair/cache reads, MLS shared recovery, app shared integration and verification scheduling. Other audit reports cover personal recovery, box retention, transport and OS. Severity is operational impact, not a claim of exploitable vulnerability. Source line references describe this working tree.

## Findings

### High: unchanged shared maintenance rereads and rewrites protected content

`core/accounts/keys/src/content_recovery.rs:78-95` obtains every chunk's three pieces, calls `erasure::restore`, then reserves and PUTs every piece to selected homes. `admit_recovery_snapshot` calls this at line 98 **before** its existing healthy-envelope return at 111-115. `commit_recovery_manifest` invokes admission for legacy manifests (294-308) and the current manifest (329-330). This does not limit work to missing/corrupt placements. Every shared maintenance pass calls `maintain_recovery` (`app/tauri/src/shared.rs:524`); the weekly condition only covers verification, not maintenance. Device sync calls shared maintenance at `device.rs:617`.

Measured with three retaining MemStores, three homes, one incompressible 1 MiB file, no edits after initial successful commit: each of two subsequent `maintain_recovery()` calls performed **204 reads returning 23,806,907 bytes (~22.7 times plaintext size)**. This measures service-returned bytes, not physical SSD reads or wall-clock network performance. Unconditional PUTs are source-confirmed; this probe does not count writes. Backend dedup may reduce physical writes but cannot eliminate request/validation overhead. At namespace scale this is recurring full-content work rather than bounded incremental maintenance.

Proposal: check verified existing placements/certificates before repair; retain a durable dirty/missing queue; only fetch k valid pieces when reconstruction is actually necessary; apply explicit byte/time/concurrency budgets to repair and verification.

### High: legacy repair's rate limiter does not limit reconstruction reads/CPU

`core/storage/store/src/repair.rs:762` calls `gather` before per-task throttle admission at 780 and lease acquisition at 785. `gather:920-939` reads k full pieces and reconstructs the stripe; `piece::make` at 765 also runs before admission. Thus a throttled or lease-losing worker can repeatedly read/decode the entire stripe without repairing anything. Separate full scrub/header traffic is also outside this repair token bucket.

Measured: one missing piece in a 2+1 stripe, 1 MiB pieces, 1 byte/s throttle with 60-byte burst, full-check scheduling window empty. Each of two calls at the same time read **2,101,525 bytes**, reported **0 rebuilt, 1 throttled**. No scrub was due. This is real byte accounting through the in-memory PieceStore, not disk throughput. More missing stripes multiply this unpaid work each maintenance round.

Proposal: claim and budget work before fetching/reconstructing; retain queued jobs without redoing paid reads; explicitly account separately for bounded scrub, metadata and repair traffic.

### High: shared operations hold the app mutex across remote recovery work

`app/tauri/src/shared.rs:45` wraps its entire shared session in `with_client_mut`; `account.rs:1016-1021` retains a `MutexGuard` supplied by `device.rs:753`. That session includes remote access/key restoration, content preparation and archive publishing. `shared.rs:105-107` calls `save_archive` for an authorized writer even when the operation is a read; `save_archive:228` always calls personal `commit_recovery`, even when the archive is unchanged. This occurs before the requested callback at 125. Heads and keyring state are also written repeatedly (79-82,103-104,127).

Consequences: listing/reading shared content can initiate personal retention work, remote timeouts and durable writes while holding the main app state mutex. Latency and lock duration scale with both personal retained history and the shared namespace. This is source-confirmed; no UI timing measurement was made.

Proposal: skip unchanged archive commits, isolate read sessions from background maintenance, take bounded immutable state under the lock and perform network work outside it, then validate/apply results under a short lock.

### High: retained-history scans and certificate checks scale poorly

`content_recovery.rs:259-265` lists/fetches all commit copies then expands retained envelopes. `known_values` at 287 clones their raw bytes and parsed envelopes. Certificate checks at 180-197 repeatedly list/fetch/verify the entire certificate collection for a single envelope. The history loop at 309-314 invokes those checks repeatedly, including nested predecessor searches. Consequently this contains quadratic metadata work as history/certificates grow, plus repeated full piece verification in `recovery_placement_current:223-241`. Exact overall complexity depends on deduplication and retained graph shape; it is not a constant-cost maintenance pass.

`verify_recovery_sample:17-46` also fetches all commit copies, decrypts all retained manifests, and materializes a tuple for every file in every version before choosing **one** sample. Arc avoids copying each manifest per tuple, but all distinct manifests remain live. There is no byte/entry cap or persistent cursor for this enumeration.

Proposal: index certificates by envelope identity, cache verified facts within a pass, deduplicate before fetching, incrementally walk paginated history, and select samples with a streaming/resumable bounded-memory algorithm.

### Medium: degraded parallel reads can reconstruct/cache the same bundle repeatedly

`client.rs:2915-2927` allocates the whole requested file and reads all chunks using Rayon. On a missing data piece, each chunk's `read_sealed:3065-3073` independently refreshes the stripe, fetches/reconstructs the entire bundle and atomically caches it. There is no visible per-bundle single-flight coordination. Concurrent chunks in the same uncached degraded bundle can all reach this branch before any cache fill completes, producing duplicate network reads, decode allocations and cache writes/fsyncs. This is a source-based concurrency risk, not a measured frequency.

Proposal: share one in-flight reconstruction per bundle and bound simultaneous reconstruction memory. Whole-file `get` remains inherently proportional to file size; use the existing reader/range API in large-file callers.

### Medium: shared range reads fetch/decrypt whole chunks, including unnecessary parity

`core/accounts/keys/src/content.rs:743-756` retrieves all three piece hashes even when the first two are valid. `SharedFile::read_range:774-780` decrypts each overlapping whole chunk and discards bytes outside the requested range. It retains no decrypted-chunk cache between calls. Repeated small reads/seeks in one chunk therefore reread roughly 1.5 times that chunk's sealed size on every call, plus plaintext/decode allocations. This also affects recovery sampling. Full authenticated chunk decryption may be needed by the encryption format; downloading parity on healthy reads is not.

Proposal: stop after k usable pieces, and introduce a small bounded decrypted-chunk cache for range streams or a sequential reader where appropriate. Measure actual media request patterns before changing encryption framing.

### Medium: target bundle size is not an enforced memory bound

`direct.rs:75-112` prepares the complete caller slice and appends all prepared chunks before testing the 16 MiB target. A 64 MiB incompressible call can therefore create an approximately 64 MiB bundle; larger caller slices have no explicit limit here. `pipeline.rs:16` and `client.rs:2560` use a fixed 64 MiB segment buffer; preparation collects all sealed results with parallel compression/encryption.

`pipeline.rs:101-113` holds both all raw erasure pieces and all framed piece copies. For a 2+1 bundle of B bytes, caller source B plus raw pieces ~1.5B plus framed copies ~1.5B yields approximately **4B live payload** near completion, excluding caller copies, codec workspace and allocation slack. `erasure.rs:29-43,67` likewise clones data during restore and regenerates/clones parity even in cases where only data is required. `upload.rs:364` and `client.rs:3607-3609` read entire cache files; the latter then copies the desired prefix.

Proposal: flush at chunk boundaries while enforcing a maximum bundle size; use a shared memory budget for active jobs independent of CPU count; frame pieces without duplicate full-size buffers and use data-only reconstruction for reads. Bound cache reads to signed expected lengths.

### Medium: failed verification retries expensive work on every sync

`recovery_client.rs:749-762` uses only last successful verification to decide whether ciphertext, real-file and synthetic checks are due. Failure leaves the success timestamp old, so subsequent syncs repeat the work; persisted checked-at timestamps do not gate retries. Shared checks use the same last-success-only pattern at `shared.rs:525-534`. There is no failure backoff or byte/time budget here. This can turn an unavailable/broken storage condition into repeated reads and CPU load; shared work also falls under the mutex finding above.

Proposal: preserve unhealthy reporting immediately, but schedule bounded, jittered/backoff retries separately from the success/freshness guarantee. A delayed retry must not make unhealthy storage appear healthy.

### Medium: retention can prolong redundant legacy cleanup verification

`repair.rs:818-847` verifies the replacement and other surviving pieces before attempting removal of a moved old piece. If retention refuses deletion and the alias still exists, cleanup remains pending and a later round can repeat full proof reads. This is particularly costly across the 90-day retention interval. Source-based risk; not separately measured.

Proposal: represent safely moved-but-retained pieces explicitly, with a next eligible cleanup time and bounded revalidation, rather than treating each round as a fresh migration attempt.

## Positive properties and limits of existing evidence

Normal personal cached reads use offset reads into a sealed-chunk buffer (`client.rs:2955-2963`); healthy remote reads attempt verified range reads before full reconstruction. `fetch_bundle:3285-3305` stops after k valid pieces. Legacy repair generally processes one stripe at a time and `gather` stops at k. Piece framing uses 64 KiB verification blocks (`piece.rs:10`), enabling bounded range validation. These properties should be preserved.

The historical memory regression test introduced by commit `f5daffee` (`core/storage/store/tests/repair_memory.rs`) checks 1,024 legacy stripes at **256 KiB per piece**, with unlimited repair throttle and a 64 MiB incremental heap bound. Its remote wrapper does not enable the new retention capability. It does **not** cover shared/personal recovery history, default larger bundles, client whole-file reads, degraded parallel cache fills, nor time/IO budgets. The test commit added coverage, not a general resource-budget implementation. Existing speed microbenchmarks and warm-page-cache read rates do not establish cold-disk, WAN, low-memory or sustained SSD-write behavior.

No physical disks were stressed; no SMART/endurance, cold-cache, phone RSS, real WAN latency, fsync distribution or thermal measurements were performed. CPU-bound Rayon parallelism is not a storage/memory admission budget.

## Reproducing the two safe probes

Sources are preserved under `docs/internal/hardware-audit-probes/`. They use synthetic temporary state and MemStores. They are kept outside the normal test tree because the shared probe includes the existing keys integration fixture and would otherwise duplicate its suite. Run serially from the repository root, using unused destination names:

```sh
cp docs/internal/hardware-audit-probes/repair-throttle.rs core/storage/store/tests/hardware_audit_pipeline.rs
cargo test -p commonty-storage --test hardware_audit_pipeline -- --nocapture
rm core/storage/store/tests/hardware_audit_pipeline.rs
cp docs/internal/hardware-audit-probes/shared-maintenance.rs core/accounts/keys/tests/hardware_audit_pipeline.rs
cargo test -p commonty-accounts-keys --test hardware_audit_pipeline audit_shared_unchanged_reads -- --nocapture
rm core/accounts/keys/tests/hardware_audit_pipeline.rs
```

Both completed successfully in this audit. These are diagnostic measurements, not yet the CI resource contracts needed to prevent regressions.

## Implementation follow-up (2026-12-12)

The audit observations above describe the pre-fix tree. Implemented changes:

- Legacy repair now obtains budget and lease before reading or reconstructing full pieces. The original probe became the `repair_budget` regression: the same refused task now reads **3,221 metadata/header bytes**, down from **2,101,525 bytes**, on both rounds. Network repair additionally supplies bounded resumable scan batches (see network audit).
- Shared admission checks existing healthy commitments before repairing. Certificate lookup is indexed per pass; verified piece locations and envelope results are reused within that pass. Repair writes only missing/corrupt target pieces and stops gathering at k. Reconstruction has a configurable default 64 MiB transaction budget; completed durable pieces survive a deferred pass.
- Exact prior shared admission has a process-local cache bounded by 256 entries and 4 MiB of witness data, with a 24-hour monotonic maximum. Its identity includes the namespace, current key identity and signer, complete manifest, authenticated bindings and challenged-head fields. It requires all configured bindings and at least three live capable homes. A cache hit reuses prior custody admission; it is explicitly **not a new integrity measurement**. `scrub_recovery` bypasses the cache and failures invalidate that entry. The app schedules a daily bounded placement-scrub cycle independently of cached maintenance.
- The 1 MiB shared regression measures about **0.46 MiB** for a full placement pass and **zero payload/metadata GET bytes** for an exact cached no-op, versus **23.8 MiB per pass** before. Range reads fetch only k pieces and retain one authenticated plaintext chunk per open stream. Tests verify repeated small reads cause no additional reads, explicit scrubs bypass admission cache, a zero repair budget defers corruption repair, a later pass resumes, and an authority replacement invalidates the memo.
- Shared sessions borrow the client using the existing panic-safe `with_client_lent` guard, releasing the app state mutex during remote work. Read sessions do not publish archives or trigger personal recovery admission. Unchanged heads/owner metadata and unchanged decrypted keyrings avoid repeated durable rewrites. Failed shared maintenance/verification retains unhealthy reporting and uses exponential retry delay capped at one hour; time rollback cannot defer it indefinitely.
- Shared verification selects and retains one decrypted manifest rather than retaining every manifest/file tuple. History/certificate enumeration uses authenticated paged inventory responses plus remembered roots and signed predecessor traversal, with explicit bounded metadata admission. Personal recovery snapshots feeding standalone shared export are visited one at a time; only deduplicated exporter keys remain. Shared export selects the first verified piece copy and stops at k.
- `direct_add_part` consumes at most 4 MiB and returns `(consumed, upload)`; callers can stream arbitrary total file sizes. The photo importer uses this API. The legacy single-job `direct_add` rejects input parts above 4 MiB before mutation. The upload tests cover streaming and this refusal. Piece framing consumes and grows the shard allocation with exact reservation rather than retaining an additional full framed copy. Full erasure restore no longer clones all data merely to append parity.
- Erasure work checks a **128 MiB encoded payload budget** before allocation. This accommodates historical 64 MiB 2+1 bundles while refusing extreme parity amplification such as 1+254 over 16 MiB. Full stripe validation requires canonical padding. Tests exercise both high-parity and fraudulent-padding cases. This bounds one job's encoded payload, not total process RSS or codec workspace.

Resource limits and compatibility must remain explicit in the design/release review: shared signed envelopes/certificates are capped at **8 MiB serialized**, counting JSON byte-array expansion with a bounded writer; the earlier parser accepted up to 64 MiB. Shared history and certificate payloads now spool to private temporary disk storage; only names, paths and compact counters stay in their **16 MiB indexes**. This removes the former 16 MiB aggregate ciphertext ceiling. Standalone shared export uses the same spool and reports refusal if the compact index exceeds its supported capacity; it never silently omits old versions. A regression walks more than 16 MiB of envelope payload with a sub-16-KiB index. The new direct compatibility input-part limit and erasure working-set ceiling also explicitly refuse oversized individual operations; streaming total file size remains unrestricted.

Validation at this checkpoint: all eight upload integration tests and the legacy throttle regression passed; six shared integration tests passed, including original home-loss, stale-creator and omitted-history cases plus the resource regression. Further full-tree validation is coordinated in the main audit record. Plain host `cargo check -p commonty-app --lib` was blocked by missing GTK pkg-config dependencies; the app check subsequently passed in the repository's Nix library environment (including the session mutex changes).

### Bounded verification and remembered history

Shared physical verification now resumes from device-authenticated inventory/topology-bound checkpoints, including within a piece group; it reserves object/proof byte limits before reads. The app rotates one namespace per 60-second maintenance turn, with a 16 MiB repair budget plus 16 MiB physical and 16 MiB plaintext verification budgets. Plaintext verification also limits each pass to 32 chunks and 256 object requests; a file is successful only after every chunk and its exact total plaintext size have passed. Large files continue rather than being skipped. Deleted versions embedded in signed wrappers remain eligible. Pending passes resume after 60 seconds; failures back off, and the displayed last success advances only after the entire cycle, using its start time. Ciphertext corruption invalidates admission reuse and invokes budgeted repair. History/certificate cold discovery remains linear within explicit compact-index and spool limits; signed pagination authenticates responses but does not prove inventory completeness.

A device-signed durable frontier now remembers acknowledged shared roots. Cold admission unions that frontier with listed roots and walks signed predecessor links, including embedded envelopes. A missing known root or predecessor is unhealthy unless independent expiry evidence verifies. Verification includes learned roots even if a holder omits their names, and can fetch embedded metadata through its parent. The app writes the checkpoint atomically and includes it as a per-device personal recovery auxiliary before returning successful writes. This does not certify unknown disconnected forks that no client has ever learned: an untrusted server's bare List cannot prove such completeness. Losing every independent copy of the device checkpoint also loses this local anti-omission evidence; the backed-up checkpoint is part of recovery data.

The UI state mutex is released during shared remote operations; the single borrowed client is still busy until that bounded operation finishes. This is not unrestricted parallel mutation of client state. No physical-device endurance or cold-disk latency claim is inferred from synthetic tests.

Auxiliary archive collection also has a pre-read aggregate raw/name budget of `MAX_ENVELOPE/8`, bounded file reads after metadata inspection, paged remote discovery, and bounded serialized-JSON admission before durable writes. A new synthetic regression uses a sparse 1 GiB local file to prove refusal before reading it and a remote oversized archive to check the actual read ceiling. An initially unreachable holder is skipped to preserve home-loss availability; mid-pagination failure or an unreadable advertised new archive is an error. Shared checkpoint recovery unions device-authenticated surviving flat `.roots` backups when its local checkpoint is absent. All copies being rolled back together remains outside what that unauthoritative inventory can prove.

Final targeted storage validation: `auxiliary_budget` (1), `repair_budget` (3), and `upload` (8) all pass. Additional shared history hardening removes the eager heap copy of every historical certificate's placements; only indexed spool paths and the current bounded pass's physical facts remain. Every shared metadata fetch uses a capped range request before parsing. Offline shared export also reads remembered roots from authenticated personal auxiliary snapshots and follows nonembedded signed predecessors; missing remembered metadata is an error, not a successful partial export.

The app's durable namespace scheduler prevents namespace count multiplying payload work in one turn. It records per-cycle results, reports unchecked namespaces as pending, advances past failed namespaces, and only completes a cycle after all current namespace entries have had a turn. Diagnostics use the cycle start time. A pure app-core regression checks one selected namespace per turn, restart round-tripping, full-cycle counts and fairness after failures. Namespace scheduling/index state is capped at 1 MiB; archive refresh uses paged inventories and capped reads rather than materializing arbitrary remote lists. Cold control-plane/key discovery is separate from the 64 MiB aggregate payload work allowance (48 MiB namespace work plus the bounded outbox turn).

### Encrypted outbox and real import ingress

New shared file intents contain small sealed descriptors and resumable chunk metadata. Their plaintext sources are independently encrypted in 1 MiB chunks, bound to source identity, order and length. A rolling whole-source commitment is checked before the normal protected content commit. Background replay handles one queued item and at most four plaintext chunks per turn, with an 8 MiB final-admission repair budget. A failed final admission preserves the encrypted source; interrupted partial upload preserves completed chunk progress. No partial file entry is published, and lost acknowledgement retries retain stable conflict identity. Existing already-buffered caller APIs use reader adapters rather than making another whole-file copy. Shared manifest/index limits still apply; streaming does not erase those explicit metadata workload bounds.

Legacy all-in-one sealed JSON is migrated only within a 16 MiB compatibility read ceiling. Source staging reserves 256 MiB free disk space and registers an indexed durable source ID before creating its directory. SQLite limits its cache to 256 KiB and registry to 4,096 pages. Staging holds a publication lock until the sealed intent is durable. A bounded indexed collector authenticates the exact paired intent or, if absent under that lock, removes at most 32 orphan chunk files per pass. It uses no clock-age assumption, and a durable cursor prevents live references starving later orphans. Drop/cancellation does no recursive deletion; crashes leave registered sources for the collector. Intent unlink and directory fsync occur under the same lock only after successful content/auxiliary admission, before source reclamation. Directory removal is flushed before removing its registry entry. Windows uses [LockFile, which Microsoft documents as nonblocking on contention](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-lockfile).

The native photo picker previously buffered every selected file before import. It now processes one original below the existing 48 MiB threshold or passes a large original to the existing streamed `Bring::Big` path. Movie disk import already uses `Content::put_reader`; those namespace flows remain intact. `Device::save_locked` is a non-window capture helper (only tests currently call it), not an unbounded file-upload IPC endpoint. Android's existing picker adapter enforces its aggregate byte limit before data reads. Photo decoding already enforces 200 million pixels and an 800 MB decoder-allocation ceiling; this finite bound is not a measured whole-process/phone RSS guarantee.

Outbox selection also uses an indexed persistent cursor with at most 32 candidate lookups per turn. Legacy intent filenames are discovered once per app start, without payload reads, and registered in batches of 128 SQL entries. A migration retry verifies both the replacement intent and every bounded source chunk against the original legacy content commitment before retiring the legacy copy; a pathname alone is insufficient evidence. Final targeted results: all 35 accounts integration tests pass, all three outbox resource/crash tests pass, and the namespace-scheduler regression passes. Final app compilation passes in the Nix GTK library environment; root coordinates the full storage/release evidence run.
