# Control-plane implementation and verification

What runs, as of 2026-12-07. The design is in
[../design/control-plane.md](../design/control-plane.md) and its
[protocol](../design/control-plane-protocol.md).

## Actual path

The controller is the `commonty-controller` Worker (`core/control/worker`, Rust
built to Wasm) at fleet.json's `controlUrl`, with one SQLite Durable Object named
`fleet`. Its state is normalized into content-addressed records under one
manifest (`durable.rs`); every transition runs on a clone and is published at
once. The cron every five minutes re-arms its alarm.

Boxes enter it two ways:

- **Pinned**: an admin lists the box in the Worker's `DEPLOYMENT` (`pins`: id,
  key, epoch, name, capacity, headroom, and the box's origins per service). A pin
  added later counts from the next request (`Deployment::pin`); one that does not
  read is passed over. A pin never moves an id to another key, and never brings
  back a box that was taken out (revoked, departed, banned): those are kept as
  tombstones (`Engine::excluded`) after the node itself is forgotten.
- **Joined**: a box shows a code on its console, a member's app claims it
  (`pair-claim`), and the box registers itself (`box-register`).

Either way the box says which signed OS release it runs: it sends the release
file and signature the updater kept (`/var/lib/commonty/update/newest.json`)
and its installed `contracts.json` (`box-release`, or inside `box-register`).
The controller checks the release keys' signature, that the release names this
box and binds these contracts, and records that box's release. Each box has its
own floor (a box never goes back below what it ran); a service's contract only
moves forward, so a box still on an older release runs nothing of that service
until it takes the current one. No Worker redeploy is needed for an OS release.

The box agent (`core/control/agent`, `os/services/control`) is on wherever
fleet.json names a controller and the box stores. Its first start makes its key
(`/data/control/box-key`) and journal; a journal lost later is not made again
(the box needs a new epoch). It keeps one outbound WebSocket, reports every 30
seconds, verifies each signed plan against its installed contracts and release,
and starts or stops the fixed units (`commonty-git`, `commonty-mail`; storage runs
on every box, starts at boot and is never stopped). With the controller away it applies its last plan.

