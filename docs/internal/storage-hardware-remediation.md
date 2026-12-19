# Storage hardware remediation

Work in progress, 2026-12-12. This records implementation changes following the [hardware audit](storage-hardware-audit.md). Release readiness remains blocked while the full regression and VM checks are completed. The original audit measurements describe the code before these fixes.

## Admission versus verification

An immutable commitment that was already acknowledged is not a fresh integrity scan. An unchanged personal save reuses its successful admission only in the same client session, for the exact catalog, account, keys and auxiliary archives and the same reachable, authenticated home topology. Restart, edits, a topology change, a failed admission or failed integrity diagnostics bypass that fast path. Scheduled integrity verification performs actual reads and bypasses immutable fact caches. New commitments still undergo authority admission against exact dependency digests; permanent protection, signed expiry and acknowledgement ordering are unchanged.

Per-session verified piece and manifest facts have explicit entry and byte bounds. A changed commit validates new content without repeatedly reconstructing unrelated, previously admitted immutable content. Old admission certificates may be reused for unchanged history under the same authenticated topology. Historical records and prepared certificates are spooled to private files; encrypted catalogs are decoded individually. Offline export also visits one catalog at a time, including signed embedded originals and prior key generations. Temporary recovery files never modify source disks.

## Explicit resource limits

These are operation limits, not permission to discard data. Exceeding a limit leaves admission pending with an error. It never lowers an established protection policy, shortens retention or acknowledges an incomplete save. Limits are an implementation change from previously allocating until failure, and must be included when assessing supported workloads.

- Personal and shared serialized recovery envelopes: 8 MiB, within the 30 MiB transport frame budget. Inline personal metadata is bounded to 1 MiB; larger catalogs use schema-2 authenticated 256 KiB ciphertext chunks with a small triply sealed key in the root. Every metadata holder pins all chunks before ACK. The compatibility decoded catalog operation remains bounded to 32 MiB; arbitrary-size streaming catalog support is not claimed. Catalog encoding and JSON serialization stop before exceeding their budgets. Embedded histories also count toward the envelope limit. Requirements, certificate placement groups and receipt pin lists past 1 MiB are chunk lists too, verified one 256 KiB chunk at a time.
- Personal recovery inventory: at most 65,536 immutable envelopes and 16 MiB of placement summaries. Recovery sampling/export identity indexes: at most 262,144 versions. The old compatibility snapshot collector has a 16 MiB aggregate catalog budget; production export uses the streaming visitor.
- Personal verified piece facts and required digests: separate 4 MiB caches, each at most 4,096 entries. Plaintext-verification and prior-admission caches are bounded by entry count. They contain verification facts, not plaintext payloads.
- Personal ciphertext verification uses signed resumable checkpoints, at most 64 object attempts and a 128 MiB read budget per pass. Plaintext sampling advances at most 32 authenticated chunks with a 256 MiB read budget. Partial cycles remain pending; only complete cycles refresh success. Pending work continues after 60 seconds, and failures back off for an hour.
- Recovery scratch has a process-wide 4 GiB ceiling and checks for 256 MiB of remaining disk space before each new immutable object.
- Degraded personal reads use two process-wide coordination locks and recheck the durable bundle cache after waiting. Concurrent readers of one bundle share its reconstruction. Data-only reads do not regenerate parity.
- Direct upload accepts bounded input parts through a consumed-prefix API; callers stream arbitrarily long files. The compatibility single-part API refuses oversized input explicitly.
- Aggregate storage service memory remains 25% of RAM with no swap, shared by the ordinary daemon, retention daemon, root custodian and snapshot service. Individual service caps do not add to this allowance. Network admission additionally derives its request reservations from available RAM/cgroup limits and refuses work when a reservation cannot fit.

These limits do not establish acceptable latency or endurance on every physical drive. Cold-disk, power-cut, thermal and deployed hardware measurements remain separate empirical acceptance work; synthetic and VM results must not be described as those measurements.

## Evidence collected during implementation

