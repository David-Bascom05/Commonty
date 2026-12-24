# Control plane: protocol, implementation and proof obligations

Status: implementation specification, 2026-12-06. Implements the decisions
in [control-plane.md](control-plane.md). Defaults below are engineering
choices to validate, not additional questions for David. Implementation and
deployment status must be reported separately; nothing here claims a proof
or integration already exists.

## Components and authority

Implement one Cloudflare Worker entry point and one SQLite-backed Durable
Object per fleet as the authoritative assignment/reservation state machine.
Use an outbound authenticated connection from each box. No member box votes
for a controller, holds the controller key or becomes controller on failure.

Keep policy/transition logic in a new pure Rust core, suitable for Charon and
Aeneas, following `core/storage/core` and `core/accounts/core`. A Rust/Wasm
Worker adapter must call those same functions, not reimplement authorization
or reservation rules in JavaScript. IO adapters verify cryptography, decode
bounded inputs and persist transitions. The box agent can be a separate
service; do not expand the existing OS update agent into a general executor.

| Actor | Permitted authority | Explicitly excluded |
| --- | --- | --- |
| Release signer | Repository-defined service contracts and software | Automatic publication by a worker/controller |
| Current account admin | Signed fleet policy, lifecycle decisions and the approved rollback interface | Signing user content or reading private data through scheduler privilege |
| Cloudflare controller | Placement, reservations, attempts, routing eligibility and reconciliation within policy | Creating account admins, substituting releases, inventing user grants, deleting storage copies |
| Box identity | Its own reports, assignment acknowledgements and attempt results | Editing another box, setting trusted labels, provisioning fleet credentials |
| User's authorized client | Job submission, private target authorization and scoped data/secret grants | Controlling another member's hardware or changing fleet policy |

Verify admin actions against the existing signed account rules and current
revocation state, not an `admin` string in a request. Release defaults may
bootstrap ordinary placement policy for existing enrolled fleet identities.
Account-admin mutations remain disabled until their authority/freshness
adapter is implemented; do not silently substitute legacy SSH admin keys.

Use a dedicated controller signing key held only in Cloudflare. Pin its
public key and protocol versions through authenticated fleet configuration.
Rotation needs an authenticated monotonic transition and persistent client
pins; a key supplied in the same untrusted response is not a trust root.
The controller signature only authenticates a placement decision. Services
and clients must still verify the underlying release/user/admin authority.

## Service contracts

A contract is versioned with, and cryptographically bound to, its signed
release artifact. It contains at least:

- Stable service ID, schema version and required protocol capabilities.
- Execution mode: `per_box`, `replicated`, `singleton` or `job`.
- Fixed installed executor/adapter ID; never an arbitrary executable URL or
  shell command supplied through controller configuration.
- Typed resource requests, supported architectures, runtime capabilities,
  device requirements, entitlement references and secret-grant references.
- Dependencies, readiness checks and service-specific state synchronization.
- Placement scope, data classification and output-verification method.
- Replica bounds, demand measure, per-instance target capacity and cooldowns.
- Safe overlap, shutdown/checkpoint behavior, effect/retry class and commit
  verifier. A singleton requires externally enforced exclusive commits.
- Supported release/state formats, migration and rollback compatibility.

Reject unknown required fields, unsupported adapters and dependency cycles.
Optional extensions must explicitly say they are ignorable. Validate all
counts, sizes, arithmetic and identifiers before admitting a contract.
Jobs may fill only the parameters allowed by their repository-defined CI
service. This is not a service-upload API.

## Durable state

Keep authoritative state transactionally, keyed by fleet and explicit IDs:

