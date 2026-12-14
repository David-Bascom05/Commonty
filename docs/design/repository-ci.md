# Repository CI and release validation

Status: agreed 2026-12-12; implementation is present. Exact-artifact signing
and installation gates, the isolated authority, dependency proofs and signed
reuse are implemented. Validation results and production provisioning are
tracked in [the implementation record](../internal/storage-implementation.md); Linux validation does not certify external app platforms.

This page covers checking and releasing Commonty's own code. The CI service
Commonty provides to members is described in [ci.md](ci.md). The purpose is
to establish that implementation matches the specification and prevent
untested builds from being released.

## Two workflows

- Change checks run automatically for pull requests. They provide evidence
  that a change is suitable to merge. Passing them does not publish or
  deploy anything.
- Release validation is manually triggered for a selected commit. CI builds
  a release candidate and automatically runs its required release checks.
  This is a separate workflow in the same CI system, not a manual testing
  checklist.

## Release sequence

1. The operator selects a commit and requests a release candidate.
2. CI builds the candidate and obtains valid evidence for every required
   check, executing it or reusing evidence under the dependency rule below.
3. Failed, missing, cancelled or inconclusive required checks block release.
4. After successful validation, the operator explicitly approves production
   signing and publication.
5. Publish the exact validated artifacts. Passing validation never publishes
   automatically, and human approval cannot waive required checks.

Changing the candidate requires new validation; eligible individual results
may be reused under the dependency rule below. Results must identify the
candidate commit and exact artifacts: Nix closures for the box OS and the
app packages for app releases. A result for another build is not evidence
for this one. If packaging or signing changes an artifact, the release
protocol must bind the published output to its validated input and specify
any checks required after that transformation; do not silently rebuild
between validation and publication.

## Dependency-based execution and evidence reuse

Agreed 2026-12-12: rerun checks based on their dependencies, with a proof
that the dependency calculation cannot omit an input that affects the
check. File-path heuristics alone are insufficient.

- Each check has a complete transitive input closure: relevant source,
  specification, assumptions, extracted proof input, dependencies, build
  configuration, test harness, toolchain and execution environment. The
  check definition and dependency-selection machinery are inputs too.
- Prove that equal declared inputs imply the same check obligation and
  behavior under explicit execution assumptions. This requires both a
  sound dependency calculation and an execution boundary that prevents
  undeclared inputs from affecting the result. A dependency graph or Nix
  derivation alone is not that proof.
- Enforce declared inputs with isolated execution. Network responses,
  clocks, randomness, host state and other external inputs must be
  controlled and represented in the closure, or make the check ineligible
  for reuse. A fixed-seed test only certifies that seed's execution; any
  policy requiring fresh trials must still run them.
- Reuse authenticated passing evidence only when the complete input
  closure is identical and the current trusted policy accepts the evidence,
  its authority and its scope. Unknown dependencies, missing proof coverage
  or inability to establish equivalence require execution, not skipping.
- Release validation must account for every required check, including
  reused evidence and its applicability to the candidate. Component proof
  reuse does not stand in for checks of a changed assembled release.

The executable closure proof, enforced sandbox and authenticated reuse verifier
are implemented for restricted storage/mail extraction and Lean proof checks.
Required regression source bytes and fixtures are pinned in installed policy;
changing assertions while retaining test names requires explicit policy review.
The runtime driver requires every mapped Rust regression to report successful
execution; a disabled or ignored test is missing evidence.
Runtime checks remain ineligible for reuse because clocks, randomness and VM
behavior are not all fixed inputs. Their assumptions and trusted components are explicit;
this is not an unconditional claim about arbitrary execution environments.

## VM tests

Decided by David 2026-12-14: GitHub is the gate for the VM tests
(`vm-test-run-*` checks). [vm.yml](../../.github/workflows/vm.yml) lists them
on a GitHub runner and builds each on the repository's own KVM runner
(labels `self-hosted, linux, kvm`), one at a time; its `required` job is an
ordinary required check. A failed VM test fails the check: nothing is
advisory or inconclusive, and nothing is retried; `--fallback` builds
locally, in the same run, whatever a cache cannot give. An unchanged test is already in that runner's Nix
store and passes at once. [check.yml](../../.github/workflows/check.yml)
(`ghbuild`) sends a VM test to the same runner.

The runner executes the repository's own code, so only the repository's own
branches reach it:

- Every job that runs there carries
  `if: github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository`.
  A fork's pull request never runs there, and vm.yml's `required` fails for
  it: push the branch to the repository to test it. `check.yml` is
  dispatch-only, which needs write access.
