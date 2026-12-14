# Storage hardware and resource audit

2026-12-12 — current uncommitted implementation. **Release blocked.** The functional, crash, proof and VM checks previously reported as passing do not establish bounded hardware use. This audit found both new defects and older resource problems. No production fixes or deployments were performed during the audit.

The implementation follow-up and current evidence are tracked in [storage hardware remediation](storage-hardware-remediation.md). The measurements below remain the pre-fix baseline.

## Scope and method

Reviewed the storage hardware path from app/client through upload, cache, erasure coding, shared MLS/Git content, network transport, box server, retention RPC, root custodian, ZFS snapshots, time authorities, repair, cleanup and offline recovery. Reviewed systemd resource containment, ARC/pool defaults, scheduling and the resource coverage of existing tests. Compared relevant historical fixes.

Source inspection was supplemented with synthetic temporary-state probes: logical store-read counts, allocator peaks, Linux syscall counts, valid signed-time expiry, hardlink counts, repeated writes, pin-ledger scans, throttled repair and partial network frames. No user data, deployed services or real ZFS pools were mutated. No physical-drive stress or power-cut experiment was run. A code/resource audit and these reproductions cannot certify every device or prove the absence of other bugs.

Detailed evidence:

- [Retention, filesystem, RPC and root custodian](audit-retention-hardware.md)
- [Network, service containment and hardware configuration](audit-network-hardware.md)
- [Pipeline, repair, shared content and app locking](audit-pipeline-hardware.md)
- Personal recovery measurements: the [probe](../../core/storage/store/tests/support/hardware_probe.rs), now run with assertions by [hardware_resources.rs](../../core/storage/store/tests/hardware_resources.rs). The raw result files were removed on 2026-12-14; the numbers below are the record.

## Priority findings

P1 means fix before releasing these storage changes: a concrete capacity, availability or resource-exhaustion risk. P2 means a significant scaling or efficiency problem whose acceptance depends on an explicit resource budget and supported workload. These priorities do not imply that data loss or hardware damage was reproduced.

| ID | Priority | Finding | Origin / evidence |
| --- | --- | --- | --- |
| HW-01 | P1 | An unchanged personal commit rereads/reconstructs unchanged files and retained history, repeatedly verifies certificates, and republishes metadata. Full recovery runs at each finished bundle and again at flush completion. | New recovery path; measured below. |
| HW-02 | P1 | Personal and offline recovery materialize whole historical catalogs/envelopes, copies and decoded snapshots together; sampling loads history before choosing a small sample. No aggregate history-memory budget or bounded cursor. | New recovery path; source-confirmed. |
| HW-03 | P1 | Authenticated expiry leaves the canonical payload inode allocated. Reclamation reports success while user usage drops and the orphan is charged as system metadata. | New retention implementation; reproduced. |
| HW-04 | P1 | Unsuccessful expiry-proof lookups create held ZFS snapshots. Repeated receipts also create new snapshots. Cleanup rereads old/current datasets separately for each snapshot. | New custodian/snapshot path; source-confirmed deployed call chain. |
| HW-05 | P1 | Ordinary writes/status/accounting operations scan global retained metadata and pin ledgers. Work grows with unrelated history, under serialized locks. | New authority paths; pin scans and repeated-write reads measured. |
| HW-06 | P1 | New retention, root custodian and snapshot services sit outside the existing storage 25%-RAM/no-swap/shedding boundary. Four RPC workers can allocate about 512 MiB of incoming bodies alone. | New services; evaluated source/configuration, not live cgroup stress. |
| HW-07 | P1 | No shared in-flight byte/work admission across QUIC, TCP and relay. Slow incomplete frames and slow consumers retain buffers/work before storage handlers run. | Existing transport weakness amplified by new payload-heavy operations; reproduced with in-process transport. |
| HW-08 | P1 | Recovery accepts envelopes up to 256 MiB but remote commit transport allows less than 30 MiB including dependencies. Whole LIST responses are unpaginated and can exceed the receiving limit. | New metadata integration mismatch plus existing whole-list protocol. |
| HW-09 | P1 | Root's global lock spans snapshot/accounting scans, ZFS commands and per-obligation external time waits. A maintenance backlog can block all receipt issuance. | New root authority path; source-confirmed. |
| HW-10 | P1 | Healthy shared maintenance reconstructs and PUTs unchanged pieces before checking the existing certificate. Shared reads can also trigger personal recovery commits under the main app mutex. | New recovery integration; shared reads measured, locking/writes source-confirmed. |
| HW-11 | P1 | Legacy repair reads/decodes a stripe before checking its rate budget or acquiring its repair lease. An exhausted budget does not stop expensive work. | Existing repair path; reproduced. |
| HW-12 | P1 under load | The nonce-cache “maximum” only triggers expiration scanning. Fresh entries can exceed it, followed by a full map scan on every request. | Existing server path; source-confirmed. |
| HW-13 | P2 | Several whole-payload copies coexist across framing, signing, retry, Noise and relay paths. | Existing and extended transport paths; source-confirmed. |
| HW-14 | P2 | Bundle target size is checked after appending a whole input; pipeline/erasure buffers duplicate source, raw pieces and framed pieces. CPU-count parallelism is not a memory budget. | Existing direct/pipeline paths; source-confirmed. |
| HW-15 | P2 | Per-disk repairers repeat fleet polling, each has its own nominal home-rate bucket, and restart initiates a full scrub. Aggregate polling/rate multiply with disk count. | Existing scheduling, now compounded by expensive authority operations. |
| HW-16 | P2 | Failed verification remains due on every sync; retained-but-not-deletable cleanup can repeat proof reads each round. | New verification/retention interaction; source-confirmed. |
| HW-17 | P2 | Journals, tombstones, root commitments and local recovery metadata lack a complete bounded compaction lifecycle. Startup and maintenance enumerate them wholesale; byte quotas alone do not bound metadata/inode work. | Primarily new retention/recovery state. |
| HW-18 | P2 | Parallel degraded reads can reconstruct/cache the same bundle independently; shared small range reads fetch/decrypt full chunks and all parity pieces. | Existing/read-path integration concerns; source-confirmed, not a measured concurrency frequency. |

