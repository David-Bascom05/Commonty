# Installed storage validation authority

The authority is deliberately separate from a candidate checkout. Install a
reviewed copy of these scripts, recipes, theorem statements and the small
`commonty-ci-attestor` binary. The candidate can submit only a full Git commit.
The service exports that commit from its administrator-managed mirror, builds
complete immutable input closures and executes the installed required checks.

`DependencyClosure.lean` proves closure completeness and reuse equivalence for
its executable checker. The dispatcher constructs the actual Nix graph, hashes
all nodes, tools, recipes, source scope, environment/isolation policy and upstream
results, and rejects a graph missing a transitive edge. Restricted core extraction
rejects compiler configuration, extra dependencies, build scripts, procedural
macros and environment/include capabilities. Its source universe is enforced by
what the sandbox receives, including the absence of selected paths. Other builds
receive the entire exported repository and conservatively invalidate on any
source change. Runtime checks execute again; unchanged successful extraction and
proof inputs can reuse authenticated results. Each check binds its own installed
policy, so an unrelated check edit does not invalidate it. Extraction outputs are
normalized to immutable content identities; a newly executed extractor producing
the same model need not invalidate a downstream proof.

Installed specification hashes cover the storage, retention protocol, accounts,
mail and CI documents and requirement inventory. A candidate changing them fails
validation until the independently installed policy is explicitly reviewed and
updated. Required regression sources and fixture trees are pinned too: keeping a
test name while removing its assertion cannot preserve acceptance. Inline Rust
test modules conservatively pin their containing source file; edits require
reviewed policy updates. The runtime driver also requires an observed successful
execution for each reviewed Rust regression; disabled or ignored tests cannot
satisfy that inventory. The production service rejects policies omitting pins.

The external artifact producer enters signed launch history before evaluator
dispatch; construction failure and interrupted construction remain blocking too.
The per-execution filesystem and host-network canaries run before candidate code.
A check failure or unfinished signed attempt remains blocking for that exact
input identity. A later pass cannot erase it. The authority journals launches,
results and logs outside the candidate sandbox, and refuses missing initialized
state rather than treating lost history as a fresh authority.

## Build and signing boundary

`service.nix` provisions separate unprivileged authority and evaluator UIDs.
Candidate Nix evaluation runs in `build_service.py`, where authority state and
key files are inaccessible. The evaluator can fetch public inputs; it has no
signing or publication credentials. Both users remain untrusted Nix clients, and
the daemon must enforce sandboxing. The authority authenticates the evaluator's
Unix peer UID. Only the authority UID can request evaluator work. Requests select
an installed plan, immutable source root and commit; they cannot supply an
expression, artifact hash, required-check list or validation policy.

`build-os.nix` is the concrete OS plan. It builds the configured fleet images and
storage package, checks that every configured storage box uses that package and
the required service identities, protected mounts and root custodian, and prepares
a reviewed retention VM driver using the candidate OS module plus offline
storage/mail/release-gate tests. The existing installed `commonty manifest`
command computes exact OS descriptors from actual Nix closures. The authority
hashes those descriptors independently and requires runtime consumers of the
same producer output. A caller-provided artifact digest cannot become evidence.
The VM covers the storage service configuration; it does not assert that every
possible fleet hardware configuration was booted.

The platform producer interface is the same `artifacts.json` bundle contract:
keys are independently configured artifact IDs, and each value is
`{"path":"relative-file","encoding":"file"}` (or `json` for OS descriptors).
The authority hashes actual bytes, not producer-reported hashes. Every required
platform runtime driver must consume that exact bundle. App artifacts use
`app/<version>/<platform>` and must be the final updater bytes, including APK
signing. Windows/macOS/AppImage/APK producers need their isolated platform build
hosts and installed recipes; the existing GitHub packaging jobs are not signed
validation evidence. Until those hosts produce accepted evidence, app signing
and installation gates remain closed. A Linux Nix package is not an AppImage.

## Provisioning

1. Build/install the reviewed authority binary, Lean closure guard, Rust source
   guard, Charon/Aeneas toolchain, Lean distribution, immutable Lean dependency
   packages and manifest, reviewed external Lean model directories, and trusted `StorageObligations.lean` / `MailObligations.lean`.
2. Provide an administrator-created authority key outside the Nix store. Its
   directory is mode 0700 and the key is readable only by the authority UID.
   Generate the public key with `commonty-ci-attestor public-key KEY_FILE`.
3. Prepare the settings accepted by `configure.py` (its required-key set is the
   exact schema) and run `configure.py SETTINGS.json NEW_OUTPUT_DIRECTORY`.
   This writes reviewable runner, portable validation, authority and OS plan JSON.
   It neither creates keys nor installs/enables anything. Configure the builder
   with `authority_uid`, `socket`, `work`, and `plans.os` from `os-build-plan.json`.
4. Import `service.nix` on the dedicated validation host, providing the reviewed
   JSON, portable validation policy, authority and verifier packages.
   `core/ci/package.nix` builds them with `authority = true` and `verifier = true`
   respectively. Keep the scripts, policies, recipes, public pins
   and mirror administrator-owned. Give the request-only client access to the
   authority socket; never give it the authority UID or private state.
5. Set runner `state` to a new journal directory beneath the authority state
   directory (for example `/var/lib/commonty-validation/journal`). As the
   authority UID, initialize it exactly once using installed
   `service.py --config AUTHORITY.json --initialize-state`, then start services.
   Preserve this state across upgrades. Loss of the journal is a blocking event,
   not an invitation to initialize another empty journal under the same trust.
6. Install the exact portable policy in current OS/app updater trust and in
   offline signing tooling through a separately approved bootstrap deployment.
   Candidate images cannot replace the installed policy to authorize themselves.
7. Trigger `release-validation.yml` manually with a full commit. Its dedicated
   client does not check out or execute candidate code. The resulting
   `validation.json` is evidence for manual signing; it does not sign or publish
   a release. A mirror missing that commit fails rather than fetching arbitrary
   request-selected repositories.

`integration.py` exercises real Nix isolation, authenticated reuse, sticky
failure, exact artifact binding, consumer reruns and forgery rejection with a
temporary published test identity. `service-test.nix` exercises the installed UID
boundary and malicious candidate evaluation in a real NixOS VM. These tests do
not create production pins or authorize any real release.
