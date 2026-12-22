# Checking and releasing Commonty's own code

How this repository's code goes from a merge to boxes, Workers and David's
laptop, and what stops a bad release. The CI Commonty offers members is
[ci.md](ci.md). How to run each step by hand is in
[releases.md](../internal/releases.md).

Decided with David 2026-12-20: releases run as GitHub CD (the release train),
gated by main's checks, with a dedicated CD release key that boxes accept only
with GitHub's build provenance, every release in a public log, and the owners
told of each release before any box takes it. Releases to other people (a
published app version, the download page) stay manual.

## The gate

Nothing is released or deployed until main's checks passed on that exact
commit (`.github/release/gate.py`):

- the commit is on main, and no tag is named `main`;
- each of `app`, `os`, `proofs`, `deps` and `storage` has a run for the push of that
  commit to main in this repository (never a pull request's, a fork's,
  another branch's or a dispatch's), and its newest run succeeded;
- every check main's protection requires ran in those runs and passed, and
  so did their gate jobs (`app-required`, `os-required`, `proofs-required`,
  `cargo-deny`, `storage-required`) whatever protection names. The list is read from
  `GET /repos/…/branches/main` (`protection`), which any token may read, so
  the workflow's own token can. The merge queue's `queue-tested`, which
  protection requires (docs/design/ci.md, How a merge is allowed), is set on
  pull requests' heads and never on main's commits, so it is left out; with
  it alone required, the gate jobs are the whole list (until 2026-12-22 it
  was asked of main's commits and nothing passed).

Pending, failed, cancelled or missing all refuse.

## The train

`.github/workflows/release.yml`, on GitHub's runners:

- **Workers**, after each commit's checks pass: every Worker whose code or
  declared settings differ from what Cloudflare runs is deployed, then
  checked (below). An older commit never lands over a newer one.
- **Box OS**, nightly: the newest main commit, once it passed the gate, is
  built, signed with the CD key, given build provenance and published, when
  what boxes run changed since the release in force and none went out in
  the last 20 hours. Four runs each night (23:15 to 02:15 in New York); the
  first whose main passed releases. Boxes take it in their 3 to 5 am window,
  in waves, and a failure pauses the rollout (os.md, Updates in waves).
- **The app for David's laptop**, nightly: a Linux AppImage of the newest
  commit that passed, kept as an artifact for two weeks. The laptop's own
  timer (`app/nightly`) checks it end to end with the test account
  (`tests/test-account/live.sh check`) and installs it only if that passes.
  GitHub cannot install on the laptop, and nothing on the laptop holds a key.
- A dispatch is a dry run: it says what would change and changes nothing.

### Workers

`fleet/workers.json` declares every Worker: its code (files, or the flake
package it is built from), main module, compatibility date, every binding,
its secrets by name, cron triggers, custom domains, whether it has a
workers.dev address, and a health check. Binding values come from the
declaration or from the fleet.json field it names. Only what must never be in
a public repository is kept as Cloudflare has it, and the declaration says so
(`keep`): a send_email binding's address, and the controller's DEPLOYMENT,
whose pins say which boxes share a home (addresses.md); its release and admin
keys still come from fleet.json. Secrets are kept by name and never read.

A deploy sends the whole binding list, so it cannot drop one (the alerts
deploy once nearly dropped CONTROL). Each deploy records `DEPLOYED`
(`<commit> <digest>`): the digest covers the code and every value the
repository decides, so an unchanged Worker is not deployed again. After a
deploy, and on every run, `workers.py` checks through the API that every
declared binding is there with its declared value, that nothing undeclared
is, that each secret is set, that Workers Logs and Logpush are off, the crons,
the workers.dev address and the custom domains; then the health check, which
for the controller must answer the new version.

## Keys and secrets

| What | Where | Can do |
|---|---|---|
| Admin key (laptop TPM), spare key (offline) | David's laptop | sign any release; change which keys boxes trust |
| CD release key | the `release` environment's `CD_RELEASE_KEY`; spare at `~/.config/commonty-os/keys/cd-release` | sign a release boxes take only with build provenance from the train |
| Cloudflare token, Workers Scripts edit only | the `release` environment's `CLOUDFLARE_WORKERS_TOKEN` | replace any Worker's code |

The `release` environment admits only main, and only the `workers` and `os`
jobs name it. The workflow has no pull request trigger, every action is
pinned to a commit, each job has the least permission it needs (the `os` job
alone may write releases and ask for an OIDC token), and no event text reaches
a shell command except through `env`. Agents never enter keys or tokens into
GitHub; David does.

## Layers

1. **The gate** (above).
2. **Build provenance.** The `os` job attests `release.json` with
   `actions/attest-build-provenance`: Sigstore's Fulcio certifies the job's
   GitHub OIDC identity and Rekor, a public transparency log run by Sigstore,
   records the attestation. A box takes a release signed with a key fleet.json
   marks as CI's (`releaseProvenance.keys`) only with a bundle
   (`release.json.sigstore.json`) that proves, all checked on the box in
   Rust (`core/cli/src/shared/provenance.rs`): the certificate chains to
   Fulcio as fleet.json pins it and was valid when Rekor took the entry (the
   signed entry timestamp vouches for the time); the entry's inclusion proof
   reaches a checkpoint Rekor signed; the entry is this envelope's statement
   and signature; the envelope is signed by the certificate's key; the
   statement names exactly this `release.json`; and the certificate names
   `release.yml@refs/heads/main` of this repository, the commit the release
   names, the `schedule` trigger, the `release` environment and a
   GitHub-hosted runner. Anything else, including a Rekor v2 entry, refuses.
   The publisher checks the same before uploading.
3. **The release log.** Every release, whoever signs it, is appended to
   `releases.log` in the `index` release: one line per release, signed by a
   release key, each naming the line before it by its SHA-256, counters only
   going up (`shared/releaselog.rs`). A box takes only a release the log has,
   with the bytes it downloaded, and only from a log that extends the one it
   saw last; it keeps the last line it took.
4. **The owners are told first.** The publisher shows each release to the
   alerts Worker (`/v1/release`), which mails the owners once: its number,
   commit, the key that signed it, its boxes. A release signed with a
   person's key is announced on that signature; one signed with CI's key
   only with the release train's own GitHub OIDC token (audience
   `commonty-alerts`), which the Worker checks against GitHub's published
   keys and fleet.json's rule: this workflow on main, for a schedule, in the
   `release` environment, on a GitHub-hosted runner, at the commit the
   release names. The Worker keeps each announced release's SHA-256 and
   tells a box to start only those exact bytes: CI's releases always, and
   people's once announcing began. A number already announced with other
   bytes, one older than the last, or one more than 16 past it is refused.
   Before the first announcement, the last is the newest release a box has
   asked about (or the counter an earlier deploy kept), and with nothing
   known only a person's release can be the first.
   Boxes wait when they cannot ask, so a release published behind the
   publisher's back does not start, and a release nobody meant can be stopped
   before the window by publishing a newer one with the spare key.
