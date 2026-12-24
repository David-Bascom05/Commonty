# Testing updates, releases and the box's system

Status: designed 2026-12-23; the items marked built are in the tree.

Covers `core/updates`, the release gates of `core/cli`, `.github/release`,
`app/updater`, `os/` and `workers/alerts`.

## Promises

Lost data and lost keys first.

| # | Never breaks | Written in |
|---|---|---|
| 1 | A box whose own disks and unlock service are fine opens its system disk by itself, after a power cut at any moment, enrolment included | [os.md](../os.md), Unlock; `enrol.sh` |
| 2 | Once enrolled, the recovery key opens every pool | os.md, Recovery |
| 3 | Software goes back, never members' files; old formats stay readable by the release gone back to | os.md, Admin rollback |
| 4 | A box runs only what a release key signed; CI's key also needs build provenance; never older without a signed rollback | os.md, Releases; [releases.md](../../internal/releases.md) |
| 5 | A release is what it says: built from a commit on main that passed every required check | releases.md, GitHub is the gate |
| 6 | The release a box says it keeps is the one it runs and boots | os.md, Bad releases |
| 7 | A bad release goes back by itself: 2 boot tries, 600 s to be healthy, 30 min waiting for the disks; it is not tried again | os.md, Bad releases |
| 8 | A release is healthy only once the box has booted it | os.md, Update order and reboots |
| 9 | A bad release stops at the first box that sees it; waves are a day apart and need 9 in 10 healthy | os.md, Updates in waves |
| 10 | A box offline for months takes the newest release; old and new releases work side by side | os.md, Update order and reboots |
| 11 | The app installs only a newer version signed for that very version, and starts afterwards | [app.md](../app.md), Getting it and updating |

## Today

| Promise | Tested by | Nothing tests |
|---|---|---|
| 1 | VM `unlock`, `sha1`, `whole`, `data-disks-*`, `dead-disk` | A cut during enrolment (now `tests/disks/sim`) |
| 2 | VM `enrolled`, `unlock` (typed disk key) | The recovery copy after a cut (now the same) |
| 3 | VM `releases-now` (a rollback keeps user data) | Persistent formats across a rollback; `--compatible` is a person's word |
| 4 | `core/updates/core` contract tests; `release.rs`, `releaselog.rs`, `admission.rs`, `provenance` tests; VM `releases-switch` | |
| 5 | `.github/release/test_release.py`, `releases/checks.rs` and `publish.rs` tests | |
| 6 | VM `releases-*` check the running system and the profile | A failure part way through (now `tests/updates/sim`) |
| 7 | VM `releases-switch`, `releases-restart` (never boots, no unlock, hangs) | The updater or boot check dying (now the sim) |
| 8 | `update.rs` unit tests; VM `rollout` | Same |
| 9 | `workers/alerts/worker.test.mjs`; `proofs/model/Fleet/Waves.lean`; VM `rollout` | A box that reports health for a release it does not run |
| 10 | `a_trial_an_older_agent_began_still_loads`; VM `releases-switch` (older index) | An older agent and a newer one over the same state; what deployed boxes can parse (both now, see below) |
| 11 | `app/updater` signature and version tests; `app/nightly` on one laptop | An installed app updating to the new build and starting, on any system but that laptop |

### Faults, and why no test caught them

- **Boxes that did not boot (AMD firmware TPM, missing firmware).** Every VM
  test turns redistributable firmware and microcode off and no VM has the
  hardware. Only real hardware finds a new one; what was learned can be held
  by evaluating the box's settings (built: `early-boot`).
- **Three app updates, 2026-12-11, broke accounts on upgrade**: new code on
  data an older release wrote. No test opened an older release's data folder
  with the new app (now item 6).
- **A box handed the index from before a release** (fixed in 1dd68951): VM
  tests serve files from one local server, which has no cache.

### New faults found while building this

All reproduced by the simulators on the code as it was; all fixed here.

1. **A release marked kept that the boot loader never got.** If
   `switch-to-configuration boot` failed (a full boot partition) or
   `systemctl reboot` did, the next run saw the profile already set and said
   the release was kept. The box then ran the old one, never retried, and for
   a release tried by a restart reported itself healthy on it.
2. **The revert timer outliving the keep** (the updater dies, or stopping the
   timer fails): the box ran the old release while saying it kept the new one.
3. **A boot check that died** left the release on trial until something else
   restarted the box, with no more updates; after a switched release it was
   counted as booted without any check.
4. **A box no key opens.** A power cut between `zfs change-key` and
   `zfs set keylocation` on the system pool left it naming a key file that was
   gone, and `boot.sh` loaded the key from that name: both halves and the
   typed disk key were refused.

5. **A disk nobody could open again.** A data disk that was not there while the
   box enrolled stayed under the install's key, which was then erased. The box
   now names it, keeps a way in ([os.md](../os.md), Unlock) and moves it once
   it sees it. The simulator takes the disk away, cuts the power at every step,
   brings it back and cuts again while it is moved.

## How others test this

