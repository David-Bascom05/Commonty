# Control-plane proof and runtime correspondence

The extraction at `988890e5` was produced by the pinned Charon/Aeneas toolchain
on the serialized PC build lane. `SOURCE_REV` and `SOURCE_HASHES` record the
actual Rust source; generated definitions have not been edited. The Worker
and native scheduling engine invoke these same `commonty-control-core`
functions. This is additional evidence alongside the abstract fleet model,
not a replacement of source verification by a similar model.

| Extracted theorem | Actual production use | Property established |
| --- | --- | --- |
| `resources_spec` | scheduler `remaining`/`fits`, agent local admission, enrollment headroom | CPU, memory and scratch are conserved together; insufficient admission fails; subtraction cannot panic |
| `units_spec` | scheduler named-resource ledger | named units cannot underflow or be overcommitted |
| `minutes_spec` | quota `reserve` | an account's spent plus held public CI minutes stay within its monthly limit without overflow |
| `replica_bounds` | scheduler demand scaling | the result stays within signed replica bounds; arithmetic is total |
| `scale_down_spec` | scheduler low-demand cooldown | downscaling requires at least 300 monotonic seconds |
| `routine_preserves_job`, `exhausted_before_interrupt` | scheduler pressure policy | routine pressure cannot interrupt CI; emergency interruption requires exhausted alternatives |
| `exact_fence`, `fence_order` | fixed CF receiver | commits use exact epoch/generation; installed destination fences never regress |
| `live_grant` | named grant/lifecycle fresh-placement gates | expired, revoked or differently scoped authority cannot pass |
| `pair_claim` | joining `Registry::claim` | a box joins only by its own unexpired, unclaimed code, claimed by a device of a member allowed to take part |
| `charge_bounds` | quota `terminal_minutes` | clock rollback and zero reservations fail; successful terminal charge is between one minute and the admitted ceiling |
| `admin_gate`, `admin_once`, `admin_replay_refused` | `admin.rs` `Engine::admin` | an admin order is taken only with the names log read, a current admin, a speaking device with grant power, a fresh order for this action and a sequence above the admin's floor; the same or an older order is refused |
| `owner_gate` | `owner.rs` `Engine::owner_check` | an owner request needs the per-box key, a proof signed for this request by a device that speaks for the account now, the account's standing and its own tag; refused with the names log away |
| `use_gate` | scheduler `fits` | a placed use of a named resource is granted to the job, or the box's own observed device or slot added for a typed requirement |
| `pin_claim_gate` | engine `pin-claim` | a pinned box is claimed only by the fleet owner's own speaking device, with a current record, while nobody owns it |
| `ticket_offer_gate`, `ticket_complete_gate` | engine `ticket-offer`, `ticket-claim` | a ticket is taken once, signed, by a member's device, unexpired, for a box nobody owns; completed only by the device and account it names, before it expires |

The preexisting extracted reservation, generation, eligibility, retry,
first-result acceptance, replay, incident and timeout theorems remain intact.
The standalone extracted audit now contains 33 headline theorems. Every one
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

`proofs/model/Control/Placement.lean` (2026-12-07) models the same gates over
whole schedules: floors never decrease and no order is taken twice, owner
standing is needed at every request, placed uses are granted or the box's
own and never a submitter-named observed resource, every need is met,
devices are never overcommitted, Windows needs a checked attestation and a
known edition no higher, replicated instances stay on distinct boxes, a
reduced redundancy is reported, and a mail message leaves the hold only once
two distinct boxes keep it, acknowledgements are idempotent and the member's
index takes each id once. The Worker calls the extracted gates
(`commonty_control_core::{admin_admits, owner_admits, use_allowed}`);
signature checks, the names log replay and SQLite remain IO assumptions.