- `hardware_resources::unchanged_admission_performs_no_payload_or_recovery_metadata_io`: passes, including retained history.
- `hardware_resources::one_small_edit_does_not_reread_the_unchanged_megabyte`: passes; less than 256 KiB of payload reads for the edit.
- `hardware_resources::oversized_catalog_is_refused_before_sealing_expansion`: passes.
- Personal recovery integration: 13 tests pass, including stale acknowledgements, hidden history and interrupted finalization.
- Recovery upgrade integration: 2 tests pass, including offline discovery of embedded original catalogs.
- The final six-scenario unchanged-save probe reports zero GET, LIST, PUT, commit, certificate, receipt, latch and expiry-proof calls; each scenario uses 1,741 additional tracked heap bytes and 15 authority/capacity probes. This includes 64 × 4 KiB files and up to six journal records. The former 64-file case returned 53.94 MiB of piece data. These results come from the probe behind `core/storage/store/tests/hardware_resources.rs`; they are synthetic in-process measurements, not physical disk I/O or a general peak-RSS bound.

Additional retention, network, repair, shared-content and VM evidence is being collected. Do not infer completion from this partial evidence list.


## Audit finding reconciliation

These statuses describe implemented changes. Final release evidence remains
pending until the consolidated regression run and current-source ZFS VM finish.

| Finding | Remediation |
| --- | --- |
| HW-01 | Exact-state admission cache; bounded immutable facts; unchanged saves transfer no recovery payload; admission deferred until the final queued bundle. |
| HW-02 | Disk-spooled history and transition staging; one decoded snapshot at a time; bounded authenticated verification cursors and offline identity indexes. |
| HW-03 | Canonical payload reclamation after authenticated expiry and independent final-reference validation; inode accounting preserves alias attribution. |
| HW-04 | Negative expiry lookups are read-only; unchanged receipt coverage reuses held snapshots after current-data checks; held immutable replacement checks have authenticated progress. |
| HW-05 | Reconstructible inotify accounting and transactional reverse-reference acceleration; lost events invalidate accounting; destructive checks independently audit source ledgers. Cold reconciliation yields pending. |
| HW-06 | All four storage units share one 25%-RAM, no-swap slice; bounded authority workers/queues and fixed Rayon parallelism. |
| HW-07 | Shared in-process frame reservations, bounded connection/read/dial/write queues, frame deadlines, bounded TCP kernel buffers and QUIC flow/preaccept limits. |
| HW-08 | 8 MiB root envelope versus 30 MiB wire limit with request preflight; paginated inventories; larger personal catalogs use authenticated metadata chunks. |
| HW-09 | External time requests outside root lock; separate maintenance lock; bounded ZFS command/output handling; resumable accounting and ledger work. |
| HW-10 | Shared exact-state admission memo and compact history index; healthy maintenance avoids payload transfers; remote work releases the main app mutex. |
| HW-11 | Repair reserves its byte budget and lease before payload reconstruction. |
| HW-12 | Hard nonce cache entry cap and expiry buckets; saturation rejects fresh work without evicting replay protection. |
| HW-13 | Borrowed retry frames, owned piece framing and fewer Noise/frame copies; byte reservations include concurrent representations. |
| HW-14 | Consumed-prefix direct upload API; bounded erasure jobs and validated padding/ratios; streaming encrypted shared outbox and bounded serialization. |
| HW-15 | Home-wide repair throttle/round admission, bounded fleet inventory cache, resumable scrub, and rotating aggregate app namespace maintenance. |
| HW-16 | Failed verification backoff; signed pending continuations; plaintext success only after a complete cycle; time-work fairness and bounded retirement scheduling. |
| HW-17 | Authenticated expiry compacts eligible bodies; bounded index rebuilding and metadata scheduling; root proofs/antirollback obligations remain durable. Final root compaction validation is pending. |
| HW-18 | Two process-wide degraded-rebuild coordination locks and cache recheck; stop at k valid pieces; shared chunk cache serves small ranges. |

Intentional retention under uncertainty can consume space. An uncaptured/orphan
snapshot obligation is retained rather than guessed expired; capacity pressure
must remain visible. Failed/partial scrubs never refresh successful verification.
Changing an authenticated inventory/topology/key can restart its verification
cycle, so sustained writes can postpone completion without granting a false
success. Unknown disconnected history forks cannot be inferred from an untrusted
server's bare inventory listing; remembered signed roots and predecessor links
are enforced, and independent authorities retain their admitted obligations.
