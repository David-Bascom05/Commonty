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

Decided by David 2026-12-14 (on GitHub's own runners since #311, 2026-12-17):
GitHub is the gate for the VM tests (`vm-test-run-*` checks).
[vm.yml](../../.github/workflows/vm.yml) lists them, then runs each in a job
of its own on a GitHub-hosted `ubuntu-24.04` runner (4 vCPUs, 16 GB, KVM),
all at once (`fail-fast: false`, each job at most 150 minutes); its
`vm-required` job is an ordinary required check. KVM is opened to Nix's
build users by a udev rule and `kvm` is in Nix's `system-features`. A failed
VM test fails the check: nothing is advisory or inconclusive, nothing is
retried or skipped. [check.yml](../../.github/workflows/check.yml)
(`ghbuild`) runs one check, a VM test the same way.

The jobs run on GitHub's machines, never one of ours, so a fork's pull
request runs them like any other workflow; no workflow uses
`pull_request_target`, and `.github/tests/test_workflows.py` (run by
vm.yml's `list` job) checks that, and that no workflow names a self-hosted
runner.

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
systemd scope that delegates its cgroup (`Delegate=yes`), after loading the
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
