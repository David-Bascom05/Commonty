# VM tests in the queue: a plan (not built)

For David to decide. Minutes are medians of successful jobs in recent `vm.yml`
runs; `?` had none in the runs read. A queue run already leaves out a test
whose derivation is main's, so these totals are the case where everything
changed.

**Today:** 49 jobs, 834 machine minutes for the 47 measured, longest 58.
**Proposed:** 28 jobs on a usual queue run, about 520 to 590 minutes, longest
about 40. The 180 minutes of "own files" tests are measured; what merging
saves (65 to 130) is an estimate from the setup each merged job repeats.

Nothing about losing files, unlocking, updates or going back leaves the queue.

| test | min | only it proves | verdict |
|---|---|---|---|
| ci-vm | 15 | a job in a real guest: signatures, encrypted overlay, sealed results | stays |
| ci-vm-thin | 14 | a job's writes are capped by its scratch | merge into ci-vm |
| ci-egress | 17 | a job reaches outward only | merge into ci-vm |
| ci-vm-qemu | 15 | the same job on QEMU | own files |
| ci-vm-thin-qemu | 17 | the cap on QEMU | own files |
| ci-egress-qemu | 15 | the network rule on QEMU | own files |
| ci-vm-commonty | 16 | the Commonty image runs a job | own files |
| ci-vm-ubuntu | 19 | the slim Ubuntu image runs a job | own files |
| ci-ubuntu-root | 16 | GitHub's tools work in that image's root | own files; merge into ci-vm-ubuntu |
| ci-vm-ubuntu-full | 58 | the full image boots and runs a job | own files |
| private-ci-vm | 20 | a private job, sealed from app to app | stays |
| public-ci-vm | 40 | a public job placed by the controller on a stranger's box | stays |
| install | 12 | nothing erased on a failed check; Secure Boot; encrypted pools | stays |
| whole | 14 | one command from a booted stick to a proven box | stays |
| enrolled | 11 | enrolment destroys the install's key | stays |
| sha1 | 13 | an older TPM installs and unlocks | stays |
| unlock | 15 | who may unlock: home, elsewhere, stolen | stays, alone |
| data-disks-2 | 14 | a pulled disk, two data disks | merge: one job with -3 and dead-disk |
| data-disks-3 | 15 | the same with three | merge (as above) |
| dead-disk | ? | a dying disk does not hang shutdown | merge (as above) |
| access | 1 | only the admin's key and declared ports get in | merge with secrets |
| secrets | 2 | only this box's TPM opens its secrets | merge with access |
| alerts | 19 | failures and silence are mailed | merge: one job, one enrolled box |
| memory-vm | 21 | a runaway service is shed, ssh answers | merge (as above) |
| watchdog-vm | 15 | a hung kernel restarts and unlocks | merge (as above), last: it hangs the box |
| storage-boxes | 29 | the whole path: save, read, repair across boxes | stays |
| storage-retention | 10 | no ordinary service can delete retained data | stays |
| storage-disks | 18 | each disk a place of its own | stays |
| storage-protected | 18 | protected over three homes, stays so with one gone | stays |
| storage-expiry | 20 | pinned copies kept 90 days, then gone | stays, alone: moves the clock |
| storage-mixed | ? | released and new boxes repair together | stays |
| storage-speed-net | 25 | the time budgets | own files (storage, transport, network) |
| releases-switch | 28 | only a signed, passed release is taken | stays, alone |
| releases-restart | 36 | a bad release goes back | stays, alone |
| releases-now | 20 | `commonty update` outside the window, going back | stays, alone |
| rollout | 25 | waves; a fall-back pauses the fleet | stays, alone |
| transport-nat | 18 | punching, relays, who is served | merge: one job with copies |
| transport-copies | 14 | copies land in other homes and beat | merge (as above) |
| network-vm | 14 | a member's private network across homes | stays |
| network-mixed-feed | 22 | a released box and a new one stay linked | stays |
| compute-boot | 19 | a computer made by signed orders, isolated | merge: one box |
| compute-egress | 6 | a VM never reaches the home or box | merge (as above) |
| compute-storage | 20 | computers beside the real storage service | merge (as above) |
| control-vm | 26 | a plan is recovered with the controller away; old agent | stays |
| git-vm | 21 | anonymous clone of signed tips only | merge: one box with git-reach |
| git-reach | 16 | the git service sees only what it serves | merge (as above) |
| mail-vm | 13 | the box holds only sealed mail | merge: mail, games, movies |
| games-vm | 2 | the game runner: spec first, no shell injection | merge (as above) |
| movies-convert-vm | 2 | conversions cannot reach each other | merge (as above) |

**Own files** means a path list per test (its image, `core/vmm`,
`core/ci/executor`, `os/services/ci`, `flake.lock`; for speed, storage,
transport and network), run in the queue only when the change touches it.
There is no nightly run here, so nothing moves to nightly.

**What the cuts could let through**
- QEMU (3): a break in the QEMU path from a change outside its list. It still
  runs Windows jobs and images that name no other engine, and the Windows VM
  tests are not in the queue, so these three are its only queue coverage.
- Images (4): a shared change that stops one image from booting.
- Speed: a slowdown caused from outside storage and the network.
- Merges: state one part leaves behind can hide another's first-boot fault;
  a longer job takes longer to say no.

I found no switch that turns home-loss protection off, so its two tests stay.

**Several tests on one machine.** GitHub's free runners come in one size, so
a group is one job that builds once and boots once or in turn. Each part is a
named step that runs even after an earlier one failed, and cleans up. Alone:
unlock, the four update tests, expiry (moves the clock), and anything that
proves a boot.

**State kept between runs.** Release assets, not the 10 GB Actions cache,
which is full.

| what | stale when | size |
|---|---|---|
| compiled crates (#587) | a crate or the toolchain changes (keyed by Nix) | 1.0 GiB measured for one test |
| full Ubuntu image's GitHub stages (#605) | their recipe changes | 20.6 GB measured |
| the enrolled box's disks, used by 8 tests | the box's system changes, which is most runs that test it | not measured |
| a snapshot of booted machines | any machine changes | not tried; I would not start here |
