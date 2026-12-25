# Handoff: testing of accounts and keys

## Purpose and the user's wishes
Improve the testing of `core/accounts` and what hangs off it. The two disasters are wrong access and locked-out people. The plan is `docs/design/testing/accounts.md` (PR #528).

The user wants a normal pace: one finished feature, one small PR to `main` with its tests, reviewed and merged when green. Tests are the gate. No new libraries without approval (proptest is fine), no `queue` label added by agents, no attribution lines, gitleaks before every push, GitHub runs only through the coordinator, no deploys.

## PRs (all on `main`, one commit each, independent, ready, merge cleanly at `499a8ddc4`)
Land in this order. None has a comment or review yet.

| PR | Branch @ head | What |
|---|---|---|
| #536 | `testing-accounts-handover` @ `5333bda90` | Storage Worker reads the protection mark where the store does. **Live service: second look, and a deploy after merge** |
| #1016 | replaces #708 (my `testing-accounts-signed`); now handled by another session | Signature and content-store tests |
| #757 | `testing-accounts-posting` @ `14d7d3a2f` | Users Worker at its bounds (tests only) |
| #528 | `testing-accounts` @ `de3b52a05` | The testing page (docs only) |

## Pushed, no PR, not in `main`
- `testing-accounts-kept-on` @ `e42eea0bb`: World test that damages the kept users log and its side file. Written on an older base; not run on today's `main`. Next step: rebase, run, open a PR.
- `testing-accounts-unsent` @ `3dba44a2b`: World test for ownership passing on and a ban's purge, as the rules take them.
- `testing-accounts-kept-wip`: **stray, delete it.** It is a copy of a `main` commit with a wrong message; this session was refused the delete.

Other `testing-accounts-*` branches are merged or replaced.

## Tested, and how
Run locally on `6645941c5`; no GitHub run.
- `cargo test -p commonty-accounts-worker -p commonty-accounts-keys -p commonty-accounts` (#757 passes)
- `cargo test -p commonty-storage --test chains --test handover` and `nix build .#checks.x86_64-linux.worker` (#536; also passed on `91f0b24e2`)

## Unfinished
- Gaps found by mutation testing, no test yet: a ban or purge signed over 60 s ago or ahead is refused; a fleet declaration can't take a held name; a guest name can't be linked to an email; the old address is told of an address change; stored content rows load after a Worker restart. Other survivors were not all read. Next: one small tests-only PR.
- Build list in the page: replaying today's log with the last release's rules; key sets against the Lean model; adding a device by box in the World test; real security keys by hand.

## Traps
- Nix can't build from a git worktree here; run checks from the main checkout.
- The Worker check also runs the storage, mail and alerts Workers' tests.
- cargo-mutants (with nextest, from nix, in a scratch folder) takes many hours for `core/accounts`.
- Newer local clippy warns at `core/storage/store/src/retention.rs:396`; not from these PRs.

## Waiting for a decision
- Who sends ownership succession and a ban's purge: proposed to the coordinator, not answered. Do not write it before an answer.
- One private point, told to the coordinator.
