# Repository CI and release validation

Status: agreed 2026-12-12; simplified 2026-12-14 (David): GitHub is the gate.
The separate validation authority, its runner and its signed evidence are
gone; the release tools ask GitHub instead.

This page covers checking and releasing Commonty's own code. The CI service
Commonty provides to members is described in [ci.md](ci.md). The purpose is
to establish that implementation matches the specification and prevent
untested builds from being released.

## GitHub is the gate

- Change checks run on GitHub for every pull request and every push to main:
  the `app`, `os`, `proofs` and `storage` workflows. Passing them publishes
  nothing.
- Before signing, the release tools (`commonty release`, `commonty approve`,
  `app/sign-update.sh`, `app/android/sign-release.sh`) ask GitHub about the
  exact commit being released. main must be protected (since 2026-12-14:
  pull requests required, the gate checks (ci.md, Pull request checks of
  this repository), no force pushes or
  deletions) and its protection must name at least one check; no tag may be
  named main; the commit must be on the branch main. The required checks are
  the union of what main's protection names and a floor fixed in the signing
  tool (the `app`, `os`, `proofs` and `storage` workflows), never read from
  the commit. Each must have passed in this repository's runs for the push of
  that commit to main. Pending, failed, cancelled, skipped or missing refuse,
  and nothing is signed. Runs on other branches, forks, pull requests and
  manual dispatches do not count. `commonty checks <commit>` asks the same
  question alone.
- The release stays bound to the commit and its artifacts: `release.json`
  carries the commit and each box's exact closure; an app package's signature
  names its version and commit. Rebuilding or changing an artifact after the
  checks means a new commit or a new signature, never a silent swap.
- Agents may release, with the spare key on the laptop
  (`commonty release --key <spare>`); the gate is the same for them.
- The gate is in the signing tools, not in boxes or apps: a box or app checks
  the release signature only. Whoever holds a release key could sign without
  the tools, so the keys stay offline with the admin and the spare.
- A rollback re-signs systems an earlier, already-gated release carried, so it
  does not ask again.

The required list is `REQUIRED` in `core/cli/src/releases/checks.rs`, with
its tests. How to release: [releases](../internal/releases.md).

A gate passes a pull request over a job its change does not need, so a
gate's success alone does not say a tree was tested. On a push to main the
storage workflow always runs its tests, and the release tools also require
its `tests` job itself to have run and passed in main's run
(`MUST_RUN`, core/cli/src/releases/checks.rs); a skipped one refuses.
vm.yml's `vm-required` never passes a skip.

## VM tests

Decided by David 2026-12-14: GitHub is the gate for the VM tests
(`vm-test-run-*` checks). [vm.yml](../../.github/workflows/vm.yml) lists them
on a GitHub runner and builds each on the repository's own KVM runner
(labels `self-hosted, linux, kvm`), one at a time; its `vm-required` job is an
ordinary required check. A failed VM test fails the check: nothing is
advisory or inconclusive, and nothing is retried; `--fallback` builds
locally, in the same run, whatever a cache cannot give. An unchanged test is already in that runner's Nix
store and passes at once. [check.yml](../../.github/workflows/check.yml)
(`ghbuild`) sends a VM test to the same runner.

The runner executes the repository's own code, so only the repository's own
branches reach it:

- Every job that runs there carries
  `if: github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository`.
  A fork's pull request never runs there, and vm.yml's `vm-required` fails for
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
   status check `vm-required` from the `vm` workflow.

Until a runner is registered, VM jobs wait in the queue and `vm-required`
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

- `proofs.yml` checks that each core's extracted Lean is of the Rust in the
  tree (`proofs/code/check-source.py` against `SOURCE_HASHES`), then builds
  the proofs and audits their axioms. A source hash marker alone does not
  establish correspondence between Rust and the generated Lean: changed core
  source means extracting again with the declared toolchain.
- Require every theorem in the coverage map and audit its assumptions.
  Reject missing obligations, unfinished proofs and unapproved axioms;
  changing the theorem list cannot silently remove a storage requirement. A
  weakened statement can pass an axiom audit, so statements are reviewed too.
- Core proofs do not establish that every IO or OS path follows the core
  policy; the implementation checks above remain required.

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

## Validation status

The [storage implementation status](../internal/storage-implementation.md) and
[requirement catalogue](../../.github/storage/requirements.json) track concrete
implementation and final test gaps.

CI provides evidence under stated assumptions, not a claim that arbitrary
hardware failures or defects outside the verified scope are impossible.