| Record | Required content |
| --- | --- |
| Policy | Monotonic revision, signed authorizations, contract digests, limits and pause state |
| Box | Enrolment identity/epoch, key binding, lifecycle, accepted report sequence, capability observations, reported release |
| Service | Desired count, admitted contract/release, readiness requirements and last scaling decision |
| Assignment | Unique ID, workload ID, box identity/epoch, generation, contract digest, reservation IDs, authority/grant digests and state |
| Attempt | Job ID, monotonic attempt number, execution/result state, effect class and accepted-result reference |
| Reservation | Resource ID, amount, assignment, grant generation and allocated/uncertain/released state |
| Commit | Operation/idempotency key, accepted attempt/generation and durable outcome |
| Outbox | Monotonic event ID, destination, payload digest, delivery/acknowledgement state |

Do not put secrets, private source, arbitrary logs or a plaintext ownership
directory in these records. Store bounded references to encrypted artifacts.
Do not make box self-report fields authoritative policy fields.

State transitions and their outbound events commit atomically. Deliver from
the durable outbox after commit, retry idempotently, and acknowledge by event
ID. A crash between persistence and delivery must neither lose an assignment
nor create another reservation. Never hold an external network request open
inside a transaction; recheck the state revision when applying its result.

On restart, load durable decisions and reconcile actual observations before
replacing anything. Restore retry/deadline schedules using Durable Object
alarms; handlers must tolerate repetition. Alarm retry exhaustion must not
permanently disable reconciliation: authenticated traffic and a periodic
watchdog can rearm it. Wall-clock regression never lowers generation counters
or grants additional authority; extend uncertainty instead.

## Messages and replay protection

Define one bounded canonical encoding shared by Rust, Wasm and the box agent.
Reuse the repository's domain-separated signing/codec patterns. Sign exact
encoded bytes; do not sign JSON reconstructed differently by each endpoint.
Every signed envelope includes protocol/domain, fleet, sender, audience,
operation, message ID, sender/enrolment epoch, sequence and payload digest.

- A box session authenticates a challenge bound to its identity and session.
  A copied box key can impersonate that box; it cannot mint another identity.
- Persist monotonic sequences for mutations and assignment acknowledgements.
  A replay with the same ID and payload returns the recorded outcome; the
  same ID with different bytes is refused. Time windows alone are not replay
  protection and restarting a Worker must not reopen old requests.
- A plan names the exact box, contract digest, release, assignment generation,
  reservations and grants. The agent retains its accepted high-water marks
  across process restarts. Another box or an obsolete generation cannot use
  that plan at a conforming receiver.
- Keep read/report/submission/admin endpoints separate. Bound frame size,
  collection size and work per request. Unknown senders must not allocate
  durable replay rows before admission.
- Give event subscriptions only the caller's permitted view. A scheduler
  inspection endpoint must not expose the fleet's private jobs or grants.

## Placement and capacity

Reconcile on admitted inventory changes, readiness/failure changes, demand,
job arrival, departure/revocation and scheduled deadlines. Reconciliation
must be deterministic for the same state and observations.

1. Select the admitted contract/release and verify all authorizations.
2. Filter candidates by lifecycle, protocol compatibility, required resource
   capabilities, data eligibility and ready dependencies. A label never
   substitutes for a grant. Exclude departing/revoked boxes immediately.
3. Subtract reservations and OS/essential-service headroom before admitting
   new work. Unacknowledged assignments still consume reservations.
4. Prefer preserving healthy placements, then data locality and available
   capacity. Use a stable ID tie-breaker. The controller has no homes:
   services spread over homes are placed by boxes and devices
   ([addresses.md](addresses.md), Copies across homes).
5. Atomically reserve all requirements and create the assignment, or queue
   with a specific unsatisfied requirement. Never partially reserve a job.

For `replicated` services, default to two active copies, spread across homes
where possible (by the boxes, as above), and permit one with a visible degraded-redundancy status.
For `per_box`, run one on each participating eligible box. A job is one
logical execution with numbered attempts; it is not automatically duplicated
to satisfy the replica default. A singleton may overlap computation only if
its effects are fenced at their actual destination.