- ChromeOS updates between two real releases and checks the version and the
  active slot, and interrupts one at 30% with a reboot
  ([test](https://chromium.googlesource.com/chromiumos/third_party/autotest/+/refs/heads/main/server/site_tests/autoupdate_ForcedOOBEUpdate/autoupdate_ForcedOOBEUpdate.py)).
- Android crashes the kernel at random while merging a Virtual A/B update,
  then compares every block
  ([PowerTest](https://android.googlesource.com/platform/system/core/+/e7edfbc91614ad246abfe187b6a68db0ffdf9882/fs_mgr/libsnapshot/PowerTest.md)).
- Flatcar's test fills `/boot` and checks the machine stays on the old
  partition
  ([update.go](https://raw.githubusercontent.com/flatcar/mantle/flatcar-master/kola/tests/update/update.go)),
  the same trigger as fault 1.
- NixOS and lanzaboote fail a generation twice in a VM and check the boot
  loader goes back
  ([test](https://raw.githubusercontent.com/nix-community/lanzaboote/master/nix/tests/lanzaboote/boot-counting.nix)).
  We do the same.
- ALICE found 60 crash faults in 11 applications by looking at every order of
  persisted writes
  ([OSDI 2014](https://www.usenix.org/conference/osdi14/technical-sessions/presentation/pillai)).
- TUF clients share a conformance suite
  ([tuf-conformance](https://github.com/theupdateframework/tuf-conformance)),
  which found ordering and root-rotation faults; a model checker found six new
  attacks on Uptane ([paper](https://lorchrob.github.io/papers/uptane.pdf)).
- In 123 upgrade failures of distributed systems, about two thirds came from
  data passed between versions, and nearly all needed at most 3 nodes
  ([SOSP 2021](https://www.cs.purdue.edu/homes/yonglezh/pub/upgrade-sosp21.pdf)).
- CrowdStrike's 2024 outage passed tests whose data hid a field the code did
  not supply, and went everywhere at once
  ([RCA](https://crowdstrike.com/wp-content/uploads/2024/08/Channel-File-291-Incident-Root-Cause-Analysis-08.06.2024.pdf)).

## What to build

Ranked by faults caught for the work and the seconds. Times are from a
4-core machine.

| # | What | Catches | Runs | State |
|---|---|---|---|---|
| 1 | The real updater with a fault at every command it runs: fail, die, power cut (650 faults) | New faults 1 to 3 | queue, about 50 s | built |
| 2 | The same for enrolment: the real scripts, a fake TPM, ZFS and unlock service, unsynced writes lost (248 faults) | New faults 4 and 5 | queue, about 65 s | built |
| 3 | Signed files as deployed boxes read them: no new field in the index or a rollback order | A release that stops every box updating for good | queue, under 1 s | built |
| 4 | The boot settings real hardware needed, asserted by evaluation | The AMD boot failures coming back | queue, seconds | built |
| 5 | Old agent, then new, a power cut at every step (`sim.py --from`) | Versions side by side over one state | on demand, 12 s after building the old agent | built |
| 6 | Data folders every app release wrote at sign-up, and one this build writes, opened by this build, the users service away and answering: signed in, unlocks, the account is there once it answers; then by 0.13 again (`back.sh`, on demand) | The 2026-12-11 class, forward and back | queue, under 30 s once built; back on demand, minutes | built |
| 7 | An installed AppImage updates itself from a stand-in, stopped while downloading and while writing, then starts and opens an older release's account (`app/updater`, `self_update.rs`) | An update that does not install or start; a cut that leaves no app | queue, about 10 s once built | built for the AppImage; macOS and Windows need their runners |

The first two run in `os.yml`, not as a Nix check: they need mounts of their
own, which a Nix build may not make.

**What stays in VMs.** The boot loader counting tries, the watchdog, the TPM
policy under Secure Boot, ZFS itself. The simulators assume how these behave;
`releases-restart`, `releases-switch` and `unlock` are what hold the
assumption.

**Not worth it now.** More VM cases for crash points (minutes each, and they
cut where the clock allows, not at every step). A new Lean model of the
updater (the faults were in the glue between commands, which a model leaves
out). Fuzzing the release parsers (they read only signed bytes). Mutation
testing across the Nix and shell. Nothing here should be deleted yet: the
`core/updates/core` unit tests and contract tests overlap, but cost
milliseconds.

## For David: going back from a version that does not start

The box does this; the app does not. **Proposal:** keep the last version that
started, and go back to it by itself after two failed starts.

"Started" means the window is up and the account's data opened. A small file
in the data folder names the running version and counts its starts; it is
cleared on "started". At the third start of a version that never cleared it,
the kept one is put back and the bad one is not installed again.

| System | How it goes back | Cost |
|---|---|---|
| Linux AppImage | Keep a copy before the updater replaces it, rename it back | About 180 MB of disk; the least work |
| macOS | Keep the old `.app` beside the new one, swap them | About 25 MB; a signed bundle must be moved whole |
| Windows | Keep the old setup program, run it again | About 20 MB; an installer window shows |
| Linux deb, rpm | Keep the old package, install it again | About 30 MB; asks for the password, so not by itself |
| Android | Not possible: the system refuses an older package, and removing the app erases its data | The fix is a newer release |

- **A version that dies before its own code runs** (a missing library) cannot
  count itself. That needs a small starter beside the app that updates never
  replace: one more program per system, to sign and to get right. Without it,
  only a crash after the program has begun is caught.
- **Data.** Going back is safe only if the old version reads what the new one
  wrote before it failed. Every release would have to keep that, as boxes do
  (promise 3), and be tested for it: item 6 run the other way round.
- **A person can be held on an old version** by whatever makes the new one
  fail for them alone, until the next release.

Roughly: AppImage, macOS and Windows without the starter are a few days with
their tests; the starter and deb/rpm are as much again.

## New libraries

None.
