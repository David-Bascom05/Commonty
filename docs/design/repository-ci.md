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

A commit is released only when it is on main and the newest **complete run**
of each of the six workflows at exactly that commit passed. One rule, in
`.github/release/gate.py` for the train and `core/cli/src/releases/checks.rs`
for the tools that sign by hand:

- the commit is on the branch main, main's protection requires a check, and no
  tag is named `main`;
- each of `app`, `os`, `proofs`, `deps`, `storage` and `vm` has a run of that
  commit dispatched on main in this repository, titled with the workflow's
  name alone (the queue's and the cache runs name a base), and the newest one
  succeeded. Pending, failed, cancelled or missing refuse, and so does a run on
  another branch, a tag, a push or a pull request.

A complete run asks for every test and leaves out only what already passed on
the same inputs ([ci.md](ci.md), Pull request checks of this repository). So a
commit that passed asks for nothing again, and one more commit on top asks
only for what it touched.

```
.github/release/gate.py start [--app]   what main's head still needs, started
.github/release/gate.py check <rev>     whether it passed, and why not
```

`start` first asks in seconds all that no run can mend (main's protection, the
tag, and with `--app` that the app's version is not tagged yet), then starts
what is missing: the six workflows, and with `--app` the packages, at once.

The tools that sign (`commonty release`, `commonty approve`,
`app/sign-update.sh`, `app/android/sign-release.sh`) ask the same before they
sign; `commonty checks <commit>` asks it alone. The gate is in the tools and
not in boxes or apps, which check signatures only: whoever holds a release key
could sign without it, so the keys stay offline. The release stays bound to
its commit: `release.json` carries it with each box's closure, an app
package's signature with its version. A rollback re-signs what an earlier
release carried and does not ask again.

**No test reaches a live service.** The step after the checkout in every test
job (`.github/no_live.py`) sends each host of ours that `fleet/fleet.json`
pins to nowhere on that runner, and stops the job if one still leads
somewhere. Only what deploys (`release.yml`) and the queue itself do without
it. `.github/tests/test_no_live.py` holds every new job to it.

## The train

`.github/workflows/release.yml`, on GitHub's runners. A merge does not start a
complete run: what the train releases is the newest commit somebody started one
for (`gate.py start`).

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

## VM tests

GitHub is the gate for the VM tests (`vm-test-run-*` checks).
[vm.yml](../../.github/workflows/vm.yml) runs each in a job of its own on a
GitHub-hosted `ubuntu-24.04` runner (4 vCPUs, 16 GB, KVM), sixteen at a time
so that four of the account's twenty machines stay for the other workflows.
KVM is opened to Nix's build users by a udev rule and `kvm` is in Nix's
`system-features`. Which tests a run starts is in [ci.md](ci.md), Pull request
checks of this repository. [check.yml](../../.github/workflows/check.yml)
(`ghbuild`) runs any one check by hand, a VM test the same way.

The flake's other checks run in [os.yml](../../.github/workflows/os.yml).
`.github/tests/test_checks_run.py` fails when a check, a test file or a crate
with tests is added that no workflow runs, and lists what is left out and why.

The Windows guest tests (`ci-vm-windows`, `ci-vm-windows-disks`) run by hand
only, with check.yml: on some of GitHub's Intel runners their guest hangs in
its firmware before Windows starts. What the guest is built from is checked on
every change to it (os.yml, `ci-windows`).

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

The full image's stages and the crates `public-ci-vm` ships take most of an
hour to build. Both are made once, published as release assets of this
repository and named by their hashes in the tree:

- the full image before our stage
  (`core/ci/images/ubuntu-full/stored.json`; ci.md, Runner images);
- the VM tests' crates and wrkflw, as a Nix binary cache in parts
  (`tests/prebuilt.json`, [tests/prebuilt.sh](../../tests/prebuilt.sh)).
  Nix takes a path from it only for that very derivation, so it needs no
  renewing to stay correct: what changed since it was made is built as
  before. vm.yml's build job passes it to the builds as one more substituter.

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

GitHub's runners are Hyper-V guests, so a test's machines are the second level
of virtualization and a VM inside one of them (a CI job, a member's computer)
the third, which on AMD takes most of the CPU for the guest's timer alone.

So the tests whose box starts VMs keep those VMs at the second level: their box is a systemd-nspawn container on the
runner, not a VM ([tests/lib/box-container.nix](../../tests/lib/box-container.nix)),
and the VMs it starts run on the runner's own KVM beside it. These are
`ci-vm`, `ci-vm-thin`, `ci-vm-commonty`, `ci-vm-ubuntu`,
`ci-vm-ubuntu-full`, `ci-vm-windows`, `ci-vm-windows-disks`,
`private-ci-vm`, `public-ci-vm`, `compute-boot` and `compute-storage`;
their other machines (`compute-boot`'s home network, router, internet and
laptop) stay VMs. vm.yml runs such a test's driver itself, as root, in a
systemd scope that delegates its cgroup (`Delegate=yes`): the test's
derivation does nothing but run that driver, which the job checks
(`vm-plan.py only_runs_its_driver`), so the same derivation is the same run, `nspawn`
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
  `evaluation`: Microsoft's evaluation media and its published generic key).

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
merely to permit a retry. An unexplained failure remains blocking. The gate
reads the newest run's result and does not look for earlier failures, so this
one is for whoever starts the runs to keep.

## Validation status

The [storage implementation status](../internal/storage-implementation.md) and
[requirement catalogue](../../.github/storage/requirements.json) track concrete
implementation and final test gaps.

CI provides evidence under stated assumptions, not a claim that arbitrary
hardware failures or defects outside the verified scope are impossible.