Each service provides a demand adapter. Use trusted ingress/client demand
where available; box reports alone can request capacity but cannot expand
permissions or unlimited fleet allocations. Initial scale target is bounded
by the contract's minimum/maximum and estimated demand per ready instance.
Hold excess capacity through a five-minute low-demand window before ordinary
scale-down. Replacing lost capacity is not delayed by scale-down cooldown.
Never reclaim capacity by routinely killing a CI job.

Admission headroom is a declared resource reservation derived from existing
OS/service requirements and measured peaks, with conservative estimates for
unknown jobs. Make those estimates observable and adjustable; do not invent
blanket hard memory caps or new user quotas. If no service-specific demand
adapter exists, use its declared replica baseline and report that autoscaling
is unavailable rather than guessing from a process CPU reading.

Named resources cover phones, GPUs, licenses and other future needs. An
entitlement grant specifies scope, target restrictions and allowed concurrent
uses without storing its product key. Do not assume a license transfers when
a box fails. Logical reservations do not prove a hostile host stopped using
a physical resource: uncertain exclusive resources stay reserved until an
external enforcement point revokes them or release is established. Report
this uncertainty instead of silently double-allocating.

## Health, failure and reconnection

Distinguish session reachability, process liveness, verified readiness,
resource pressure and release-regression evidence. A box's claimed release
is not attestation that it actually runs that release.

Failure-detection defaults (since the 2026-12-09 budget audit): a 120-second
report on an established hibernatable connection; after 300 seconds without
one mark the box suspect; after 360 seconds without contact allow replacement subject to overlap and
fencing rules. These are tunable engineering defaults, conditional on the
traffic budget below. Immediately route around an endpoint whose actual
service requests fail; do not wait for replacement to start using an already
ready replica. Departure/revocation has no heartbeat grace.

Missing observations during controller restart or a fleet-wide connectivity
incident do not count as individual box failure. Pause mass replacement,
re-establish sessions and allow at least the failure-detection window before
acting on old observations. An asymmetric partition can still create two
executors; safety must come from effect enforcement, never perfect detection.

The cooperative agent starts installed service adapters, supervises them
locally and sends bounded readiness evidence. One that does not start or stop
is logged and tried again at the next turn; it holds up no other in the plan,
nor the reports. On reconnect it reports accepted
assignments and pending results before new work is admitted. Reconcile exact
assignment IDs, reclaim superseded authority and release only reservations
whose semantics permit it. Neither a report nor a heartbeat changes policy.

## Outages and fallback

Keep existing services and computation running if Cloudflare is unavailable.
Do not make a short coordination lease the lifetime of a CI process. Queue
bounded local progress/result references for later submission. New grants,
placement decisions and operations requiring fresh authority wait.

For an individual failed box, automatically start safe replacement work on
another eligible machine. Private CI uses only the user's hardware; with no
eligible target it waits. Known checkpoints may resume only when the executor
validates their format, provenance and compatibility. Otherwise restart the
safe unit of work. Do not claim every arbitrary workflow can checkpoint.

Use these effect classes, with conservative defaults for arbitrary workflows:

| Class | Retry and acceptance |
| --- | --- |
| Computation with no external effects | May run again; accept a result only under the job's verification and current-attempt rules |
| Effect with enforced idempotency | Retry the same operation key; the destination returns its recorded outcome |
| Exclusive mutable operation | Destination checks authenticated assignment epoch and authorized operation before commit |
| Unclassified or non-repeatable effect | If outcome is unknown, hold it for reconciliation/user resolution; never blindly repeat |

An arbitrary shell step may have effects even if called `build` or `test`.
Classifications require an enforceable executor/adapter boundary or declared
workflow semantics; a step name is insufficient. Where a credential gives
direct access to an external system that lacks fencing/idempotency, the
controller cannot promise exactly-once effects. Keep that limitation visible.

Result submission names job, attempt, assignment generation and output
digest. Transactionally accept at most one result for the logical job under
the service's verifier; duplicate submissions return the same outcome. A
stale attempt cannot overwrite an accepted result. Any external publication
uses an outbox/idempotent recipient or the unknown-outcome path above.