6. **CI's key reaches no verifier that cannot check provenance.** Boxes name
   it `ci` and ask for the bundle (layer 2). The controller adopts a box's
   CI-signed release only with the bundle, which the control agent sends
   beside it and the controller verifies with the same code compiled into
   its wasm (`core/updates/provenance`; DEPLOYMENT's `provenance`, its
   `release_keys` people's only). The alerts Worker gets people's keys as
   `RELEASE_KEYS` and CI's only inside `CI_RELEASE_RULE`, used as above. The
   controller does not read the release log; boxes do.
5. **Waves.** Boxes take a release a wave at a time and a failure pauses it.
   None of it runs on a day burning Cloudflare's free limits (past half of
   one, or on pace to run out by midnight UTC; 2026-12-20 took users,
   controller and storage down): the train checks before each Worker it
   deploys and before a box OS release, and the alerts Worker holds every
   rollout until the next UTC day once its hourly check finds one (urgent
   releases aside). Since anyone can burn the budget, a hold is never silent
   and never lasts: each is said in an open issue that mails the admins,
   after two held days in a row the train goes ahead anyway, and an urgent
   dispatch (only people who may write to the repository) deploys the
   Workers past it at once.

## Threats

What each layer stops, and the test that shows it where one can.

**A stolen CD key.** Alone it signs releases no box takes, the controller
does not adopt and the alerts Worker does not announce or roll out: the bundle must
come from the train's own job, which needs GitHub's OIDC token for this
workflow on main, for a schedule, in the `release` environment, at the
commit the release names (layer 2). Publishing also needs write access to the
repository's releases (boxes read nowhere else) and an entry in the log
(layer 3). Tests: `admission::tests::a_stolen_ci_key_alone_gets_nothing_taken`,
`scheduling::a_release_signed_with_cis_key_is_adopted_only_with_build_provenance`
(controller), the alerts Worker's `CI's release is announced only with the
release train's GitHub token, and boxes wait until it is` and `CI's key is
no release key`, `test_release.Declaration.test_cis_release_key_reaches_no_worker_that_cannot_check_provenance`,
`provenance::tests::another_file_commit_or_builder_is_refused`.
Rotate (below).

**A malicious change to the workflow or the code.** It has to merge to main
through protection and the checks first; a pull request's or a branch's run
gets no secret and counts for nothing (layer 1). Merged, it runs with the
key and gets true provenance for its own commit: provenance says which
workflow built which commit, not that the commit is good. What is left: the
owners' notice before the window (layer 4), the public log and Rekor's
record (layers 2 and 3), the waves (layer 5), and review. Tests:
`test_release.Gate.test_a_pull_requests_or_a_forks_run_does_not_count`,
`test_release.Workflow.*` (no pull request trigger, only two jobs see the
environment, no expression in a script).

**A compromised action.** Every action is pinned to a commit, so a moved tag
changes nothing. An action that was malicious at its pinned commit and runs
in the `os` job can read the key and ask for the job's OIDC token, and so
attest a release of its choosing: layer 2 does not stop it. Layers 4 and 5
do what they can, and the `os` job uses only `checkout`, `install-nix-action`
and GitHub's own `attest-build-provenance`; release builds read no cache
other workflows write (only cache.nixos.org's signed paths). The next step
below is what stops it. Test: `test_release.Workflow.test_every_action_is_pinned_to_a_commit`.

**GitHub itself compromised.** GitHub holds the secret and mints the OIDC
tokens, so it can sign and attest anything (layers 1 and 2 fall). It cannot
hide an attestation: Fulcio and Rekor are Sigstore's, not GitHub's, and every
attestation is public in Rekor. It can serve one box a forked log only once:
a box refuses a log that does not extend what it saw (layer 3). It can mint
the train's token, so the alerts Worker would announce what it makes; but
the owners are mailed before any box starts it (layer 4). Tests:
`releaselog::tests::a_rewritten_cut_or_forked_log_is_refused`, the alerts
Worker's `once releases are announced, no box starts one that was not` and
`an announcement is of exact bytes, and never far past the last`.

**A forked or rolled-back log.** A log cut short, rewritten at a line the box
kept, out of order, unchained, going back in counter, or with a line not
signed by a release key is refused, and a release not in the log or with
other bytes is not taken (layer 3). Tests: `releaselog::tests::*`,
`admission::tests::a_log_rolled_back_under_a_box_is_refused`,
`admission::tests::only_a_logged_release_is_taken_once_the_log_is_on`.

**Burning the budget to hold releases back.** Requests to the Workers cost
the free daily limits, so anyone can hold deploys and releases by spending
them. Every hold is said in an issue the admins are mailed about, it lasts at
most two days, and an urgent dispatch goes past it. Tests:
`test_release.Holds.*`, `test_release.Workflow.test_only_an_urgent_dispatch_deploys_past_the_budget_and_a_plain_one_stays_dry`.

**A leaked Cloudflare token.** It can replace any Worker's code, and new code
reads its Worker's secrets; Cloudflare cannot scope a token to one Worker.
Recovery: revoke the token, let the train redeploy from main (or run
`workers.py deploy` from the laptop), then rotate the secrets of every Worker
(the users, mail, storage and controller seeds; their public halves in
fleet.json change with them). The train checks after every deploy that what
runs is what the repository says.

## Rotating the CD key

When it may have leaked, or once a year:

1. David deletes `CD_RELEASE_KEY` from the `release` environment.
2. A new pair on the laptop (`ssh-keygen -t ed25519 -N '' -f
   ~/.config/commonty-os/keys/cd-release`); one pull request replaces the old
   public key in fleet.json's `releaseKeys` and `releaseProvenance.keys`.
3. From that merge, on the laptop: `commonty release --key
   ~/.config/commonty-os/keys/spare`. Boxes take it with the spare key's
   signature; from then on they refuse the old key.
4. David sets the new secret. The next night's release is signed with it.

The CD key never changes which keys boxes trust by itself: such a release is
signed with it and needs provenance from the train like any other.

## Next: rebuilt by boxes

Not built yet. One or more boxes, home3 first, rebuild each release from the
commit it names and must get the same bytes for every box's system before
any box takes it; a box's report of its rebuild joins the gate. That stops
what layers 2 to 5 leave to review and luck: a compromised action or runner
image, and GitHub building something other than the source. It needs the
box systems to build bit for bit the same on two machines, which is not yet
shown, and a place for boxes' signed rebuild reports (the alerts Worker,
beside their release reports).

## The manual signing tools' gate

The tools that sign by hand (below) hold to the same rule, decided
2026-12-14 (David: GitHub is the gate; the separate validation authority
is gone).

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