Public sites: `DEPLOYMENT.sites` maps a host name to a service. `git.<domain>`
is a custom domain of the controller Worker, and its requests go to the ready
instances of public Git (`/v2/route/1/...`): those the alarm's probes found
ready, rotated; one not yet found ready is probed first. Each box's own origin
is `git-<box>.<domain>`, an ingress of the box's own tunnel (`commonty tunnel
add`), which also carries SSH behind Access.

## Admin orders

A current account admin orders the controller with the client operation
`admin` (`admin.rs`): an `AdminCommand` signed by one of the admin's devices,
its `scope` the digest of the exact action (`admin::scope`), checked against
the names log the Worker replays just before (`verify_admin`): a current
admin, a device that still speaks for that account with grant power, fresh
(30 seconds), naming no more of the log than was read, and a sequence above
that admin's last. With the names log away the order is refused. Actions:
pause or resume a release's rollout (no new placement of its contracts),
withdraw a release (never undone), exclude a box for good (pinned or joined),
narrow a replicated service's instance bounds inside its contract (a later
contract that narrows them, or changes the mode, wins at once), named
resources and their grants, and reading back the last 128 orders.

A refused order answers a 4xx with a short reason code first: 400
`bad-order` or `wrong-action`, 403 `not-admin`, `not-speaker`, `not-signer`
or `refused`, 404 `no-such-release`, `no-such-box` or `no-such-service`, 409
`stale-sequence`, `expired`, `names-log-ahead` or `not-paused`, 422
`outside-contract` or `resource`; 503 `names-log-unavailable` or
`names-log-behind` to try again. An unsigned or expired client request is a
401. A 500 is a fault. The app's admin orders now stand 25 seconds: the
names-log check takes orders of at most 30 (they stood 60, so every one was
refused as stale).

## Owners' requests

Joined boxes' owner requests (`box-status`, `box-owner`, `job-send`,
`job-status`) are signed with the per-box key the app made at joining and
carry a proof (`owner.rs`): one of the owning account's current devices
signs the fleet, box, per-box key, account and this request's challenge.
The controller checks the device against the names log it just read, that
the account may still do it (sending jobs and resuming need good standing;
reading and pausing or retiring only that the account exists), and that the
tag it keeps beside the box is that account's; then forgets the account.
Any of the owner's devices can act, not only the one that added the box. No
proof, a device that does not speak for the account, another account, or the
names log away: refused (400 `proof-required`, 403 `not-speaker`,
`not-owner`, `not-allowed`, 503 `names-log-unavailable`).

## Mail

Mail is placed (David, 2026-12-07): the SealedMail contract is `Replicated`,
1 to 4 instances, two by default on different homes where it can, one when
only one box carries it. `commonty-mail` waits for its placement like Git;
when a box is lost its fetcher is placed on another box with the mail
service. The handover is safe by the hold's rules, not by timing: a box
keeps a message before acknowledging it, an acknowledgement is idempotent,
and the hold drops a message only once two of the member's named fetchers
acknowledged it, so a fetcher stopped between keeping and acknowledging
leaves a copy and the message stays in the hold; the member's index takes
each message id once, however many boxes kept it
(`core/mail/box/tests/round.rs`,
`mail_moved_to_another_box_loses_nothing_and_delivers_each_message_once`). A
box placed for mail fetches only for the members its `mail-accounts` secret
names and only once a member's hold names its key among the fetchers.

A replicated service on fewer boxes, or homes, than it should says so in its
queued reason (`reduced redundancy: 1 of 2 instances (...)`, `reduced
redundancy: every instance in one home`); admins read every service's
instances, homes and reasons with the admin order `Status`.

## Requirements

A service contract (`requirements`) or a public job (`needs`) names what it
needs of a box beyond CPU, memory and disk (`protocol::Requirement`):

- `Capability`: in the box's signed release catalog (software, CI images),
  or one of the fixed names its observations give: `kvm`, `gpu`,
  `gpu:<amd|intel|nvidia|other>`, `windows-licence`. An observation never
  names software or a grant.
- `Device(AndroidPhone)`: a phone attached with USB debugging, reserved whole
  as a named resource tied to its box while the work holds it; the box's own
  stop frees it (no other box could use it), a lost box's stays held.
- `Entitlement(reference)`: a member's confirmed Windows licence edition
  (`entitlement.rs`): an attestation (account, kind, edition, time) one of
  the account's devices signs, with no admin approval, checked against the
  names log when given (refused with the log away) and kept as signed. It
  counts only while its device is a current way of the account with grant
  power and the account may submit jobs; each names-log advance drops those
  that no longer check, and the member takes one back with
  `entitlement-revoke`. Only that account's jobs may name it. The box must
  have a licence in its firmware, a known edition no higher than the
  member's, and its one Windows slot free.
- `Credential(resource)`: a named resource with a grant naming this job and
  box (`resources.rs`); it is also listed in `named` with its grant.

Service contracts may ask only capabilities and devices: placement never
grants a secret. When no box meets a need, the job or service waits and its
queued reason says which (`needs kvm`, `the box's one Windows slot is in
use`, ...).

Boxes report what they see in every report (`observed`), from sysfs only
(`core/control/agent/src/observe.rs`): KVM loaded, GPU vendors, the MSDM
table's presence (never the key), the edition the CI executor writes to
`/var/lib/commonty-ci/windows-edition` once a guest activated, and attached
phones as digests of the box key and serial. A report whose observations
changed takes the durable path; unchanged ones stay heartbeats.

## Deploying

`nix build .#control-worker`, then `core/control/worker/deploy.sh <account>
<token file> <result>`, which keeps every binding (`DEPLOYMENT` included). It
names the upload (`VERSION`) and waits until the
Durable Object itself answers it at `/v2/version`. A Durable Object already
running keeps the code it started with until it restarts, and an upload's
restart can reach it a while later: a request sent at once could still meet
the old code. The controller's object is never idle (an alarm every 30
seconds, the boxes' sockets), and on 2026-12-07 it went on answering the old
upload for over four minutes, through two uploads, and took the third; that
is why a pin had seemed to need a second upload. The script uploads again if
the new version is not seen within two minutes, three times at most.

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

Still required before full protocol completion:

- Fleet-budget enforcement: sessions hibernate and idle heartbeats cost no
  state write, but no maximum supported fleet has been measured, and report
  floods from an admitted box need per-box rate budgets.
- Joined boxes' origins: registration expects
  `https://<key half>.<key half>.<box domain>`, two labels under the domain, which
  the free plan's certificate does not cover, and nothing makes their tunnels
  yet. Pinned boxes use one-label origins (`git-<box>.<domain>`).
- Readiness is "the service answers its health path", not "it has the newest
  signed data": git's `/api/v1/health` is 200 once it has looked through its
  store. A box that missed a push can serve an older tip.
- Demand-based scaling beyond the route counter. Admin orders and the
  Windows entitlement have no app screen yet; nothing writes the Windows
  edition until the CI executor activates a guest.
- Authenticated key/epoch rotation and a database restore protocol.
