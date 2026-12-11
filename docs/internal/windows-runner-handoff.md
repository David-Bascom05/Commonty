# Windows runner: state (2026-12-11)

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

## The lean image (`core/ci/images/windows-lean`): `windows-latest`
- David's decision (2026-12-10): lean first. MSVC Build Tools (C++),
  rustup (stable, MSVC, clippy, rustfmt), Node LTS, Python 3, 7-Zip, over
  the base's Git, Git Bash and PowerShell 7. Two stages: install; restart,
  check every tool and build a crate with MSVC, seal.
- Recorded 2026-12-11 (rustc 1.100.1, Node 26.15.0, Python 3.15.3, 7-Zip
  26.06, Git 2.56.1); 21.1 GiB flattened. Lock in `lock.json`, bundle
  (72 MB) in the `ci-inputs-windows-lean-20261211` prerelease; 1.9 GB of
  downloads fetched again by hash.
- Jobs get the image's PATH and variables from `guest.json` (`path`,
  `env`), written at the seal, and per-job `RUSTUP_HOME` (seeded from
  `C:\rust\rustup`) and `CARGO_HOME` (`homes`). `C:\rust` is read-only to
  jobs; the seal fails if anything on the steps' PATH is writable by them.
- Built by every box that can run Windows VMs (docs/design/ci.md, Runner
  images; home2 first). Next: run app.yml's Windows job on it.

## GitHub's whole tool set (`core/ci/images/windows-full`): later
- runner-images' windows-2025 template staged at its restarts
  (`plan.ps1`), built on no box. Stages 1-4 recorded and stage 5's scripts
  proven in a debug run up to LLVM; stages 6-7 (GitHub's tests,
  `tests.ps1`, and the seal) not yet. Fixes found on the way are in
  `run.ps1` and `compat.ps1` (MSYS2 and Java trust, curl revocation, C:
  growth over WinRE, provisioners without our exception handler).
- Not carried from GitHub's template (plan.ps1 says why): Server features,
  Docker and Compose, Service Fabric, TESTSIGNING, Windows Update, .NET 3.5,
  Sysprep.

## Housekeeping
- `tests/ci/ci-vm-windows-debug.py` is unused (no check names it).
- home1 leftovers (root-only), for David: `/var/lib/commonty-windows-test`,
  `/var/lib/commonty-gate`, `/data/ci-gate*`, fixture records in
  `/data/ci/desired/bafefbad...`.
