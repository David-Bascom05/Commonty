# Security architecture review, 2026-12-06

This is a source review and targeted verification, not a complete security
audit. It corrects the assumptions in the first control-plane review.

## Scope and revision

The repository is the new `David-Bascom05/Commonty`. Fetched `origin/main`
remains `962e2ed`; the design worktree uses that code plus documentation
changes. The main working checkout at `0fc30dd` is not the review baseline.

Also inspected relevant committed changes on `members-storage` (`3bd1824`)
and `orgs` (`4cf1822`). Those are not merged-main behavior. The organisations
worktree was mid-rebase and was not changed. The separate fleet implementation
branch is ongoing work, not evidence that its entire design is implemented.

The Dec 3 Claude transcript records the decision to use the installed app's
own window for private access, with no extension for now. Normal browsers
serve public content without sign-in. Earlier old-system browser and trusted
server proposals are not current requirements.

## Threat model to preserve

- Every fleet server is untrusted, including David's and admins' servers.
  No owner/trusted-server flag can grant controller authority or establish
  execution correctness.
- Cloudflare is the only partially trusted infrastructure. Its powers must
  be specified per operation; it is not automatically trusted with private
  keys, user signatures or truthful scheduling/storage reports.
- Authorized client devices and release-signing keys are distinct from
  fleet servers. Client compromise is a separate boundary; the app cannot
  protect plaintext from a compromised device on which the user opens it.
- Availability is conditional on enough usable copies/connectivity. No
  cryptographic check compels a malicious server to retain or return data.

## Implemented protections traced in code

| Path | Enforcement actually present | Limit to preserve in descriptions |
| --- | --- | --- |
| App code delivery | [Tauri config](../../app/tauri/tauri.conf.json) bundles local web assets, opens `index.html`, enables isolation, restricts script sources and requires signed update versions. [Capabilities](../../app/tauri/capabilities/main.json) name only the main window and listed commands. | This is not a remote website decrypting private data. A signature establishes approved code provenance, not absence of bugs. |
| App input boundary | [Audit](../../app/core/src/audit.rs) rejects remote capabilities, unexpected CSP/configuration and unsafe mail-frame patterns. [Isolation hook](../../app/isolation/index.js) restricts command names; [Git adapter](../../app/git/src/git.rs) validates action arguments before library calls. | Tauri isolation is not a substitute for checking each Rust command. |
| Rendering | [Markdown renderer](../../app/web/shared/kit/markdown.js) constructs DOM/text, restricts link schemes and drops source HTML; [mail frame test](../../app/tauri/src/frametest.rs) exercises hostile HTML, attempted network loads and forged messages in the app engine. | Static configuration and browser tests are not a proof of the entire renderer or WebView. |
| Account authority | [Wire verification](../../core/accounts/worker/src/wire.rs), [log replay](../../core/accounts/worker/src/service.rs) and [client](../../core/accounts/client/src/users.rs) verify signed records, chain positions and authorization rules from pinned fleet/admin keys. The Worker does not simply declare someone an admin. | Valid signed history is not by itself proof that a served history is the newest or identical for every client. |
| Storage confidentiality/integrity | [Crypto](../../core/storage/store/src/crypto.rs) uses authenticated encryption bound to chunk identity. [Stripe](../../core/storage/store/src/stripe.rs) authenticates piece fingerprints and Merkle roots with an authorized account signer. [Piece reader](../../core/storage/store/src/piece.rs) checks headers and blocks against those expectations. | A box signature identifies a response; the owner-authenticated checks establish data integrity. |
| Repair/cleanup | [Repair](../../core/storage/store/src/repair.rs) treats holder lists as hints. Cleanup requires an owner-signed keep record, an ordered replacement (`give_way_to`), full checks of replacement pieces and distinct placement checks. | A Worker receipt alone is not permission to delete a good copy. Losing enough copies remains an availability failure. |
| Network/replay | [Wire format](../../core/storage/net/src/wire.rs) binds requests to destination, operation, body hash, time and nonce, and binds answers to requests. [Storage Worker](../../workers/storage/worker.js) persists replay state, validates known keys and binds repair receipts to the granted target/generation. | Authentication does not make reported capacity, health or storage retention truthful. |
| Ownership records | [Mine records](../../core/storage/store/src/mine.rs) use fixed-length encrypted records under random slots, signed inside and sealed to the owner's devices. | This existing protocol is not the new admin-recoverable moderation directory; live metadata correlation and verifiable enrolment still need design. |
| Placement location | [Location records](../../core/storage/store/src/locate.rs) use Worker-observed statements or owner-signed home names; unknown locations share an unknown group. | Network address grouping is not proof of independent operators or absence of collusion. |
| Mail | [Mail Worker](../../workers/mail/worker.js) seals incoming external messages before storing them; member mail can arrive already sealed. | Cloudflare sees incoming external mail while sealing it. This is a concrete partial-trust exception, not zero plaintext exposure everywhere. |

The [WorkerAdversary model](../../proofs/model/Storage/WorkerAdversary.lean)
already addresses false Worker receipts and interleaving checks/deletions.
Its invariant excludes losses caused by a box failing or losing its copy;
it does not prove availability against arbitrary simultaneous destruction.
The existing [findings tests](../../core/storage/store/tests/findings.rs)
include lying-box, lying-lease-holder and lying-Worker regressions. A general
scheduler must preserve these rules, not replace them with trust in a plan.

