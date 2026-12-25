# Handoff: testing and mending storage on boxes

## What this is for
Better tests for how boxes keep files, and mends for what they found. Later jobs came from the coordinator: sync cost, a full disk, one stored format for long lists.
David's wishes: a normal pace; one finished feature, one small PR to main with its tests; the coordinator merges; no `queue` label; GitHub runs only when the coordinator names them; this repository is public. Commits by David Bascom, no attribution or session lines; gitleaks before each push.

## Branches and PRs
Branch names start `claude/commonty-storage-boxes-testing-uuhaeh` (shown as `…`). All open PRs are against `main` and merged cleanly with it when this was written.

| Order | PR | Branch, head | State | Note |
|---|---|---|---|---|
| 1 | #980 no catalog resend after a restart | `…-told` bc379eea9 | ready | changes what a device sends |
| 2 | #998 room kept on a full disk | `…-reserve` e47a9929e | ready | for the box release **after** the coming one |
| any | #762 relay record reserve | `relay-record-reserve` cb31cecc9 | ready | changes the live storage Worker when deployed; another session wrote it too |
| any | #579 clean-up of retired data | `…-cleanup` dbe575d52 | ready | decides when data is deleted; only in builds with home-loss protection |
| – | #967 one paged list (design) | `…-sharedlist` 2c7637269 | draft | design in the PR text; **no code until David decides** |

No PR: `…-synccost` 59bdb6461 (an ignored measurement, `tests/sync_cost.rs`), `…-windiag` 02fff8362 (CI probes, not for merging). Merged or replaced, safe to delete: `…`, `…-b6`, `…-b7`, `…-claim`, `…-replug`, `…-replug2`, `…-replug3`, `…-watchdog`.

## Tested, and not
- #980: `tests/told.rs`, the storage check, the app's device tests. The protected storage check was run before its last commit only.
- #998: `tests/full_box.rs`, both storage checks.
- #579: both storage checks, clippy, at its head.
- Not run for any of them: VM tests (no KVM here), Windows, macOS.

## Unfinished, and next steps
Nothing is half-written.
- "Still here": before hourly telling becomes daily, a test that repair starts no sooner and no later. From reading the code: a running device skips a resent catalog whose mark is unchanged, box repair times its own requests, and the hourly send also wakes followers. No new kind of object seems needed. The coordinator has not answered.
- #967: David's decision on the stored format. Its cost per new file is an estimate, not a measurement.
- Windows guest that sometimes does not get through firmware in CI (#456): narrowed to the exchange with the virtual TPM, cause not found. Next: print the whole firmware log of one good and one bad boot (needs a go-ahead). My comment on #456 says the firmware hung; in the probes it went on and idled, so that overstates it. Removing the TPM from Windows jobs is David's call.

## Traps and commands
- Storage: `nix build "git+file://$PWD#checks.x86_64-linux.storage"` (and `-with-protection`). Here one `ffmpeg` sandbox test fails (no IPv6).
- A change to the storage client also needs the app's tests, which I missed once on #980:
  `nix develop .#commonty-app -c bash -c 'export COMMONTY_FLEET=$PWD/fleet/fleet.json; cargo test -p commonty-app-device'`
  Here 15 of its library tests fail, the same with `main`'s `client.rs`; cause not looked into.
- Clippy with `-D warnings` needs `-A clippy::drop_non_drop -A clippy::needless_range_loop` for code already on `main`.
- A test disk that reports little free space but takes every write proves nothing: make it refuse writes too.
- A box whose marker file is gone still lists and refuses every write.

## Waiting for a decision or a second look
David: the stored format (#967). Second look: #980, #998, #762, #579. Also private points, told to the coordinator.
