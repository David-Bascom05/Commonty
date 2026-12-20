# Control plane

Status: implementation specification, 2026-12-06; not yet implemented.
This page records the required behavior. The [protocol and proof plan](control-plane-protocol.md)
defines state, transitions, integration boundaries and acceptance criteria.
The box lifecycle and rollout work in [os.md](os.md) is already assigned
for implementation; a general service scheduler is a separate addition.

The [prior-art review](control-plane-research.md) compares BOINC, Storj,
Nomad, Kubernetes and HTCondor. It supports separating trusted coordination
from untrusted execution, but identifies unresolved output-integrity,
fencing and controller-availability requirements. Cloudflare is the only
partially trusted infrastructure. The selected controller is a Cloudflare
Worker with a SQLite Durable Object per fleet. Integration prerequisites
are explicit in the protocol; they are not additional product questions.

The [source review](../internal/security-review-2026-12-06.md) maps the actual
app, account, storage, ownership and Worker boundaries and records targeted
checks. Preserve those mechanisms when extending coordination; the general
scheduler is not a replacement for their signed authorization and validation.

## Purpose

Decide which services run, how many instances are needed, which boxes run
them and how service continues when an instance or box fails. Coordinate
with existing storage repair, account authorization, releases and alerts;
do not give a scheduler arbitrary shell access or permission to replace
signed software.

## Agreed behavior

- Services are implemented by contributing code to the Commonty repository
  and shipped through its signed releases. Neither admins nor members
  create or upload service implementations through the control plane.
  Admins manage policy and rollout of that repository-defined software.
  Member CI workflows are workloads of the CI service, not a mechanism for
  registering arbitrary fleet services.
- Placement and instance counts are automatic, using each service's
  declared requirements and observed demand.
- For services supporting multiple active copies, the default is at least
  two active instances, on different homes when eligible capacity exists.
  Decided by David on 2026-12-19 ([addresses.md](addresses.md), Copies
  across homes): what is spread over homes is placed by boxes and devices
  from the reach book and the homes they compute, never by the controller,
  so Cloudflare never learns where copies are. Copies talk box to box,
  every box is a front door for public sites, and the controller keeps no
  home for any box.
  Scale beyond that with demand. This is a service-specific default, not
  two copies of every daemon or two machines for every CI job.
- Operate on one box when that is all that is available. Report reduced
  redundancy accurately; two boxes in one home do not provide two homes'
  independence.
- Requirements must express unusual needs as well as CPU, memory and disk:
  for example a Windows product key or licensed environment, an attached
  phone, a GPU, KVM, particular software, or access to an authorized secret.
- Private CI runs on the user's own hardware, reaffirmed by David on
  2026-12-06. This is a workload-placement rule, not fleet authority or a
  trusted-server class. If no eligible owned hardware is available, queue
  the job; private work and secrets never move to another owner's hardware
  merely because the preferred box is unavailable ([ci.md](ci.md)).
- Departure notices and bans immediately exclude boxes from new placement
  and trigger recovery. Continued availability of the departing box is
  never a prerequisite ([os.md](os.md), Removing a box).
- Interrupting a running CI job for resource pressure is an emergency
  measure only. David explicitly requires that this not become a frequent
  cost of normal operation. Ordinary load changes, scaling, rebalancing or
  making room for another job do not justify killing a running job.

## Capacity and running jobs

Decided with David 2026-12-06: preserve running CI jobs unless interruption
is genuinely necessary to protect the box or essential services.

- Prevent overload at admission: account for already committed work,
  realistic job needs and headroom for the OS, storage and interactive
  services. Learn from observed peaks and estimation errors. These are
  placement/admission decisions, not new user quotas or blanket hard
  per-service memory caps.
- When capacity tightens, stop admitting new jobs to the affected box;
  queue or place them on other eligible hardware. Scale or route interactive
  work to healthy ready instances where that can relieve pressure safely.
  Allow running jobs to finish rather than moving them for balance alone.
- Interrupt only when the remaining alternatives cannot protect the box or
  essential services in time. The existing OS emergency memory protections
  remain available and are not disabled while the scheduler deliberates.
  A high utilization reading alone is not an emergency.
