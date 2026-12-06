# Control-plane implementation and verification

The current implementation is a **public-service vertical slice**, not completion
of `docs/design/control-plane-protocol.md`. Nothing is deployed by these changes.
The opt-in NixOS module is disabled by default. It can place the installed public
Git service across pinned box identities and recover it during a controller
outage. It does not provision or route public tunnels, run CI, or administer
accounts.

## Actual path

`core/control/worker/src/glue.rs` builds as Rust/Wasm with worker-rs 0.8.3.
`/exchange` forwards to one SQLite Durable Object named `fleet`. It bounds the
streamed body, verifies an Ed25519 report, loads the current snapshot, calls
`service::exchange`, and writes the snapshot before sending the signed reply.
There is no await between reading the snapshot and its single SQL commit; state,
reservations, replay journal, and reply outbox are one value. The DO output gate
and durable SQL semantics are IO assumptions, not Lean conclusions. A 1 MiB
snapshot limit fails before issuing a plan rather than dropping security state.
Normalizing the snapshot into indexed tables is required before increasing scale.

The same `commonty-control-core` used by that Wasm path is extracted with pinned
Charon/Aeneas. The Worker calls `eligible`, `reserve`, `issue`, `successor`,
`prefer`, and `lost` in its real admission/reconciliation path. It prefers
existing placements by retaining them; new placement prefers independent pinned
home observations, then stable box IDs. Pins are public device identities, not
account ownership or host trust. Reported release/capacity/health remain
untrusted observations: they cannot authorize private placement or executable
code. Capacity in pins must already subtract OS headroom.

The controller retains a retired box's reservation until that same authenticated
box acknowledges the stop. It replaces an individually missing box after the
failure/grace window if another eligible public box has capacity. A fleet-wide
incident persists reconnect grace; it does not mass-replace after the first
returning report. Unacknowledged assignments consume capacity. Exact request
retries return the saved signed reply; conflicting or older sequences fail.

`core/control/agent` is a separate outbound HTTPS process. It verifies controller,
fleet, audience, epoch, sequence, installed contract/release, and high-water
checks. It persists the desired plan and high water with file+directory fsync
before applying it. Recovery reapplies the durable plan through the fixed
`systemctl start|stop commonty-git.service` adapter. No command, executable,
credential value, or arbitrary unit name can be supplied by a plan. Network
failure does not stop the service. A journal write error reloads durable state
before the next cycle; a missing/corrupt journal fails closed. A changed installed
config requires an authenticated journal migration instead of reusing old plans.

## Provisioning boundary

The Worker requires public `PINNED_CONFIG` and a secret `CONTROLLER_SEED`.
`core/control/worker/wrangler.toml` deliberately has no deployed route or default
inventory. `Config` is strict and currently admits only the compiled
`public-git-v1` adapter and one service contract, with up to 16 requested replicas.
Use two replicas for the agreed default. Private contracts queue because no
verified owner eligibility bridge is present. Unknown schema fields and adapters
fail, rather than being ignored.

The box's authenticated installed configuration pins its own epoch, controller
key/epoch, release and contract digest. The controller cannot install or select
arbitrary code. The initial journal is created explicitly with
`commonty-control-agent init CONFIG JOURNAL KEY_FILE` after provisioning those
pins. The service never silently initializes a missing journal. Restoring an old
controller database is not an epoch-recovery procedure: authenticated fresh
controller/box pins and reconciliation are still required before new authority.

`os/services/control` requires Git installed and refuses Git's legacy shared
fleet tunnel token. Per-box tunnel provisioning/routing is not yet implemented;
this slice therefore manages the local service without exposing a new route.
Storage, owner keep/cleanup rules, account verification, UI and release updater
code are not changed.

## Proof/source/test traceability

All listed code theorems are over generated Rust semantics, not a handwritten
copy. `SOURCE_REV` and `SOURCE_HASHES`, the extraction script, CI path triggers,
`proofs-current`, and strict axiom audits register the new core. Generated bodies
are not edited. Model and code proof audits permit only `propext`,
`Classical.choice`, and `Quot.sound`.