## Specific issues and questions supported by the code

### General account-log freshness across client restarts

In the reviewed main revision, `Users::new` starts `known` empty and `state`
retains checked history in that object's memory. `Device::users` constructs
it without restoring a persisted names-log checkpoint. A valid older prefix
can therefore pass this layer's signature/rule checks after recreation;
the same object detects a shorter history once it has seen more.

This is an observed limitation of that layer, not a demonstrated account
takeover. Storage has separate persisted account protections; the `orgs`
branch also adds persisted access-record heads and Worker-signed ordering.
Those do not justify claiming all names-log freshness survives a restart.
Next verification should replay an older valid log after restarting the
client and trace each sensitive operation end to end before assigning impact.
Any fix must coordinate durable checkpoints, first-device bootstrap, recovery
and explicit freeze/equivocation behavior rather than adding a trusted box.

### Public API data authenticity is separate from private-page security

`Local::public` in [Git's app library](../../core/git/remote/src/app.rs)
restricts paths/query fields, limits response size, parses JSON and checks
HTTP status. This path does not verify a signature over the public API
response before returning it to the installed UI. The local renderer still
treats returned content as data rather than executable page code.

Thus the app's private-key boundary is already addressed, while this public
read path does not establish author-authenticated contents/freshness.
Document that distinction and review which public views need verification
against signed repository state. Do not claim this establishes a private-key
exfiltration exploit or insist on replacing the chosen app architecture.

### App update authenticity versus detecting withheld updates

[app_offer](../../app/core/src/release.rs) verifies the signed index and
requires a newer version than the running one. The index has no expiry;
[the updater](../../app/updater/src/updater.rs) reports the running version as
newest when no newer offer is returned. A distributor withholding releases
can keep serving an authentic older index; this is distinct from installing
unsigned code or downgrading an installed app.

Evaluate persisted newest-seen metadata and authenticated freshness, with
offline behavior explicitly defined. [TUF's specification](https://theupdateframework.github.io/specification/latest/)
separates rollback, freeze and mix-and-match attacks and specifies persisted
metadata and expiry checks. It is a useful checklist; this review does not
mandate replacing the existing updater with TUF.

### Private CI placement is settled; fleet authority stays separate

David reaffirmed after this review: private CI runs on the user's own
hardware. The earlier review incorrectly treated that placement decision
as unresolved. [ci.md](../design/ci.md) remains a design, not built behavior.
If the user's eligible machines are unavailable, the job waits; it does not
fall back to another user's machine. Ownership grants no authority over
other users or fleet control. Ordinary VM isolation does not hide a job
from the host executing it; the owned-hardware rule limits that exposure.
Independent-build acceptance still needs explicit verification and
independence assumptions; two device identities alone are insufficient.

### New fleet policy remains unfinished

The existing removal path denies all access, removes sign-in ways and uses
local grace timers. The approved upload-only ban, retained export access,
admin extensions and immediate participation exclusion require coordinated
changes across accounts, storage, Workers and cleanup. The implementation
agent has identified this dependency; the rollout slice does not solve it.
Treat ordered deletion authorization and externally enforced participation
as explicit protocol work, while preserving owner-signed data authority.

## Prior art matched to these boundaries

- [Tahoe-LAFS](https://tahoe-lafs.readthedocs.io/en/stable/architecture.html)
  separates client-enforced confidentiality/integrity from storage-server
  availability. This closely matches Commonty's existing storage design.
- [Tauri capabilities](https://v2.tauri.app/security/capabilities/) restrict
  native API access to bundled code unless remote access is explicitly
  configured. Its documented iframe/platform caveat makes Commonty's mail
  sanitizer, fixed frame script and actual-engine test relevant.
- [Tauri's trust boundaries](https://v2.tauri.app/security/) require checking
  data crossing into Rust; plugins and core code retain broad system access.
- [BOINC validation](https://github.com/BOINC/boinc/wiki/JobIntro) is relevant
  to future public computation. It requires application-specific acceptance
  rules rather than treating scheduling as proof of execution.

## Verification performed

- Storage Worker: **58 tests passed**, using the existing Node test suite.
- Mail Worker: **28 tests passed**, using the existing Node test suite.
- Public Git site: **9 browser screens passed**, including the existing
  hostile-Markdown tests, with headless Chrome against local fixtures.
  Files were assembled exactly as `app/git-site.nix` specifies. The test
  wrapper used an isolated profile without changing the process's HOME.
- **28 recorded Rust source hashes matched** across the three extracted-core
  manifests. This checks recorded source identity only; Lean was not rebuilt
  and theorem assumptions were not exhaustively audited in this pass.
- The Tauri mail-frame test was read, not rerun. No full Rust build, deployment
  audit, live attack, complete dependency audit or all-platform app test was
  performed. Active Claude worktrees and production were not modified.

## Consequence for the control-plane design

Extend the existing Cloudflare coordination with bounded placement authority
and repository-defined service contracts. Preserve user/admin signatures,
client verification, encrypted storage, and existing repair deletion rules.
For every new command, identify who authorizes it, who verifies it, what an
arbitrary box or compromised Worker can cause, and what state must survive a
restart. Cloudflare-only infrastructure trust does not mean Cloudflare can
mint user actions. No scheduler implementation should rely on the earlier
trusted-server alternative.