- If interruption is unavoidable, minimize lost work using available
  checkpoint/retry information. Record the reason and progress lost, show
  the interruption to the member, and retry only as the job's side effects
  permit; never silently duplicate a deploy or other external operation.
- Track interruptions by cause and box. Repeated resource-pressure
  interruptions are a capacity/admission failure to investigate and alert
  admins about, not evidence that routine preemption works as intended.
- Abuse bans, explicit cancellation and physical disappearance are separate
  causes; emergency-only resource preemption does not weaken those rules.

## Controller authority and hostile boxes

Boxes and devices may hold direct connections to one another for traffic
([transport](transport.md)): transport only. A connection proves a key,
which is checked against the signed records; it grants nothing, and no box is
trusted because of one.

David's requirement: a malicious device must not gain control of the fleet.
Every server is untrusted, including David's and other admins' servers,
even when it claims to run an approved image. Cloudflare is the only
partially trusted infrastructure. Ownership never grants a server authority
over the fleet or makes its execution trustworthy. A physical owner controls the machine; a signed report
proves which identity sent it, not that its health or capacity claims are
true.

- A box's credential authorizes only its own narrowly scoped reports and
  assigned work. It is not an admin, controller, release-signing or fleet
  provisioning credential. Joining more boxes never creates voting power
  to appoint a controller or change the trust root.
- Placement is not permission to access secrets or private data. The
  relevant authority must independently check target eligibility and issue
  only the scoped grants needed by that authorized instance or job.
- Boxes validate commands against signed installed service contracts and
  current authority. A plan cannot change admin membership, publish code,
  bypass a ban or grant an arbitrary shell command.
- Validate and bound reports and requests from hostile boxes. Cross-check
  service readiness where possible; false metrics must not become new
  privileges. Define availability/denial-of-service limits separately from
  authorization guarantees.

Selected with David: Cloudflare hosts scheduling/coordination. Implement it
with a Worker and Durable Objects alongside existing Workers. This is
not blanket trust in Cloudflare: specify the particular decisions it may
make and preserve client verification of signed authority and encrypted data.
Keep user/admin signing and release keys on their authorized client/signing
devices, never on fleet servers. Cloudflare administration/deployment
compromise and outage remain explicit threats with bounded consequences.

There is no self-hosted trusted-controller alternative and no trusted-box
flag, including for David's hardware. A controller outage must not promote
a worker. Specify which existing work continues and which exclusive
operations stop when their grants expire.

### Cloudflare outages

Decided with David: keep existing services and CI work running when Cloudflare
is unreachable. Continue operations within their existing authorization;
save computation progress and results locally for later submission. Do not
kill jobs or replace their assignments just because the coordinator cannot
be reached. New assignments, permission changes and operations requiring
fresh coordination wait. No outage grants additional authority.

Separate permission to continue computation from permission to commit an
exclusive or externally visible effect. Reconnection reconciles attempts
and current authority before accepting those effects. If an individual worker
disappears, retry work automatically when safe, on another eligible machine;
private CI queues if no owned machine is available. Never blindly repeat an
external effect with an unknown outcome. These are fallback requirements,
not further product decisions.
Keeping processes running does not promise connectivity through unavailable
Cloudflare tunnels/relays. Define operation-specific freshness and expiry
without making a routine controller heartbeat a process-liveness requirement.

### Acceptance and service trust boundaries

Required security boundaries, implemented through the protocol:

- Every service contract identifies what a hostile host can read, forge or
  disrupt, and who verifies its output. Separate encrypted/verifiable work,
  private execution on the user's own hardware and narrowly scoped
  Cloudflare operations. Private CI placement is settled; it does not
  make that server an authority over other users or the fleet. Ordinary
  container/VM isolation does not hide plaintext from its host.
- Enforce authorization at trusted recipients as well as cooperative
  workers. A malicious box can ignore stop/delete commands. Expiry and
  revocation must affect grants, routes and accepted writes externally.