| Property | Extracted Rust theorem / actual caller | Model / integration evidence |
| --- | --- | --- |
| Reservation conservation | `ControlCore.reserve_spec`, `issue_spec`; Worker `remaining`/`reconcile` | `Control.execution_conserved`; insufficient-capacity and loss/reservation tests |
| No generation overflow/reuse | `successor_spec`, `issue_spec`; Worker issuance/report sequence and agent sequence | native maximum-counter rejection; persistent replay tests |
| Private grant required | `private_requires_grant`; Worker eligibility and agent contract validation | `no_eligibility_no_reservation`; private queue and malicious-controller tests |
| Agent scope/high-water gate | `plan_allowed_spec`; agent `verify_plan` | signed wrong-audience, expired, conflicting/stale plan tests |
| Timeout/recovery safety | `lost_spec`, `incident_holds`; Worker `reconcile` | fleet incident, clock regression, single-box loss tests |
| Keep work on outage | model `outage_preserves_work` | durable journal reapply integration; real Git `control-vm` test (run status recorded separately) |
| Effect retry gate | `unknown_no_retry`, `fenced_requires_receipt` | foundational helper only; no production effect executor/receiver is wired yet |
| Logical result uniqueness | `acceptance_sticky`, `first_acceptance_spec`, `no_second_publication` | model `accepted_never_changes`; foundational helper only, not a production result-commit claim |
| Recipient fencing | model `stale_cannot_commit`, `fence_never_decreases`, `fence_preserves_committed_result` | no external recipient adapter shipped; no physical exactly-once claim |

The entire serde/SQL/scheduler loop, signature library, HTTP stack, filesystem,
systemd and release distribution are not extracted or proved. Honest scheduler
ledger invariants do not prove a hostile controller honest. The model's
recipient transition assumes authenticated scope and atomic effect+fence/commit
persistence; no existing recipient is represented as satisfying that assumption.
Signature unforgeability, correct installed pins, durable IO and cooperative
agent behavior are explicit assumptions. An untrusted host may ignore commands,
lie about health or capacity, lose data, or retain copied secrets. Client data
verification remains the existing storage/Git protocol's responsibility.

## Validation and remaining work

Native checks currently comprise 2 pure-core tests and 10 integrated
Worker/agent tests with real signatures and serialized crash/restart boundaries.
The Wasm target compiles. Extracted `ControlProofs` and `Control.Safety` compile
against the pinned cached Lean/Aeneas libraries; both dedicated audits pass with
only the three allowed axioms. Full-repository proof builds were not rerun.
`control-vm` uses the real Git service and real agent with a previously authorized
journal fixture and an unreachable controller; it does not masquerade a fixture
HTTP server as a real Worker runtime. Its GitHub/VM execution is a separate
check, not inferred from compilation.

Still required before full protocol completion:

- Hibernatable sessions and fleet-budget enforcement. This initial adapter polls
  every 30 seconds: roughly 2,880 requests per box per day, plus alarms and
  reconnects. It is not a free-tier scalability claim. No maximum supported fleet
  has been established. Authenticated report floods also need session/rate budgets.
- Real per-box tunnel credentials, endpoint/data readiness verifier and route
  outbox integration. Failed routes, safe HTTP retries and streaming recovery
  remain unimplemented.
- Signed contract admission from the actual fleet release lifecycle, policy
  changes, demand metrics/scaling/cooldowns, diverse service modes, typed named
  devices/entitlements/credential references and emergency-only CI preemption.
  Current pins are bootstrap configuration; reports are not release admission.
- Current-account-admin authority, private eligibility/ownership correlation,
  enrolment revocation/departure and release withdrawal integration. No legacy
  SSH-admin labels, plaintext owner map or self-asserted grants substitute for
  these missing interfaces.
- Actual CI/job executor, result verifier/commit outbox, external recipient
  fencing/idempotency and unknown-effect holds. The proved helper/model alone
  does not enable these operations.
- Authenticated key/epoch rotation, database migration/restore protocol, watchdog
  rearm after a traffic-free alarm outage, normalized durable tables, full
  resource/budget stress tests and model/code proofs for additional transitions.