For fenced effects, the receiver durably advances its current epoch before
the replacement is allowed to commit. It verifies authenticated scope and
epoch; a worker cannot supply an arbitrary larger integer. There must be no
alternate path bypassing the receiver. This is conditional enforcement at
the actual destination, not an assertion that a hostile executor stopped.

## Routing and existing services

Use per-box tunnel credentials; no box receives another tunnel's credential
or a zone-wide provisioning token. A trusted Cloudflare route adapter uses
only admitted ready endpoints, with its management credentials held there.
First reconcile existing routing; never quietly replace the public site or
private app architecture. Request retry is safe only for reads or operations
with the required idempotency semantics. Streamed/partial responses require
client recovery, not appending bytes from an unrelated replica.

- Storage remains a per-box service with its existing piece placement,
  repair, owner-signed keep records and lying-Worker defenses. Controller
  removal/replacement cannot directly authorize piece deletion.
- Mail fetchers preserve the hold's durable-receipt requirements and operate
  on sealed messages. An additional fetcher is not proof of a durable copy.
- Git readiness includes required repository data and valid signed state.
  Preserve local app rendering. Do not label an unverified public API result
  author-authenticated merely because it came from a ready endpoint.
- CI uses the contract/attempt interfaces above. The executor described in
  ci.md is a dependency, not assumed implemented by a scheduler interface.
- Rollouts remain governed by the signed release/rollback machinery. A
  scheduler cannot override a whole-rollout pause, authorize a downgrade or
  admit a withdrawn release. Serious release regressions pause the rollout
  and alert admins; ordinary service recovery follows compatible policy.

## Privacy and admission integration

Decided with David 2026-12-06. The controller keeps no account-to-box list.
A box joins by a code shown on its screen and claimed by a member's device;
the controller checks that device against the names log and keeps only the
box's key, the owner's per-box control key and the ownership record sealed
to each current admin (accounts.md, Ownership and moderation). Live traffic
is not hidden: the request that adds a box comes from a named device.

Private CI never passes through placement: the owner's app sends it straight
to the owner's own boxes, which check the owner's control key. Public CI is
named and counted per account and month (ci.md, Where jobs run). There is no
anonymous token, transport or proof.

Existing pinned fleet identities can exercise public service placement
without waiting for new enrolment. Test-only eligibility fixtures must be
unreachable in production builds/configuration. The acceptance report must
separate implemented public placement from unfinished privacy integrations.

## Quotas, overload and controller recovery

No paid service is selected by this design. Before deployment, calculate
Worker/DO requests, incoming WebSocket messages, alarm calls, active duration,
storage reads/writes and indexed-row costs at the intended fleet size. Include
normal operation, reconnect storms, failures and hostile admitted boxes.
Do not claim the free tier supports an arbitrary fleet.

Use hibernatable sessions, bounded per-box ingress, coalesced observations,
batched reconciliation and bounded event history. Persist safety-relevant
changes before acknowledgement; persist volatile health summaries only as
needed, and treat lost observations as unknown after restart. Do not throttle
admin revocation behind bulk telemetry. Excess reports may be dropped without
dropping existing assignments. Quota exhaustion enters the outage behavior;
it must not start mass replacement or grant emergency privileges.

Keep versioned schemas and migrations. Never restore a controller backup as
if old generations were current. Recovery must establish a new authenticated
authority epoch and reconcile destination/client high-water marks before new
exclusive commits. If it cannot establish freshness, keep computation running
but hold new authority. Recovery is not a reset of bans or withdrawals.

## Required proofs and independent review

David explicitly requires extending affected Lean proofs and proving critical
new infrastructure, not relying on happy-path tests. Follow
[the repository proof workflow](../internal/proofs.md). Maintain both a
protocol/state-machine model and proofs over the actual pure Rust functions
extracted by Charon/Aeneas. The deployed Wasm adapter must use those functions.

