# Handoff: homes known to the app

## What it is for
The owner's ask: "Commonty homes known to the app". The app learns which home each box is in, so protection against losing a home can complete, and a save never fails for want of it.
- Home-loss protection is compiled off (feature `home-loss-protection`). No release runs it.
- Cloudflare is untrusted: it must not store addresses or learn which boxes share a home.

## Branches and PRs
| PR | Head | Base | State | Land |
|---|---|---|---|---|
| #700 `assignment-per-account` | 019b333b5 | main | draft: changes asked for | 1st |
| #707 `homes-split` | 5069437df | `assignment-per-account` | draft: approved by reading, needs a decision | 2nd |

Already in main: #481, #496, #514, #578, #634. Closed as replaced: #658 (in batch 7), #705, #768 (#693 does it). #539 was closed for #559 and #586; #700 still carries its four test commits, so compare with those two before landing.

## Done and tested
One account-wide home assignment that any device signs; homes learned late protect; a device commits saves no commit covers. At the heads above: clippy clean in both builds; all tests of storage (both builds), net, accounts keys, git, mail and the API check pass. Main has moved since; both heads merged with it without conflict at 499a8ddc4, untested there. No GitHub run, no real boxes, no VM test of these heads.

## Next step
The review comments on #700 and #707, none answered yet. On #700:
1. `recovery_client.rs`, `commit_recovery`: `recovery_admission` is cleared before the topology comparison, so failed checks run again after every commit. Keep the old topology in a local first; test: a check that stays failed, two commits, one run. (Confirmed by reading the code.)
2. `newest_assignment`: an older chain's assignment can come from a removed device and carry a huge epoch. Not verified.
3. Two devices seeing different homes may re-issue over each other. Needs a two-device test.
4. The smaller points in that comment. On #707 also: the `kept.home = mate.home` line for a box that is away.

## Traps and commands
- As root, `device::tests::a_sync_that_failed_part_way_is_not_whole` fails (it relies on a read-only folder). Run that binary as another user.
- Flaky, not root-caused: `a_box_that_fails_with_some_members_records_takes_the_others` in `core/storage/store/tests/unsent.rs`, 2 in 30.
- Protection tests are ignored unless the feature is on.
- `unset SSH_AUTH_SOCK`; then `cargo +1.100.1 test --locked --no-fail-fast -p commonty-storage` with and without `--features home-loss-protection`; also `-p commonty-storage-net -p commonty-git -p commonty-git-testing -p commonty-accounts-keys -p commonty-app-device`; `-p commonty-app-mail --features commonty-storage/home-loss-protection`.
- `cargo +1.100.1 clippy --locked --all-targets -- -D warnings` on the same crates, both builds; `python3 .github/api.py`.
- The full set on one head took about 1.5 h with two build jobs.

## Waits for a decision
#707: should a box stop refusing to split a home it once counted as one? Yes: a passing merge (a shared carrier address, a box carried elsewhere for a day) no longer costs a home for good, but a faulty or hostile device of the account could split one. No: close #707. Both PRs want a second look: they change what a box accepts for recovery records.
