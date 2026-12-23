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

Nothing is released or deployed until GitHub's run records prove the commit
tested whole (`.github/release/gate.py`, `core/cli/src/releases/checks.rs`,
alike; main runs no CI, docs/design/ci.md). A queue run tests only what
differs from the main it was built on, so the gate proves a chain: from the
commit back along main's first parents (at most 100: about every hundred
merges a full run is needed anyway), each is a merge the
queue made whose run passed, as below, until a commit with a full run: each
floor workflow dispatched on main at exactly that commit with no base (its
title the workflow's name alone), every required check passed, and
`MUST_RUN`'s jobs run, none skipped (storage's `tests`, and at least one
`vm (…)` job: a full run has no base, so every VM test runs). An admin merge breaks the chain; only a
full run of the released commit itself closes it then, started by hand
(the refusal prints the command; docs/design/ci.md has it). For each commit
of the chain:

- the commit is on main, and no tag is named `main`;
- the queue made it: a merge whose two parents are main before and the pull
  request's head, with the tree of the queue's commit built from exactly
  those two (its message names them as `Queue-Base` and `Queue-Head`, on
  `queue/<Queue-PR>`, both full commit ids);
- each of `app`, `os`, `proofs`, `deps`, `storage` and `vm` has a run of that queue
  commit that is GitHub Actions' own dispatch on its queue branch, titled
  exactly `<workflow> queue/base <Queue-Base>`, in this repository (never a
  push, a pull request's, a fork's or a dispatch by hand), and its newest
  run succeeded; a skipped `MUST_RUN` job counts only beside a `changes` job
  that passed;