| Obligation | Required statement |
| --- | --- |
| Authority confinement | Accepted transitions cannot manufacture user/admin/release authority; box events affect only their authenticated scope |
| Feasible placement | Every admitted assignment satisfies hard eligibility and schema constraints; preference ranking cannot bypass them |
| Resource accounting | Atomic admission preserves declared capacity and named-resource bounds; retries/crashes cannot reserve twice |
| Generation monotonicity | Replays, reconnects and state recovery never lower accepted epochs or restore revoked authority |
| Commit fencing | Under the stated receiver enforcement, an obsolete or wrong-scope assignment cannot commit |
| Result acceptance | At most one accepted logical job result; stale/duplicate attempts cannot replace it |
| Outage safety | Loss of coordinator reachability introduces no new authority and does not itself cancel existing computation |
| Recovery/departure | Excluded boxes receive no new assignments; replacement respects eligibility and effect rules |
| Storage preservation | Integration retains the existing keep/repair/cleanup invariants; a plan/receipt is insufficient to delete data |
| Progress | With stable eligible capacity, fair reconciliation and eventual communication, admitted queued work progresses; no unconditional liveness under hostile silence |

Model arbitrary box reports, reordering, duplication, partitions, controller
restarts and conflicting attempts. Model a malicious controller for the
client-enforced authority/data guarantees; do not assume controller honesty
to prove protection from controller compromise. Reserve controller honesty
and destination durability as explicit hypotheses where those are necessary.

Do not hide the desired conclusion in an `authorized` or `honest` premise.
Prove how checked grants establish eligibility, and identify cryptographic,
persistence, clock, runtime and external-service assumptions. Abstract
signature unforgeability as a stated cryptographic boundary, not a new Lean
axiom that bypasses the repository audit. Physical retention, host execution
honesty and absence of all simultaneous failures are not claimed guarantees.

For changed extracted cores: regenerate from the exact committed Rust, update
source manifests and affected theorems, and run the source-current checks.
Add new proof targets, extraction and CI path triggers for the control core.
Audit headline theorems: only `propext`, `Classical.choice` and `Quot.sound`
are allowed; no `sorryAx`, added axioms or hand-edited generated function
bodies. Do not weaken an existing theorem merely to make an integration pass.

The parent reviewer must separately trace deployed calls to proved functions,
inspect assumptions and challenge invariants with counterexample schedules.
The implementation report must map every claim to its theorem, extracted
source revision and integration test, with uncovered boundaries listed.
Passing a model proof is not evidence that IO/glue/cryptography is verified.

## Implementation sequence and acceptance

1. Add pure types, deterministic placement/reservation/attempt transitions,
   the Lean model and extracted-core proofs together. Cover unknown schemas,
   arithmetic boundaries, insufficient capacity and restart/replay schedules.
2. Add the Cloudflare adapter, durable transactions/outbox and signed protocol.
   Exercise the actual Worker adapter with crash injection, duplicate events,
   alarms, stale epochs, malformed reports and quota failure simulations.
3. Add the cooperative box agent and one real repository service adapter,
   plus routing/readiness integration. Use an isolated multi-box VM test:
   run, lose a box, serve from a ready replica, replace and safely reconnect.
4. Integrate the other existing service adapters and owner-scoped job/CI
   interfaces as their prerequisites become available. Never call a stubbed
   authorization adapter, a toy model or a fixture-only executor complete.
5. Validate controller outage/restart with long-running work, normal scaling
   without CI interruption, constrained-resource contention, unknown effects,
   signed rollout pause/withdrawal integration and privacy-safe diagnostics.

Coordinate ownership of shared release/alerts/proof registration files with
the fleet implementation agent. Work in an isolated branch; do not deploy,
merge main or publish releases as part of this implementation assignment.
Run heavy Rust/Lean/Nix work only through the existing memory-capped build
helpers and bounded parallelism alongside Claude's work.

Completion requires the real enabled path, relevant Rust/Worker/VM tests,
Lean models, extracted-code proofs, source-current checks and axiom audits.
Document disabled integrations honestly. Infrastructure or extraction failures
are blockers to investigate, not permission to ship with a false proof claim.