- Two replicas improve availability but do not prove integrity. Multiple
  devices do not establish independent owners or honest execution. A signed
  worker result identifies its sender; release acceptance needs its own
  verification policy; ownership of the executing server is not evidence.
- Preserve the already-selected app boundary ([app.md](app.md)): sign-in
  and private data use installed app code in its own window. The browser
  site is public and has no sign-in. Box responses are data, not executable
  app code. Do not reopen private webpage code delivery as an unresolved
  architecture choice; distinguish public-data integrity from private-key
  confidentiality when reviewing readers.
- A fencing number must be part of an authenticated, scoped grant checked
  by the trusted destination. Expiring a scheduler lease alone cannot stop
  a stale host committing writes or repeating an external side effect.
- Define revocation freshness during partitions. Existing authorized work
  may continue only within its stated limits; offline indefinite authority
  cannot also promise immediate global revocation.

Placement keeps no ownership directory (accounts.md, Ownership and
moderation, decided with David 2026-12-06): private CI goes from the owner's
app straight to the owner's own boxes, never through placement, and public
CI is placed on any box, counted per account (ci.md).

## Joining codes

A box joins by a code it shows on its screen; the control Worker hands it out
and a member's device claims it (os.md, Joining). Codes waiting to be claimed
are capped at four per address (an IPv4 address or an IPv6 /64), sixteen per
network (an IPv4 /24 or an IPv6 /48) and 1024 in all. Past any cap a request
is refused, and nobody's code is ever taken away to make room.

Accepted trade-off (2026-12-07): someone with many networks can fill the table
for the ten minutes a code lasts, and a real box asking then is refused; it
simply asks again later. Evicting other sources' codes was rejected, because
it lets a busy attacker take away a box's code while its owner is typing it.

## Requirement model to implement

Each repository-defined service declares requirements in a structured
description versioned with its implementation. A job may request capabilities
only within the schema and permissions its service exposes; it cannot add
trusted scheduler requirements or new service implementations itself.
Use extensible requirement types, with explicit semantics, rather than
adding a special scheduler branch for each service or storing executable
commands in arbitrary labels. Separate:

| Kind | Examples | What placement must establish |
| --- | --- | --- |
| Capacity | CPU, RAM, scratch disk | Enough usable capacity and headroom |
| Capability | Architecture, KVM, GPU API, Windows environment | The target supports the requirement |
| Attached resource | Phone, hardware security device | The resource is present on that box and available |
| Entitlement | Authorized Windows or commercial-tool runner | The workload may use that environment under its configured entitlement |
| Credential | Product key, signing credential, deployment secret | The target is authorized to obtain/use the referenced credential |
| Data and trust | Repository access, owner-only hardware, ready replica | The instance may access its data and can serve it correctly |

Capabilities may be observed; authority must come from the appropriate
owner/admin grant, not a box claiming a label. A product-key string alone
does not establish entitlement. The actual Windows licensing policy is
still an open item in ci.md; this design does not decide its terms.

Placement carries opaque credential/entitlement references and eligibility,
never plaintext keys in needs files, plans, public box facts or logs. Deliver
a credential separately only to the selected authorized execution context.
Use protected operations in place of exporting a secret where supported.
Scope, expiry and revocation follow the job/service and its authority.

Resources may be tied to one box, reusable, or have a declared number of
concurrent uses. Reserve constrained resources together with the job's
other requirements; do not double-allocate a phone or a licensed execution
slot. A failed box does not imply its entitlement or credential can transfer
elsewhere. When no eligible target exists, report the specific unsatisfied
requirement and wait rather than weaken the requirement.

## Adding services over time

Adding a service is a code contribution, with its NixOS integration,
declarative service contract, health/readiness checks, state/recovery adapter
and tests in the repository. The release binds a contract to the software
that implements it. Keep common scheduling decisions generic so ordinary
service additions do not require editing the scheduler itself; genuinely
new runtime/resource semantics may require a reviewed adapter or scheduler
extension in the same repository.

Contracts cover execution mode (continuous, scheduled, on demand or a finite
job), requirements, allowed placement, dependencies, readiness, health,
scaling bounds/signals, data access and recovery, overlap/exclusive-write
rules, stopping and update/rollback compatibility. Dependencies must be
explicit and checked for cycles; a running dependency is not necessarily a
ready one.

