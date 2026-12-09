# Windows runner: state (2026-12-09)

Branch `ci-windows`, PR #126. Design: docs/design/ci.md (Windows).

## Done and tested
- home1 (Intel, one level): its OEM key activated Windows 11 Home; the
  scan found the key nowhere in the image. A real job through the installed
  executor on a test build of home1 (switched with boot counting, then back
  to 0.28): Secure Boot, TPM, the guest executor as SYSTEM, the steps as
  `runner` (not an administrator, no raw disk, no key in the registry).
- Laptop (AMD, one level): `ci-vm-windows-disks` keeps a job's disks from
  the test VM, `ci-windows-one-level` runs them on the machine and checks
  the output as `commonty-ci-fixture verify` does: passes.
- Found on the way and fixed: PowerShell 7 in the image (the engine runs
  `powershell` steps with `pwsh`); steps get Windows' machine-wide variables
  (`OS` and the rest); `runner` may read and run the guest's `bin\`; the
  exporter by a path Git's bash runs; NVMe disks, not AHCI.
- Nested (`ci-vm-windows`, Windows inside the NixOS test VM) is not a gate:
  QEMU's AHCI crashed there (`ahci_commit_buf`, a command already reset when
  slow Windows resets the port), and once on the busy laptop too. With NVMe
  it is worth one more try.

## GitHub's tool set (`core/ci/images/windows-full`), in progress
- windows-2025 template staged at its restarts (`plan.ps1`), run by
  `run.ps1` from a stage disk the base checks (`windows/stage.ps1`: a copy
  only SYSTEM reaches, manifest MACed with the build's own key), network
  recorded through `ubuntu-full/replay.py`, progress on the serial port.
- Stage 1 recorded (PowerShell modules, WSL, Chocolatey, base config).
  Stages 1-3 being re-recorded on an NVMe base:
  `/home/david-bascom/data/windows-full/rec3` (base `base2`, its stage key
  beside it). Visual Studio is stage 3: Community with GitHub's component
  list less Enterprise's own (`compat.ps1`).
- Left: stages 4-7; `lock.py --drop core/ci/images/windows-full/background.txt`
  (Windows' own traffic carries the VM's device tickets: never in the
  bundle) plus Windows' immutable URL patterns; publish the bundle; a replay
  builder the box runs after its base (`os/services/ci/images.nix`, a
  `windows-full` image needing ~150 GB); check the result on a box.
- Not carried from GitHub's template (plan.ps1 says why): Server features,
  Docker and Compose, Service Fabric, TESTSIGNING, Windows Update, .NET 3.5,
  Sysprep.

## Housekeeping
- `tests/ci/ci-vm-windows-debug.py` is unused (no check names it).
- home1 leftovers (root-only), for David: `/var/lib/commonty-windows-test`,
  `/var/lib/commonty-gate`, `/data/ci-gate*`, fixture records in
  `/data/ci/desired/bafefbad...`.
