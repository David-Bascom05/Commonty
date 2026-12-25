# Handoff: testing updates (app, box system, Workers)

**Purpose.** Show that updating and going back lose nothing: fault tests,
simulators, and local rehearsals of a release. The owner's wishes: finished
features merge quickly, one small PR each with its tests; faults in released
versions are told privately, never written on GitHub.

## Branches and PRs

In main (nothing to do): #612 #625 #626 #641 #660 #683 #711 #728 #760.

| PR | Head | Base | State | To do |
|---|---|---|---|---|
| #713 wrong clock said in words | bb7be3d1e | batch-fixes-7 | draft | onto main (conflict: core/storage/net/src/remote.rs); window walk steps last run before batch 7 |
| #647 self-update test on macOS/Windows; cut Windows update | a37d08bc7 | claude/app-self-update | draft | its 2 commits onto main (conflicts: app.yml, docs/design/app.md); never ran on real macOS or Windows |
| #667 every release's data folder | 5dd6a36bf | claude/app-self-update | draft | its 1 commit onto main (merges cleanly), base main |
| #628 releases-switch in two halves | b568de5f3 | claude/releases-switch-faster-2 | draft, never run | needed only if releases-switch still exceeds 15 min; conflicts in tests/ |

Land #713, #667, #647; #628 only if needed. #524 closed (its test landed with
#641). #712 closed (not wanted). Each rebase needs a new branch (no force push).
`claude/app-self-update-systems` has an unpushed merge of an old batch branch in
the old session: drop it. `claude/storage-goback`: a VM test, no PR, not for
main as is. `wip/update-rehearsal`: rehearsal scripts, see its README.

## Done and tested

Last rehearsal: from app 0.14 / box OS 0.47 to batch 7 (797004502), three boxes,
two made-up accounts. Workers first, one box first, a device first, a device six
days behind, going back one device version: nothing lost. Known only: a Pages
database row deleted on the new version still shows on 0.14. A 60 MB attachment
reads on 0.14; a public bucket serves from the local bucket program.

**Deploy order:** storage, controller, mail, users, alerts, devices, boxes.
Alerts and controller must precede boxes (a box on battery). publish-declared
only when every member's devices and all boxes are updated.

**Not tested:** real Cloudflare, a real box or NixOS update, hole punching,
phones, a release build of the app with #760, the AppImage and Nix package.

## Traps

- Block live hosts in /etc/hosts before any local run (it gets reset between
  turns); `commonty` account commands default to the live users service.
- libfaketime needs FAKETIME_NO_CACHE=0 (1 gives false failures). After a clock
  jump restart the boxes, and expect one refused mail until the member list is
  resent.
- A photo add can answer ok with a per-file error inside.
- Screen items list attachments as `commontyAttachments`.
- NSS in tests needs a HOME of its own.
- App tests: `COMMONTY_TRUST_TEST=1 cargo test -p commonty-app --lib`.
- Linker hides static libraries' symbols in the Linux app (app/tauri/build.rs);
  keep that.

## Waits for a decision

- Members' alerts by mail: planned, not built; it would let Cloudflare link a
  box to its owner.
- The app's way back from a version that does not start (design in main, #626).
- Relay limits: Workers' limits stay off until a sync costs far fewer frames.

## Private

Two private points, told to the coordinator.