Version the schemas and supported capabilities. A box must refuse an
unknown required field/capability instead of ignoring it. Mixed releases
may coexist during rollout: the controller assigns only contracts a box's
installed signed software understands and can execute. Configuration or a
plan cannot smuggle in an arbitrary command or fetch unsigned service code.

This is not a member application-hosting platform or an admin-uploadable
plugin marketplace. Any future product with those capabilities would itself
need a separate repository contribution and design; it is not assumed here.

## Existing service contracts

These are implementation constraints, not a universal replica policy:

- Storage runs on every box and is not placed (David, 2026-12-07): its
  own layer already places and repairs encrypted pieces. Starting another process does not create a
  durable replacement for missing pieces ([storage.md](storage.md)).
- Public Git serves local repository copies and a local index. A new process
  is not a ready replica until it has the required data and valid signed
  repository state. The current implementation can serve older tips on a
  box that missed a push ([git.md](git.md)).
- Mail fetchers are placed by the boxes (David, 2026-12-07; by boxes since
  2026-12-19, [addresses.md](addresses.md)): at least two
  fetchers on different homes where possible, reaching the hold through a
  front box, one when only one box exists,
  reported as reduced redundancy, moved on box loss. Fetchers take sealed
  messages from the Worker's hold; placement preserves the durable-receipt
  conditions before the hold acknowledges and drops a message
  ([email.md](email.md)).
- CI jobs have finite lifetimes, per-job authority and sometimes external
  side effects. A lease alone does not prove execution happens exactly once;
  distinguish attempts, accepting a result once and safe retry of effects.
- Users, unlock, alerts and other Workers currently live on Cloudflare.
  Their availability and that of the controller are separate from replicas
  of a service running on boxes ([cloudflare.md](cloudflare.md)).

## Recovery contract

- Route traffic only to ready, authorized instances. Remove failed
  endpoints and use healthy instances while replacement happens.
- Local supervision restarts a failed process; the controller replaces
  missing capacity on another eligible box when needed. Define failure
  detection, backoff and stabilization so brief outages do not move
  everything repeatedly.
- Each service states how replacement obtains its data, when it is ready,
  whether overlapping instances are safe and how stale writers lose
  authority. Prevent two partitioned instances committing exclusive work;
  a timeout alone is not proof that the old instance stopped.
- Ordinary service recovery does not publish a release, undo an admin's
  rollout pause, restore a banned box or disclose ownership. A serious
  release regression follows the whole-rollout pause and alert policy in
  os.md.

## Implementation and outstanding integrations

No additional routine fallback approval is needed. Use the state machine,
defaults, implementation sequence and proof obligations in
[control-plane-protocol.md](control-plane-protocol.md). Tune engineering
parameters from tests and measured operation, keeping the agreed semantics.

Some adjacent systems remain unfinished: privacy-preserving joined-box
admission and owner eligibility, the account-admin authority bridge, and the
CI executor itself. Specify and test their interfaces now. Fail closed when
an authorization proof is unavailable; never replace it with plaintext owner
labels, a trusted-server flag, or a self-asserted capability. Report these
dependencies separately from completed scheduler functionality.

## Checks required before relying on it

Test placement constraints, home separation, one-box operation, missing
credentials/devices/entitlements, constrained-resource contention and
revocation. Simulate partitions, stale plans, duplicate job attempts,
departing boxes, return after replacement and a controller outage. Verify
service data/readiness and side-effect behavior, not just process counts.
Test sustained normal load and ordinary scaling without CI interruption,
underestimated jobs and sudden pressure handled by admission backoff, and
the emergency path when interruption is unavoidable.
Include hostile-worker tests for false results/health, self-assigned trust,
credential copying, command replay, stale commits and public response
tampering. Budget and test controller load, reconnect storms, rate limits
and hosting-quota exhaustion before selecting its Cloudflare implementation.
No test or proof should claim guarantees beyond its stated trust and
availability assumptions.
