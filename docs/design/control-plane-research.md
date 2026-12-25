# Controlling untrusted boxes: prior art

Research date: 2026-12-06. Supports the draft [control plane](control-plane.md).
These are architectural findings and proposals, not implemented guarantees
or a completed security audit. Corrected after David reiterated that all
servers, including his own, are untrusted. Only Cloudflare is partially
trusted infrastructure.

Read the subsequent [code review](../internal/security-review-2026-12-06.md)
alongside this prior art. It distinguishes existing enforcement from proposed
mechanisms and records the relevant active-branch differences.

## Assessment

A narrowly authorized Cloudflare coordinator is the direction to evaluate.
A generic scheduler with two replicas is insufficient for hostile hosts.
Commonty must control what trusted clients and services accept from a box;
it cannot compel the owner of that box to run its software, stop executing,
erase data, report honestly or keep a secret available to the host OS.

Distinguish malicious workloads on managed machines from machines whose
administrators are malicious. The latter is Commonty's relevant threat.

## Relevant systems

| System | Documented mechanism | Applicability to Commonty |
| --- | --- | --- |
| [BOINC job processing](https://github.com/BOINC/boinc/wiki/JobIntro) | Executes jobs on untrusted remote computers; application-specific validators decide which returned results to accept, sometimes using replicated execution. | Separate execution from acceptance. There is no universal validator for arbitrary CI results. |
| [Storj satellites](https://storj.dev/learn/concepts/satellite) | Trusted coordination handles authorization, location metadata, reputation, audits and repair; it need not hold plaintext user data or encryption keys. | Closest storage analogue: trusted management with distributed storage workers. It does not establish Commonty's stronger ownership-directory privacy. |
| [Nomad security model](https://developer.hashicorp.com/nomad/docs/architecture/security) | Infrastructure administrators are trusted; access to client memory and its secrets is outside the protection offered. | Useful scheduler ideas, but adopting Nomad does not solve hostile machine ownership. |
| [Kubernetes node isolation](https://kubernetes.io/docs/concepts/scheduling-eviction/assign-pod-node/) | Protected scheduling labels cannot be assigned by the node itself when the required authorization/admission controls are enabled. | Eligibility for sensitive work must be assigned by trusted policy, never self-certified by a box. |
| [HTCondor concurrency limits](https://htcondor.readthedocs.io/en/v10_0/admin-manual/setting-up-special-environments.html#concurrency-limits) | Named, administrator-configured shared resource limits constrain concurrent jobs. This link documents the historical 10.0 mechanism. | Precedent for devices and licensed execution slots alongside ordinary capacity. This is scheduling, not proof of entitlement or honest execution. |

Kubernetes also documents the consequences of access to the host runtime:
control of workloads and their secrets can bypass API-level protections.
Container isolation cannot make plaintext supplied to an ordinary hostile
host confidential from that host. See [API server bypass risks](https://kubernetes.io/docs/concepts/security/api-server-bypass-risks/).

## Proposed Commonty boundaries

1. Keep controller/admin/release authority off every fleet server.
   Use separate identities and privileges for those roles. A worker should
   pull its own assignments and submit bounded reports through a narrow
   interface, with no general controller or provisioning credential.
2. Require every repository-defined service contract to name its trust
   boundary: encrypted/verifiable work, private execution on the user's own
   hardware, or a narrowly scoped Cloudflare operation. David reaffirmed
   private CI placement on owned hardware; this grants no fleet authority
   and is not an open placement decision. Adding a service
   requires specifying what a dishonest host can read, forge or disrupt.
3. Validate outputs at a trusted consumer. Storage checks need an authentic
   expected digest or authenticated ciphertext; a digest supplied by the
   same hostile box is insufficient. CI artifacts from arbitrary boxes
   cannot become trusted releases merely because the box reports success.
   Use a defined verifier or independent
   reproducible validation with stated independence assumptions.
4. Treat two copies as availability redundancy. They do not establish
   correctness, and two boxes may share an owner or collude. Do not turn
   device count into votes or claim unproven owner independence.
5. Revoke acceptance externally. Fence stale writes, expire scoped grants,
   remove routes and reject revoked identities. A hostile host can ignore
   a stop command, retain copied data or continue consuming its resources.

Fencing has established precedent: [Hazelcast FencedLock](https://docs.hazelcast.com/hazelcast/5.5/data-structures/fencedlock)
describes a monotonically increasing token checked by the external resource
to reject an old holder after replacement. Commonty's hostile-worker version
also needs authenticated grants bound to the target, operation and epoch;
a worker must not invent a larger number. The trusted receiver must enforce
the transition. External systems that cannot enforce this require another
commit gate or cannot offer safe automatic retry of arbitrary side effects.

## Existing webpage protection: correction after reading the implementation

The first version of this review framed private webpage code delivery as an
unresolved architecture problem. That omitted an already settled decision.
Claude's 2026-12-03 discussion culminated in David choosing app-only private
access, no extension for now, in the app's own window. Public browsing stays
in a normal browser without sign-in. [app.md](app.md) records this explicitly.

The implementation supports that separation:

- `app/tauri/tauri.conf.json` bundles `../web`, opens local `index.html`,
  enables isolation and restricts script sources. Its updater requires
  signed versions; `app/tauri/src/updater.rs` checks the signed release index.
- `app/tauri/capabilities/main.json` exposes only listed commands to the
  main window. `app/core/src/audit.rs` rejects remote capabilities, remote
  page configuration and policy changes outside the expected restrictions.
- `app/tauri/src/git.rs` validates window actions and reads repository data
  through Rust. `app/web/shared/kit/markdown.js` constructs elements/text instead
  of executing repository HTML. Private data is handled on the client.

Do not replace this with a Cloudflare-hosted private webpage or a trusted
server exception. Public browsing's authenticity is distinct from stealing
private keys: no claim here that browser-visible public output is universally
verified, or that a configuration/source review proves the whole app secure.

## Hosting and availability

Cloudflare is the only partially trusted infrastructure allowed by the
requirement. David subsequently selected Cloudflare coordination and keeping
existing work running through outages; see the control-plane design. Workers
plus Durable Objects are the proposed implementation. Trusted self-hosted controllers are excluded, even on
David's servers. Specify Cloudflare's limited powers; do not grant it private
data keys or the ability to forge user/admin signatures merely to schedule
work. Clients retain their own verification responsibilities.

Durable Objects [alarms](https://developers.cloudflare.com/durable-objects/api/alarms/)
can wake coordination without incoming worker traffic, with at-least-once
execution and bounded automatic retries. Persist decisions and make handlers
idempotent; do not depend on one permanently running process. Its [free-plan
limits](https://developers.cloudflare.com/durable-objects/platform/pricing/)
can cause operations to fail when exhausted, so suitability needs a budget
for normal traffic, reconnect storms, repair and abusive requests.

Controller reachability is needed for new authoritative decisions. Existing
safe reads and already-authorized computation may continue during an outage;
new grants, exclusive commits and revocations need explicitly defined
freshness/availability rules. Immediate global revocation and disconnected
indefinite authority cannot both be guaranteed. A partitioned worker never
becomes controller because the real controller is unreachable.

## Work required before implementation

- Map each existing service to its implemented trust boundary, verifier and
  credential exposure; account for the installed app protections above.
- Specify admission, assignment, authenticated fencing, renewal/revocation
  and outage behavior at the receiving services, not just the scheduler.
- Resolve privacy-preserving eligibility and any owner/home separation.
  Anti-affinity must not silently reintroduce the plaintext directory that
  the ownership design rejects. None of these sources supplies that protocol.
- Evaluate Cloudflare controller designs using measured event/storage budgets and
  recovery tests. Include quota exhaustion and controller credential theft.
- Test a deliberately malicious worker: forged health/results, replayed
  assignments, self-declared trust, copied credentials, stale commits,
  colluding boxes and tampered frontend content.

No product in this review is a drop-in solution to all of those requirements.
Adopt established mechanisms and libraries where they fit; this review does
not justify inventing a new consensus protocol or implementing a complete
general-purpose orchestrator.