- every check main's protection requires ran in those runs and passed, and
  so did their gate jobs (`app-required`, `os-required`, `proofs-required`,
  `cargo-deny`, `storage-required`, `vm-required`) whatever protection names. The list is read from
  `GET /repos/…/branches/main` (`protection`), which any token may read, so
  the workflow's own token can. The merge queue's `queue-tested`, which
  protection requires (docs/design/ci.md, How a merge is allowed), is set on
  pull requests' heads and never on main's commits, so it is left out; with
  it alone required, the gate jobs are the whole list (until 2026-12-22 it
  was asked of main's commits and nothing passed).

- every attempt of those runs, from GitHub's own job data: the newest
  complete and green; an earlier one only green or given no machine (its
  only failures jobs with no runner and no step started, plus the gate job
  reporting them: the merge queue's rule, kept in `gate.py` so it runs alone, the same
  cases tested in both gates from `core/cli/src/releases/no_machine_cases.json`).
  Only such an attempt's failed checks are set aside; a job that got a
  machine and failed, was cancelled or timed out in any attempt refuses the
  commit, however green the newest attempt is (a flaky test re-run to green
  is never released). Job data not read refuses. Both gates read every
  attempt's check runs (`filter=all`): until 2026-12-22 the CLI read only
  the latest of each name, and gate.py refused every re-run.

Pending, failed, cancelled or missing all refuse.

**No test reaches a live service.** The step after the checkout in every test
job (`.github/no_live.py`) sends each host of ours that `fleet/fleet.json`
pins to nowhere on that runner, and stops the job if one still leads
somewhere. Only what deploys (`release.yml`) and the queue itself do without
it. `.github/tests/test_no_live.py` holds every new job to it.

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

Decided by David 2026-12-14 (on GitHub's own runners since #311, 2026-12-17):
GitHub is the gate for the VM tests (`vm-test-run-*` checks).
[vm.yml](../../.github/workflows/vm.yml) runs each in a job
of its own on a GitHub-hosted `ubuntu-24.04` runner (4 vCPUs, 16 GB, KVM),
sixteen at a time (`max-parallel: 16`, `fail-fast: false`, each job at most 150
minutes; its steps are `.github/actions/vm-test`), the longest first, so that
no long test is left alone at the end: a test's time is the longest its job
took in vm.yml's last five runs, as GitHub records them, and the minutes in
`.github/vm-times.json` where GitHub has none (`.github/vm-order.py`; a test
with no time at all first). The account runs at most twenty jobs at once (the
most seen in the run history of 2026-12-21/22, with five Macs). The queue
dispatches vm.yml last (`.github/queue.py`, `GATES`), so the app, os, proofs
and storage jobs queued first start first, and four machines stay for the
jobs that come after them. At ten, a queue run's 42 tests of 15 to 25 minutes
took 75 to 90 minutes while ten machines stood idle once the app was done
(#508); at sixteen, about 55. The cap was three while every pull request ran its own CI: the whole
matrix at once, about 45 jobs, took every runner and starved every other
workflow (2026-12-22). Its
`vm-required` job is an ordinary required check. KVM is opened to Nix's
build users by a udev rule and `kvm` is in Nix's `system-features`. A failed
VM test fails the check: nothing is advisory or inconclusive, nothing is
retried. A queue run leaves out only what is the very same derivation at
main's head ([ci.md](ci.md), VM tests of this repository). [check.yml](../../.github/workflows/check.yml)
(`ghbuild`) runs one check, a VM test the same way, one run per check and
commit at a time (its `concurrency`; ghbuild follows a run already going
rather than send the same dispatch again). vm.yml runs for the merge
queue's dispatches and by hand, never on a pull request's push.

The flake's other checks run in [os.yml](../../.github/workflows/os.yml):
the quick ones on every change (`checks`), the crates' tests and what builds
them in three jobs (`rust-checks`) on any change but notes and proofs.
`.github/tests/test_checks_run.py` fails when a check, a test file or a
crate with tests is added that no workflow runs, and lists what is left out
and why.

One exception, until it is fixed: the Windows guest tests (`ci-vm-windows`,
`ci-vm-windows-disks`) run in vm.yml's `vm-windows` job, which
`vm-required` does not wait for. On GitHub's Xeon 6975P-C runners their
Windows guest often hangs in its UEFI firmware before Windows starts (one
vCPU busy, the guest's memory never touched), in the image build as well as
in the job; on AMD EPYC and other Intel runners they pass. A failure there
is shown on a run by hand (the job may fail without failing the
run, `continue-on-error`; the merge queue's runs leave it out, as the queue
waits for a whole run and a hung guest would hold it for hours), and it
moves back under `vm-required` once the hang is found and fixed. The
release gates leave its jobs out too (`ADVISORY` in `.github/release/gate.py`
and `checks.rs`). So `vm-windows` runs only outside `queue/`, and no queue run
builds the Windows guest. What it is built from is checked in every queue run
that reaches it: os.yml's `ci-windows` job runs `cargo check` of core/ci's
four Windows crates for `x86_64-pc-windows-gnu` when a change touches them,
what they depend on, the lock or the toolchain (`.github/changes.py`,
`ci_windows`), a few minutes. A Linux-only module used from code the guest
builds broke it once, and only `vm-windows` found it (batch 4).

`vm-required` also passes when the change reaches no VM test (`changes.py`,
`vm`: only notes or the Lean proofs changed: anything under `.github` runs
them all).

The jobs run on GitHub's machines, never one of ours, so a fork's pull
request runs them like any other workflow; no workflow uses
`pull_request_target`, and `.github/tests/test_workflows.py` (run by
os.yml's `checks` job, with the other workflow tests and the merge queue's,
once a queue run) checks that, and that no workflow names a self-hosted
runner.

### VM tests' builds

A VM test builds its machines from an empty store, so most of its time is
compiling Rust. There are two builds of the same code:

- **shipped**: what a box, a member and a release get;
- **test** ([core/test-build](../../core/test-build/default.nix)):
  third-party crates at opt-level 1, every crate in 16 codegen units, wrkflw
  without LTO, and one feature set for the crates the binaries share, so a job
  compiles each once rather than once for each binary. It is an overlay on the
  test's package set; nothing shipped is built through it.

A test uses the test build unless [tests/default.nix](../../tests/default.nix)
lists it in `shipped`, with the reason: the install and releases tests, one
storage test, one CI test, the full Ubuntu image's test (the image it boots is
the one a box builds), every test that holds something to a time (the
`vm` helper refuses one that asserts a time on the test build), and the
security tests whose proof is who is refused or what stays sealed or
isolated. No budget differs between the two.

What the test build must not do to a security test, and what holds it:

- a feature that accepts more (`hazmat`, `legacy`, `insecure`, a test hook)
  reaching a binary that did not ask for it: such features are never shared
  between binaries (the `vm-builds` check);
- the packages a test-build machine takes drifting from the flake's: the
  `vm-builds` check compares them.

#### What is built once and taken by hash

On 2026-12-23 `ci-vm-ubuntu-full` took 50 to 60 minutes and `public-ci-vm`
38 to 44, while their tests themselves ran in under a minute. The full
image's test spent 48 minutes building GitHub's stages; `public-ci-vm` spent
all but a minute or two compiling (2,003 derivations, 1,253 of them crates),
every one again in every run. GitHub's Actions cache is full and nothing paid
is used, so both are made once, published as release assets of this
repository (free, at most 2 GiB a file, no limit on their number's total
size or downloads) and named by their hashes in the tree:

- the full image before our stage
  (`core/ci/images/ubuntu-full/stored.json`; ci.md, Runner images);
- the VM tests' crates and wrkflw, as a Nix binary cache in parts
  (`tests/prebuilt.json`, [tests/prebuilt.sh](../../tests/prebuilt.sh)).
  Nix takes a path from it only for that very derivation, so it needs no
  renewing to stay correct: what changed since it was made is built as
  before. `vm-test` passes it to the builds as one more substituter;
- the Ubuntu slim roots that `ci-vm-ubuntu` and `ci-ubuntu-root` boot, the
  same way but pinned apart (`tests/prebuilt-root.json`, made by the same
  `prebuilt.sh make`), so only those two jobs download them. Each job says
  whether its root was fetched or built, and in how long.

What it saves, measured on 4 cores as GitHub's runners have (the six
packages `public-ci-vm` builds, 1,255 crates and engines, 1.0 GiB stored):

| stored | building takes |
| --- | --- |
| nothing (as before) | 44.7 minutes (the runner: 38 to 43) |
| all of it, our crates unchanged | 20 seconds |
| third-party crates only (every crate of ours changed) | 20.3 minutes |

So `public-ci-vm` should take about 5 minutes when a change leaves our crates
alone and about 25 when it changes the lowest of them: the crates are built
as they ship, once for each binary's features, and ours are then most of the
work. The full image's test should take 8 to 12 minutes with its disk stored
(an estimate: the disk, 20 to 25 GiB, has not been made, and no run has
downloaded one).

Neither changes what a test builds or runs. Both are made on a machine with
KVM (`stored.sh make`, `prebuilt.sh make`) and published by hand; until then
the tests build everything.

Threats, each with its test:

- an asset changed or swapped: its hash is in the reviewed commit, and a
  mismatch stops the job (`.github/tests/test_prebuilt.py`, `vm-builds`);
- a crate from the cache that is not what this tree builds: Nix asks for a
  derivation's own output path, never for a name;
- an asset gone: the test builds, as before (`test_prebuilt.py`);
- the cache reaching a release, a box or a member: only the VM test jobs
  read it; releases are built elsewhere and boxes never name it.

GitHub hands a job an Intel or an AMD machine, about half each (two runs of
2026-12-17: 38 Intel, 47 AMD EPYC 7763, 9V45 and 9V74). Both are Hyper-V
guests, so a test's machines are the second level of virtualization and a
VM inside one of them (a CI job, a member's computer) the third. On Intel
the third level is mostly fast (`ci-vm` in 2 to 3 minutes on Xeon 6975P-C;
`ci-vm-commonty` still crawled on a Xeon Platinum 8573C). On AMD it is not:
Hyper-V gives the runner no VGIF and, on 9V45 and 9V74, no LBR
virtualization, so each exit of the third-level guest costs about nine
exits of the test machine to the runner's KVM (VMRUN, STGI, CLGI, a
DEBUGCTL read, the timer's TSC-deadline write, interrupt windows), at about
150 microseconds each; a Linux guest's own 1,000 Hz tick alone then takes
most of the CPU (`ci-vm`'s job VM: 4 minutes 45 seconds of CPU in 5 minutes,
still booting). The test machine's clock source (`acpi_pm` as NixOS tests
set it, or `kvm-clock`) does not change that.

So the tests whose box starts VMs keep those VMs at the second level
(David, 2026-12-19): their box is a systemd-nspawn container on the
runner, not a VM ([tests/lib/box-container.nix](../../tests/lib/box-container.nix)),
and the VMs it starts run on the runner's own KVM beside it. These are
`ci-vm`, `ci-vm-thin`, `ci-vm-commonty`, `ci-vm-ubuntu`,
`ci-vm-ubuntu-full`, `ci-vm-windows`, `ci-vm-windows-disks`,
`private-ci-vm`, `public-ci-vm`, `compute-boot` and `compute-storage`;
their other machines (`compute-boot`'s home network, router, internet and
laptop) stay VMs. vm.yml runs such a test's driver itself, as root, in a
systemd scope that delegates its cgroup (`Delegate=yes`): the test's
derivation does nothing but run that driver, which the job checks
(`vm-plan.py named`), so the same derivation is the same run, `nspawn`
included (the driver's own, from Nix). It does so after loading the
runner's ZFS module and installing machined (`systemd-container`); nspawn
registers the container with machined, which delegates the container's
cgroup in turn. The container gets the host's `/dev/kvm`, `/dev/net/tun`,
`/dev/zfs`, `/sys/module` (libzfs reads the module's version there) and
`/var/lib/commonty-test-zfs`, where the CI spool's pool is a sparse file
the host's kernel opens at the same path
([tests/ci/zfs-spool.nix](../../tests/ci/zfs-spool.nix)).

What each still proves, unchanged: the executor and the compute service as
installed (their NixOS modules, units and users) start real KVM guests with
encrypted disks; a job's isolation (no host paths, no network device, the
artifact only through the result channel, the attempt's ZFS dataset with
its quota, the attempt unit's `MemoryMax` and `CPUQuota`, everything of the
job gone afterwards); the box's nftables rules for the CI and compute
users; a computer's disk, its NIC on the owner's private network and its
egress rules; storage access from a computer.

What changes in coverage:

- A queue run may leave such a test out like any other, though the runner's
  image may have changed since main's head was tested: no change under test
  can alter it, and GitHub does so for every pull request alike.
- The box's kernel is the runner's (Ubuntu's, 7.0 in December 2026), not
  the box's NixOS kernel, and its ZFS module is Ubuntu's (2.4.1 under the
  box's 2.4.3 tools). The box's own kernel, initrd, boot and kernel
  modules are not exercised by these tests; `install`, `whole`,
  `enrolled` and the other box tests still boot it as a VM.
- The container shares the runner's kernel, so `boot.kernel.sysctl`,
  kernel module loading and udev in the box's configuration do nothing
  there; the box's memory is the runner's (16 GB), not a VM's.
- Ubuntu's AppArmor refuses unprivileged user namespaces, which passt (a
  Cloud Hypervisor VM's network, ci.md VM engines) needs for its sandbox and
  a box allows: the workflows set `kernel.apparmor_restrict_unprivileged_userns=0`
  on the runner, beside its KVM setup.
- Its network is veth pairs on host bridges rather than QEMU NICs, and
  the runner's bridges carry the vlans' host addresses.
- These tests need a host with the `zfs` module, `/dev/kvm` and root:
  `nix build .#checks.x86_64-linux.<name>` (the Nix sandbox) no longer
  runs them; build `.driver` and run it as vm.yml does.
- `ci-vm-windows` builds its image in the job (`core/ci/images/windows`,
  `evaluation`: Microsoft's evaluation media and its published generic key
  for the edition), instead of one added to the store by hand; the job
  takes up to 330 minutes. `tests/ci/windows-image.json` is no longer used.
  With Windows one level down it showed a real fault: the executor left
  QEMU 256 MiB of the job's memory over Windows' RAM, its attempt unit sat
  at `MemoryMax` and Windows barely ran (5 minutes of CPU in the job's 30);
  a Windows guest's QEMU now has 768 MiB (`vm.rs`, `WINDOWS_OVERHEAD_MIB`).
  On AMD the image still took 89 minutes to install and the job did not
  finish in 30: Windows 11 Enterprise starts its own hypervisor for VBS
  when it sees VMX or SVM, one more level. Windows guests now get no
  VMX/SVM and Hyper-V's enlightenments (`vm.rs`, `WINDOWS_CPU`, and the
  image builders): on an EPYC 7763 the image installs in 16 minutes and
  the job takes a minute, as on Intel.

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