## Personal recovery: measured work for no change

The probe creates three retaining in-memory holders in distinct homes, uploads synthetic files, then resets counters and calls `commit_recovery()` with **no changes or failures**. It measures successful returned piece bytes across all stores, not physical sectors, and includes attempted reads in the call count. Holder-internal filesystem, root-custodian and ZFS work is absent, so this excludes substantial production overhead.

| Files × size | Plaintext payload | Returned piece bytes | Piece GET attempts | Metadata submitted | Extra peak Rust heap |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 × 4 KiB | 4,096 | 56,064 | 48 | 165,312 | 160,657 |
| 16 × 4 KiB | 65,536 | 4,016,448 | 318 | 331,764 | 490,823 |
| 64 × 4 KiB | 262,144 | 56,563,008 | 1,182 | 866,784 | 1,610,470 |

The last row reads **53.94 MiB of piece data for 256 KiB of files: 215.77×**. The files share a packed bundle. `Snapshot::restore` caches only the current bundle within one file's restore, so separate files repeatedly reconstruct that same bundle. A normal commit restores every file in each processed snapshot. It separately rereads pieces for placement verification and reconstructs/re-encodes them to derive required digests.

All three unchanged cases performed **6 commit calls, 12 certificate-admission calls, 6 receipt calls, 24 expiry-proof lookups and 36 list calls**. These counts include the same snapshot processed as retained history and current state. No ordinary piece PUT was needed, but metadata was still submitted. Backend deduplication does not eliminate the network calls, parsing, validation or root side effects.

A syscall trace around only the explicit 16-file commit recorded **16 fsync calls and 16 write calls on the client**, despite no changed data. This excludes initialization and all holder-side filesystem work. Do not equate each fsync with a fixed number of physical SSD writes.

History scaling, with a static 128 KiB file and successive 1 KiB counter updates before the measured unchanged commit:

| Retained journal records | Total GET attempts | Expiry-proof lookups | Returned bytes (all types) | Metadata submitted |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 93 | 24 | 2,039,199 | 165,030 |
| 3 | 357 | 126 | 4,992,171 | 476,325 |
| 6 | 1,023 | 414 | 11,613,090 | 1,164,465 |