- No workflow uses `pull_request_target`.
- The repository requires approval before any fork's workflows run
  (Settings, Actions, General, "Require approval for all external
  contributors"). A fork's pull request can change the workflow files it
  runs with, so the `if` alone is not enough: never approve a fork's run
  that touches `.github/`.
- `.github/runner/test_runner.py` (run by vm.yml) checks these guards and
  that only vm.yml's `vm` job and check.yml's `check` job name the `kvm`
  label.

The runner (`.github/runner`): an unprivileged `gh-runner` user in the `kvm`
group and `commonty-gh-runner.service`. The pinned GitHub runner (checked by
hash, never self-updating) is kept pristine in `/opt/commonty-gh-runner`,
root's alone. Each start first stops every gh-runner process, by exact PID,
until none is left; then gh-runner empties its home and unpacks a fresh
runner there (`prepare`). Root registers a separate copy in its own private
directory, with the registration token only in that root process's
environment, and hands gh-runner just the runner's identity files, written
as gh-runner (`register`). Root runs no runner code where gh-runner can
write, writes nothing in gh-runner's home, and passes no secret on a command
line; neither the token nor the key that mints it is anywhere gh-runner can
read. After the job the home is emptied again, and gh-runner has no cron,
at or user manager, so nothing a job starts or leaves (files, links, a
changed runner) reaches the next one
(`test_register_keeps_the_token_from_gh_runner_and_follows_no_link`,
`test_prepare_empties_the_home_without_following_links`). The unit has
`MemoryMax=6G` and no swap, and a job sees only its own processes
(`ProtectProc=invisible`); the VM tests themselves are built by the
nix-daemon under its own `MemoryMax`, which `setup.sh` requires.

To bring the runner up (David):

1. On the laptop: `sudo .github/runner/setup.sh` from a checkout.
2. On GitHub, create a fine-grained personal access token for
   `David-Bascom05/Commonty` only, with repository permission
   "Administration: Read and write" (it can only mint runner registration
   tokens and manage runners) and an expiry you are happy to renew.
3. `sudo install -m 0600 /dev/stdin /etc/credstore/commonty-gh-runner.token`,
   paste the token, then Ctrl-D.
4. `sudo systemctl enable --now commonty-gh-runner`; it appears under
   Settings, Actions, Runners as `<hostname>-kvm`, idle.
5. Settings, Actions, General: "Require approval for all external
   contributors".
6. Branch protection for `main` (and any branch gated the same way): add the
   status check `required` from the `vm` workflow.

Until a runner is registered, VM jobs wait in the queue and `required`
stays pending.

## Storage verification strategy

Agreed 2026-12-12: start with the storage requirements; other subsystems can
be mapped later. Passing the existing test suite alone is not evidence that
all requirements are covered.

For every requirement, maintain an explicit invariant, its assumptions,
the required core theorems, and implementation checks showing that the
production storage and OS paths enforce it. Proofs establish the core rules;
fault tests exercise their integration with disks, networking, permissions
and recovery. Missing coverage or evidence blocks validation of the claimed
guarantee. An intentionally best-effort one-home installation is a supported
mode to validate, not a waiver of the protected-mode requirements.

The initial coverage obligations below come from [storage.md](storage.md).
They are a work list, not a claim that the necessary proofs or tests exist.
Each row still needs concrete theorem/check identifiers and dependencies.

| Requirement | Required proof and implementation evidence |
| --- | --- |
| Any one home can be lost | Placement and admission preserve recoverability of all protected files, history, catalogs and encrypted keys; recovery checks remove each home in turn and exclude its devices and caches. State the surviving-capacity and external-credential assumptions. |
| Best effort grows into permanent protection | Verify the transition only after existing data is protected; later admissions and planned changes cannot weaken the policy. Validate capacity exhaustion, degraded status after physical failure, repair, and regional preference without claiming region-loss tolerance. |
| Deleted and replaced data remains recoverable for at least 90 days | Prove retained-reference and reclamation rules. Exercise write/commit failures, deletion, replacement, history thinning, shared chunks and metadata/key retention; protection cannot depend on a deletion callback firing. |
| Ordinary storage cannot bypass retention | Validate the separate retention service and actual OS permissions on every destructive path, including privileged service requests, snapshots and cleanup. Connect core authorization proofs to the code that performs deletion. |
| Expiry uses independently verifiable time | Prove no early expiry under explicit authority-fault and time-error assumptions; exercise replay, delayed submissions, local-clock changes, restart and missing evidence. No sufficient evidence means no reclamation. |
| All attributable stored data counts | Verify accounting includes redundancy, retained data and recovery metadata; reference sharing does not multiply the same stored bytes, and logical deletion does not free charged space before safe reclamation. Capacity pressure never permits early deletion. |
| Emergency recovery works independently | Exercise recovery with credentials and surviving storage, without the app, coordination services or any surviving signed-in device; verify live and retained plaintext and that recovery does not mutate its source. |
| Recovery verification preserves privacy and reports honestly | Validate encrypted integrity checks, synthetic restores and authorized-device plaintext sampling separately. No user plaintext or keys reach operators; unavailable or overdue plaintext checks cannot be reported as successful recovery verification. |

## Proof freshness and integrity

- Fast incremental validation is required (agreed 2026-12-12). Reuse
  authenticated extraction and proof results whenever their complete input
  closures are unchanged and current policy accepts the evidence. Do not
  regenerate merely because the repository commit changed. Key extraction
  and downstream proof checks separately: a changed extraction input requires
  extraction, but downstream checks may reuse evidence if their own complete
  inputs remain identical. This optimization depends on the completeness
  proof and execution isolation above; a source-only cache key is insufficient.
  Cold extraction and proof runs have been exercised; no portable timing target or speed
  claim is established.
- For changed proof inputs, regenerate the extracted Lean from the exact
  candidate's core source with the declared extraction toolchain and build
  configuration, then check the required theorems against that output.
  A source revision or hash marker alone does not establish correspondence
  between Rust and the generated Lean. Unchanged complete inputs may reuse
  verified extraction and proof evidence under the dependency rule above.
- Require every theorem in the coverage map and audit its assumptions.
  Reject missing obligations, unfinished proofs and unapproved axioms;
  changing the theorem list cannot silently remove a storage requirement.
  Audit semantic assumptions and theorem statements as well as Lean axioms:
  a weakened statement can pass an axiom audit.
- Include specifications, extraction scripts, tool versions, configuration,
  audit lists and proof-checking code in the dependency closure. Keep the
  connection to production source and configuration explicit; extraction of
  a reduced crate does not itself prove equivalence to every production build.
- Record trusted components and limitations, including the extraction chain,
  Lean checker, compiler, crypto libraries and runtime environment. Core
  proofs do not establish that every IO or OS path follows the core policy;
  the implementation checks above remain required.

## Mandatory enforcement

- Release checks must not be bypassable through another normal release
  entry point. An urgent release is not permission to omit required checks.
- Enforce validation at both production signing and installation (agreed
  2026-12-12). The release signing path refuses a candidate without passing
  required validation bound to its exact artifacts. Boxes and apps
  independently verify that evidence before accepting the release for
  installation. A valid release signature and human approval are necessary
  but not sufficient.
- A check in the local release command alone is insufficient: someone able
  to invoke the signing key directly could bypass that command. Independent
  validation evidence must still be required by the installed updater, even
  when an alternate command produced a valid release signature. The
  candidate cannot supply a weaker policy to authorize its own installation.
- Keep manual release approval. Offline production signing can remain;
  moving release keys into GitHub is not a requirement.
- Required-check policy and the authority that vouches for results must be
  protected from being silently weakened by the candidate being tested.
  Policy changes and authority/key management need an explicit design.
- A trusted runner must actually execute the required checks. A signature
  from an untrusted box establishes who reported a result, not that the
  result is true. Evidence verification needs explicit trust assumptions.

## Upgrade validation

Agreed 2026-12-12: release validation must cover upgrades from supported
versions with existing live files and retained history, including interrupted
upgrades and mixed-version boxes. Fresh-install checks alone are insufficient.
Rollback must preserve the same storage guarantees or be blocked. The
supported upgrade paths and version combinations remain to be defined.

## Failures and interrupted runs

Agreed 2026-12-12: flaky tests are not acceptable. A test failure blocks
release until the implementation or test is fixed and the affected checks
are validated again. Retrying unchanged inputs until green cannot erase
the failure or provide acceptable release evidence.

An infrastructure interruption that produces no test result may be rerun.
An actual test failure must not be reclassified as infrastructure trouble
merely to permit a retry. An unexplained failure remains blocking.

## Implemented validation path

The OS signing commands and installed updater independently require validation
for the exact candidate descriptors under their already-installed policy. App
signing tooling and installed updater similarly require the exact final package
bytes. Rollbacks do not bypass those checks.

The manually triggered [release validation workflow](../../.github/workflows/release-validation.yml)
submits only a full commit to an independently installed authority. The authority
exports that commit from its pinned mirror, runs its own required-check policy,
and produces signed evidence. It does not publish or release automatically.
Ordinary candidate-controlled GitHub workflows remain developer feedback and
cannot authorize releases.

[The authority implementation](../../proofs/ci/README.md) specifies its complete
input model, separate evaluator UID, immutable tool/model inputs, fixed theorem
statements, fresh-kernel proof replay, failure journal and artifact binding.
`configure.py` produces an explicit OS/storage policy for review; it does not
fabricate production trust keys. Existing installations need a separately
approved bootstrap of the policy and gate. Platform app producers must return
final updater bytes and run their corresponding isolated consumers; their
external runners have not been validated by Linux storage VM tests.

## Validation status and remaining integration

The [storage implementation status](../internal/storage-implementation.md) and
[requirement catalogue](../../.github/storage/requirements.json) track concrete
implementation and final test gaps. Catalogue declarations never mint evidence:
the installed service must execute or authenticate every required result.

Production authority provisioning, publication, supported upgrade-version
combinations and external platform runners remain explicit operational or
release-pipeline work. They are not satisfied by a green advisory workflow or by
a Linux package that differs from the actual updater artifact. Required checks
fail closed until their policy, artifacts and execution environment are available.

CI provides evidence under stated assumptions, not a claim that arbitrary
hardware failures or defects outside the verified scope are impossible.
