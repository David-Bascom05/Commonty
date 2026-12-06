# Control-plane proof and runtime correspondence

The extraction at `2f079a6e` was produced by the pinned Charon/Aeneas toolchain
on the serialized PC build lane. `SOURCE_REV` and `SOURCE_HASHES` record the
actual Rust source; generated definitions have not been edited. The Worker
and native scheduling engine invoke these same `commonty-control-core`
functions. This is additional evidence alongside the abstract fleet model,
not a replacement of source verification by a similar model.

| Extracted theorem | Actual production use | Property established |
| --- | --- | --- |
| `resources_spec` | scheduler `remaining`/`fits`, agent local admission, enrollment headroom | CPU, memory and scratch are conserved together; insufficient admission fails; subtraction cannot panic |
| `units_spec` | scheduler named-resource ledger | named units cannot underflow or be overcommitted |
| `minutes_spec` | quota `reserve` | total spent plus held stays within the signed limit without overflow |
| `bucket_once`, `expired_bucket` | quota new-hold admission | a blind-token bucket cannot finance another hold; expired-month buckets cannot be recreated after GC |
| `replica_bounds` | scheduler demand scaling | the result stays within signed replica bounds; arithmetic is total |
| `scale_down_spec` | scheduler low-demand cooldown | downscaling requires at least 300 monotonic seconds |
| `routine_preserves_job`, `exhausted_before_interrupt` | scheduler pressure policy | routine pressure cannot interrupt CI; emergency interruption requires exhausted alternatives |
| `exact_fence`, `fence_order` | fixed CF receiver and artifact-publisher destination | commits use exact epoch/generation; installed destination fences never regress |
| `live_grant` | named grant/lifecycle fresh-placement gates | expired, revoked or differently scoped authority cannot pass |
| `physical_consent` | box pairing `cosign` | all independently checked secret/challenge/box/epoch/purpose/freshness/one-use conditions are required |
| `charge_bounds` | quota `terminal_minutes` | clock rollback and zero reservations fail; successful terminal charge is between one minute and the admitted ceiling |

The preexisting extracted reservation, generation, eligibility, retry,
first-result acceptance, replay, incident and timeout theorems remain intact.
The standalone extracted audit now contains 26 headline theorems. Every one
was compiled against Lean 4.36.0; its exact `#print axioms` output contains
only `propext`, `Classical.choice` and/or `Quot.sound`.

`Control.Completion` additionally proves three-resource conservation, receipt
consumption and expiry, immutable first execution time, preparation without
billing, immutable final charges, partial-refund conservation, atomic-manifest
visibility and eligible queue progress. The seven timed-quota additions were
compiled and audited independently. These model theorems state protocol
invariants; they do not assert that Lean verified SQLite, fsync, networking,
SSH/Ed25519 implementations, VM isolation or physical host behavior.

Native integration tests exercise the production engine, including every
partial normalized-store write, revoked/offline boxes without acknowledgements,
wrong-target start receipts, fresh-attempt retry requirements, held unknown
effects, independently approved results, receiver fencing/deduplication,
quota refunds and bucket reuse, signed box enrollment, image selection,
release progression and background-first emergency interruption. The native
agent and Wasm adapter are separately compiled. VM and actual gateway tests
remain required by the completion ledger; passing these native tests alone
must not be described as completion of that ledger.

Cryptographic verification, current account-log verification and complete
challenge-bound lifecycle snapshots are checked before the pure gates.
Honest-controller scheduling properties do not imply a malicious controller
will schedule fairly. Clients independently enforce job subject, exact target,
current grant and signed release bindings before releasing input or accepting
results. Untrusted physical hosts cannot be made to execute once or delete
copies; external effects require the destination's fencing/idempotency, while
unknown outcomes remain held. Durable commit-before-reply and external
recipient correctness are explicit IO assumptions tested by crash scenarios,
not axioms inserted into the proofs.
