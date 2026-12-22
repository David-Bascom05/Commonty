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
  tombstones (`Engine::excluded`) after the node itself is forgotten. Up to
  4096 are kept; past that the lowest-numbered go first, but never one of a box
  the deploy still pins (a forgotten one would let the pin put it back in
  placement, with work, data and public sites pointed at it). A box chooses its
  own number and a member can make exclusions by adding and removing boxes, so
  neither the number nor the name says which is oldest.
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
(the box needs a new epoch). It keeps one outbound WebSocket, reports every 120
seconds (suspect after 300 s silent, lost after 360 s), verifies each signed plan against its installed contracts and release,
and starts or stops the fixed units (`commonty-git`, `commonty-mail`; storage runs
on every box, starts at boot and is never stopped). With the controller away it applies its last plan. A new release's
configuration is taken at the agent's start (`v2::migrate_if_changed`), not
after the registration refresh: a refresh that fails (a release fetched but
not booted yet, a clock just after boot) left every plan refused as for
changed pins (seen on home2, 2026-12-08). A client request may come up to 30
seconds ahead of the controller's clock.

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

## Claiming boxes without a screen

Two ways a box becomes a member's with nothing typed on it and no admin step
(David, 2026-12-08); the code on the screen stays only as a fallback.

- **Claim by stick** (`ticket.rs`): the app makes a claim ticket in
  Settings, Developer settings, Install sticks: fleet, account, device, a
  random id, three days, the digest of a one-time secret, and optionally the
  box's key, signed by this device. The app keeps the ticket sealed and
  writes the ticket with its secret to `~/commonty-claim-<id>.json` (created
  new, 0600, in the member's home, never a shared temporary directory).
  `commonty stick --claim <file>` puts it on the stick (`/commonty-claim`);
  `commonty install` copies it into the box, root's alone
  (`/var/lib/commonty-claim/ticket.json`, 0600, directory 0700). The box's
  agent offers it (`ticket-offer`) with the secret: the controller checks the
  signature, that the box holds the secret (and is the bound box when the
  ticket names one), that the device speaks for a member who may take part,
  the expiry (at most seven days), that the id was never offered and the box
  is nobody's, and that the member holds no more waiting tickets than boxes
  it may still add (counted per account by a tag only the controller can
  make, and at most four a device); then it holds the claim for that device by id. The app,
  unlocked, asks for its claims (`ticket-pending`) and completes each
  (`ticket-claim`) with the ticket it signed, an ownership record sealed to
  every current admin and a key made for the box. Only that device, for that
  account, once, before the ticket expires. A box added by an unbound ticket
  is shown in the box list as "joined from your stick" with its key, and
  Retire. The agent deletes the ticket from the box once the box is someone's;
  the stick's copy (read-only ISO) is spent by then. The controller keeps the
  ticket's digest, box and device until it expires, not the account.
  The stick is a bearer credential with its secret: whoever installs a box
  from it first gets that box added (the first box wins), which the notice
  shows. Bound tickets (`bound`) are accepted by the controller and proved;
  the app makes unbound ones until the install runs through the app, which
  sees the box's key.
- **The fleet owner's pinned boxes**: the fleet owner's app (the names
  log's owner), unlocked, lists the pinned boxes nobody owns (`pin-unowned`)
  and claims each (`pin-claim`) the same way. Only the fleet owner's own
  device, only a pinned box with no owner.

Proved: `proofs/model/Control/Claim.lean` (only the secret's holder, and
only the bound box when bound, creates a pending claim; single use; expiry;
only the signing device and account complete; the pinned-box gate), and the gates
`ticket_offer_allowed`, `ticket_complete_allowed`, `pin_claim_allowed` in the
control core, extracted. Tested: `tests/fleet.rs` (claimed once by the app
that signed it, forged, altered, expired, overlong, owned box, banned member,
names log away, expiry while pending; the fleet owner's claim and nobody
else's). The installer itself is still the admin's `commonty install`; a box
installing itself from the stick waits for the generic installer (os.md,
One image for every box).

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

## Public CI minutes

A public job's minutes are reserved when it is placed (the hold, 30 by
default) and charged wall time: the controller's own window from the
execution start the subject's device asks for (`start`) to the box's final
report (`candidate` or `failed`, `job-report`), in started minutes, capped by
the hold; the box may report how long it ran (`ran_seconds`), which only
lowers the charge. The rest of the hold goes back when the result is
approved, or when the attempt ends without one: a job that never reports
pays the controller's window up to its end, capped by the hold (it paid the
whole hold before). Preparing never bills, and an attempt never started pays
nothing.

## Budget

Cloudflare's free plan per day: 100,000 Durable Object requests (incoming
WebSocket messages count 1 in 20), 100,000 SQLite rows written, 5 million
rows read, 13,000 GB-s of duration. What the controller spends, for a fleet
of N boxes on hibernated sockets:

Since 2026-12-09 (the quota outage) the alarm comes back in 30 seconds only
while there is work (jobs waiting, plans unacknowledged by a box heard in
the last five minutes, assignments not yet applied, a box between suspect
and lost, a recovery window, the names log's window nearly over), else in 10
to 15 minutes; a box away hears its plan when it reports again, and alerts
and events for a box no longer in the fleet are settled at once (until
2026-12-10 either kept the alarm at 30 s for good); a socket closing brings it
back in 150 seconds to see whether the box is lost. Its readiness probes and
the names log are awaited first; the state is then read, changed and saved
with nothing awaited in between, and the KV snapshot written after. (Until
2026-12-09 it probed between the read and the save: a box's report saved in
those seconds was overwritten, its reply sequence handed out again, and the
box refused every later plan as stale. Reply sequences now also stay above
a thousand a second of the clock. A box that sent its report twice before
the reply came, after the alarm's report-v2 hint, was answered twice from
the replay journal and dropped its connection over the second copy: the
controller now answers a report once per socket, and a box takes the reply
it already took again as nothing.) It reads the state once,
reads the names log only when its window nears its end (requests between
use what was read within the last minute), collects unreferenced records
once an hour, and probes readiness on the state it holds. Box agents take
jobs on the controller's `job-v2` hint, while jobs run, or every 30
minutes (plus up to 5 minutes' spread by box), and look at their owner on
`owner-v2` or hourly.

The targets, for at least 100 members and about 40 boxes with twice the
headroom: the alarm at most 288 a day when quiet; socket reports at most 720
a box a day (every 120 s); job takes at most 48 a box a day; owner refreshes
at most 24 a box a day. With 40 boxes that is 40 x (720/20 + 48 + 24) +
288 = 4,608 Durable Object requests a day, under 5% of the free 100,000.
The table below is the earlier budget.

```
alarm, every 30 s                2,880 requests   ~2 rows written each (manifest, outbox)   ~5,800 rows
cron re-arm, every 5 min           288 requests
box heartbeats, every 30 s      2,880 messages a box = 144 requests a box       0 rows (attachment only)
durable reports (plan changes)  a few a box a day, ~5 rows each
probes                          8 subrequests an alarm, not requests
rows read                       each load reads the manifest and its records: ~(N + 30) an alarm
```

So requests ~3,200 + 144 N (N = 2: ~3,500; N = 100: ~17,600; the free
limit at N ~ 670). Rows written: on 2026-12-09 the controller alone wrote
96,000 by 13:00 with three boxes and ran the account's 100,000 out: the
"durable reports" line above was every report, not a few. Two boxes
repeated a stop already taken (a kept storage assignment), which made each
report durable; every alarm asked every box to report; and every durable
save wrote the box's record, its replay entry, the metadata (reply counter)
and the manifest, each new record two rows (`objects` had a TEXT key on a
rowid table, so an index besides), and the hourly collection deleted each
replaced one again, two rows more. Since then (`cloudflare-budget.md`,
2026-12-09):

- the state is read from the object's memory; SQLite only after a restart;
- a save writes only records the stored manifest does not name, the
  manifest only when it changed, and deletes what it stopped naming at once
  (`durable::save_changes`); `records` is WITHOUT ROWID, a row each;
- what changes on every request stays in memory and is not written
  (`Engine::persisted_form`): the replay journal, pending challenges, the
  reply counter, the report counter, seen/sequence of boxes on live
  sockets; the last clock and services' demand windows are written hourly;
- a report repeating a stop already taken is a heartbeat; after an alarm
  only boxes with something to hear are asked to report.

`controller_rows_written_a_day` (tests/scheduling.rs) measures each
operation at 40 boxes against `cost.rs`, which the daily budget reads: an
hour of the old code there is ~65,000 rows, now ~100. Rows read: ~(N + 30)
once after a restart.

Public sites (git.<domain>) cost about one Durable Object request a minute
per Worker isolate, not one per visit: the Worker keeps the ready instances
for 60 seconds and reports the visits routed since as demand.

The trade-off, availability against how late a revocation reaches routing:
the Worker uses what it kept until the shorter of 60 seconds and the expiry
the controller gives (its next reconcile, every 30 seconds), read at a state
epoch. A box excluded, removed or banned is gone from the next answer, so it
receives site traffic for at most 60 seconds after. With the controller
unreachable (an outage, the quota), kept routes serve at most 10 minutes
past their time, then the site answers 503: a removed box can receive
traffic for up to 10 minutes during an outage, never longer, and a site
stays up through a short one. Placement and every authorization stay with
the controller; routing never grants anything.

Past that, with the Durable Object still away (or before the Worker ever
reached it), the Worker routes from the snapshot the Durable Object keeps in
the Worker's own KV (`ROUTES`, key `routes-snapshot`, `fallback.rs`; written
by the alarm only when its content changes (services, boxes out, which
boxes were seen Active: not their times), and once in twelve hours
unchanged to keep the times fresh. A change that takes trust away (a box
out, a box no longer Active, a public service gone or its readiness
changed) is written at once; any other change at most once a minute, the
alarm coming back when the minute ends. What was last written is kept in
the object's own SQLite (`routes_written`), never read back from KV, which
is eventually consistent; with no record the object writes once. KV allows
1,000 writes a day, and on 2026-12-09 a write on every wake spent ~300): the
public services (never a job's or owner-hardware service) and their real
readiness contracts, when each box was last seen Active, and every box
excluded, removed, banned or departed. It uses only boxes the deploy pinned,
never one in the excluded set, only ones seen Active in the last 24 hours
(by the snapshot's times, at most twelve hours old with the object up),
with origins checked as `Deployment::pin` checks them, each probed at the
service's readiness path before use; with no such box, or no snapshot, the
site answers 503. A box removed while the Durable Object is away stays
usable only if the snapshot predates its removal: at most until the
Durable Object is back and writes the next snapshot. Until
2026-12-08 every visit was a Durable Object request, and a stale
forgejo-runner on the house network polling the old Forgejo's Actions API
once a second ran the free plan's 100,000 a day out by evening: everything
on the controller answered 500 until the daily reset.

A box past `REPORTS_PER_MINUTE` (20) durable reports a minute is refused
(429 `report-budget`, its socket closed) for the rest of the minute; its
assignments stand and no other box is slowed. A reconnect storm of 200
boxes' full reports costs well under 150 ms of CPU a report in a debug build
(`a_reconnect_storm_of_many_boxes_stays_inside_the_controllers_budget`).
Quota exhaustion is an outage to the boxes: they keep their last plan.

## The checks

`core/control/worker/tests/` and `core/control/agent/tests/`, run by the
`control` check:

- placement constraints, home separation, one-box operation, missing devices
  and entitlements, contention, revocation: `scheduling.rs` (requirement,
  mail and phone tests), `admin.rs`, `fleet.rs`
- partitions and a controller or names-log outage: `fleet_wide_silence_...`,
  `with_the_names_log_away_...`, `lifecycle_expiry_...`
- stale plans, duplicate attempts, departing boxes, return after
  replacement: `plans.rs`, `lost_attempt_...`, `departed_box_...`,
  `a_box_back_after_its_work_was_replaced_...`
- hostile boxes: false health and results, self-assigned trust, a copied
  key, command replay, stale commits, tampering:
  `a_box_claiming_others_work_...`, `reports_replayed_altered_...`,
  `fixed_recipient_fences_...`, `naming_another_members_phone_...`,
  `only_a_fresh_plan_from_the_pinned_controller_...`
- storms, load and budget: `a_reconnect_storm_...`,
  `a_box_flooding_reports_...`, `an_idle_alarm_writes_no_box_record`,
  `stable_placement_and_routine_scaling_never_interrupt_jobs`

The Lean model `proofs/model/Control/Placement.lean` states the invariants
these rely on: admin orders only from current admins and each once, owner
requests only with current standing and never on the per-box key alone,
names-log outages failing closed, placed uses granted or the box's own,
needs met, devices never overcommitted, Windows only with a checked
attestation and a known edition no higher, replicated instances on distinct
boxes, reduced redundancy reported, and a mail message dropped only when two
boxes keep it, acknowledgements idempotent and each id indexed once.

## Deploying

`nix build .#control-worker`, then `core/control/worker/deploy.sh <account>
<token file> <result>`, which keeps every binding (`DEPLOYMENT` included). It
names the upload (`VERSION`) and waits until the
Durable Object itself answers it at `/v2/version`. A Durable Object already
running keeps the code it started with until it restarts, and an upload's
restart can reach it a while later: a request sent at once could still meet
the old code. The controller's object is rarely idle (its alarm, the boxes'
sockets), and on 2026-12-07 it went on answering the old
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