This is especially serious because deployed negative expiry-proof lookups create snapshots (HW-04). The measured 414 logical lookups are **not** a measured ZFS snapshot count; the production call chain is the separate source evidence for that amplification.

Personal code locations:

- [commit loop](../../core/storage/store/src/recovery_client.rs#L574): reads and iterates retained records, repairs/publishes each, then processes current state.
- [publication](../../core/storage/store/src/recovery_client.rs#L448): checks pieces, restores every non-deleted version and rebuilds requirements.
- [required digest derivation](../../core/storage/store/src/recovery_client.rs#L178): rebuilds and re-encodes every referenced bundle.
- [bootstrap evidence discovery](../../core/storage/store/src/recovery_client.rs#L105): reloads history and lists/verifies all certificates inside each publication.
- [history loader](../../core/storage/store/src/recovery_client.rs#L313): raw-envelope map, cloned pending queue, decoded envelopes/snapshots; expiry filtering occurs after loading history.
- [per-file reconstruction](../../core/storage/store/src/recovery.rs#L181) and [offline history discovery](../../core/storage/store/src/recovery.rs#L288): eager copies and full historical materialization.
- [per-bundle commit](../../core/storage/store/src/upload.rs#L320) plus [end-of-flush commit](../../core/storage/store/src/client.rs#L3598): repeats this work as an upload grows.

A single envelope's 256 MiB limit does not bound the combined history. Creation also serializes/encrypts the full catalog three times, hex-encodes those ciphertexts, clones for signing, and checks the final size only afterward. Embedded envelopes are serialized as JSON byte arrays. These choices amplify metadata memory and disk size; the exact large-catalog maximum was not stress-tested.

### Reproduce the personal probe

```sh
cargo test --locked -p commonty-storage --test hardware_resources -- --nocapture
```

The probe creates and removes only temporary synthetic state. The recorded timings are from a development build with allocation instrumentation and are **not production latency benchmarks**. Peak heap is incremental over initialized client/holder state and includes allocations in the in-process holders; it is not process RSS or a bound for physical deployments.

Optional Linux syscall trace of the same test binary (adjust the path for the configured Cargo target directory):

```sh
COMMONTY_AUDIT_TRACE=1 strace -f -e trace=fsync,fdatasync,write \
  -o /tmp/commonty-hardware-audit.trace /path/to/hardware_resources-<hash> \
  unchanged_admission_performs_no_payload_or_recovery_metadata_io --nocapture
```

Count only calls between `AUDIT_BEGIN` and `AUDIT_END`. Raw trace includes synthetic encoded data; use the summarized counters when sharing results.

## Other reproduced evidence

| Probe | Result | What it establishes |
| --- | --- | --- |
| Valid signed 90-day expiry, one 256 KiB object | Reclaimed count 1, canonical file still 262,144 bytes with link count 1 | Live canonical-object leak, independent of ZFS snapshot retention. |
| Identical 256 KiB put | About 1.57 MB returned by read syscalls (~6 payloads) | Repeated whole-payload validation work; not six guaranteed physical disk reads. |
| Absent-name pin lookup with 1,000 unrelated ledgers | About 947 KB read | Hot-path scan scales with unrelated recovery metadata. |
| Healthy unchanged shared 1 MiB file | 23,806,907 returned bytes per maintenance pass | Repeated service-level reads despite no edits. PUT amplification is separately source-confirmed. |
| Repair with a 60-byte burst allowance, one missing 1 MiB piece | 2,101,525 bytes read; zero repairs | Budget check happens after expensive reconstruction work. |
| 64 incomplete 1 MiB transport streams | Zero handler calls; combined process RSS +96,884 KiB | Aggregate pre-handler buffering; includes both client/server in-memory transport, not real QUIC-only server RSS. |

## Coverage and hardware limits

| Area | Reviewed / exercised | Remaining empirical validation |
| --- | --- | --- |
| Allocation/copies | Personal peak allocator, transport RSS, pipeline/history ownership review | Smallest supported machine and phone memory pressure; concurrent PSS/RSS and cgroup peaks. |
| Disk reads/cache | Logical byte probes, rchar, range/degraded-read review | Cold HDD/SSD, cache pollution, foreground latency during scrub/repair. |
| Writes/durability | Client fsync trace, capture/hardlink/expiry review, existing crash tests | Sustained ZFS write amplification, fsync latency distribution, SSD endurance implications. |
| Capacity/reclamation | Actual scratch inode/link counts after authenticated expiry | Pool-full, metadata/inode exhaustion, quotas and interrupted cleanup under pressure. |
| ZFS/root custody | Source review of snapshots, holds, accounting and locking; prior safety VMs | Large snapshot histories and real pool failure/latency behavior. |
| Network/tasks | TCP/QUIC/relay limits, incomplete-frame probe, queues/timeouts | Real slow WAN peers/consumers and bounded task/byte admission under load. |
| CPU/scheduling | Hash/crypto repetition, repair ordering, polling and retry schedules | Useful forward progress, CPU/IO pressure stalls and thermal effects on supported boxes. |
| App responsiveness | Mutex scope and background/read coupling | UI latency while recovery/remote peers stall. |
| Device settings | ARC cap, ashift, autotrim, compression, atime and service memory policy | Actual firmware, sector geometry, discard behavior and deployed ARC/cgroup accounting. |
| Recovery | History loading, embedded records, keys, full/range reads | Large retained catalogs on a low-memory recovery machine. |
| Regression protection | Existing proof/crash/speed/memory test scopes | CI resource contracts and production-path tests for findings above. |

Existing positives: normal personal range reads use authenticated block reads; legacy fetch/repair can stop after k pieces and normally processes one stripe at a time; hashing helpers have bounded buffers; hardlinks avoid mandatory duplicate payload copies; time-evidence failure retains data; ARC already has an explicit cap. These do not cancel the new unbounded/history-amplifying paths.

Past fixes make these issues particularly relevant:

- `f5daffee`: legacy repair test enforces under 64 MiB incremental heap over 1,024 stripes, **256 KiB pieces**. Its store wrapper does not exercise the new retention protocol.
- `fdee94c8`: storage capped at a quarter of RAM. New authorities are outside that unit's resource boundary.
- `445038d5`: append-only index log avoided whole-catalog rewrites per save. New protected-save work again performs full-catalog/history processing.
- `c406927a`: reduced catalog/health flushes. New capture/accounting paths add durable work that the old tests do not bound.

No SMART/endurance, power-cut, deployed-host OOM, cold-cache, real WAN or thermal acceptance result is claimed. Testing those against current known amplification would measure already-broken behavior; fix the demonstrated blockers first, then measure representative hardware.

## Remediation order and acceptance criteria

1. **Stop capacity leaks and side effects on reads (HW-03/04).** Negative expiry/protection queries create zero snapshots or durable writes; repeated receipt validation reuses verified immutable coverage. Authenticated expiry frees the last eligible canonical payload and preserves correct per-user accounting, including after crashes and shared references.
2. **Make normal commits incremental (HW-01/05/10).** An unchanged healthy save/maintenance pass reads zero payload pieces and rewrites no payload. A one-chunk edit performs work proportional to changed data and bounded metadata, independent of unrelated retained history. Preserve immutable dependency verification and acknowledgement ordering; do not simply remove safety checks.
3. **Bound memory, frames and queues end to end (HW-02/06/07/08/12).** Define aggregate/per-operation budgets across all storage units, reserve bytes before accepting work, page inventories, use bounded metadata nodes, and reject/defer work before allocation. Show bounded memory and forward progress at declared dataset/concurrency limits.
4. **Move maintenance outside hot locks and enforce budgets before work (HW-09/11/15/16).** Budget external evidence, scrub, repair, snapshot cleanup and retries; throttle admission before fetching/decoding. Slow authorities and backlogs must not prevent bounded-time foreground reads/admissions.
5. **Reduce residual copying and add resource regression gates.** Keep deterministic byte/allocation/snapshot/fsync assertions in fast tests, with resource-isolated hardware/VM acceptance separately. An unchanged dependency/proof check is not evidence of bounded runtime resources.

Resource guarantees need a declared supported workload (minimum RAM, catalog/history scale, concurrency, disk count and repair budget). Until those bounds and the demonstrated defects are addressed, this implementation should not be described as hardware-ready.
