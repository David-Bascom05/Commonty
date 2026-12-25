# Handoff: faster CI

**For.** Making CI fast enough that finished features merge quickly. David's wishes: everything may be kept that makes runs fast, as long as it is the right things, kept efficiently; a release reads no cache; a test is never weakened and a failure never re-run to get green. He asked for small PRs and a normal pace; he also earlier asked to "test everything at once" (grouping).

**Open.**

| PR | Branch | Head | Base | State |
|---|---|---|---|---|
| #471 | `queue-groups` | `ed4e53962` | `main` | ready, no label, not in main |

#471: one queue run covers up to four finished PRs; a red group is split until only the breaker goes out. Needs a CI run and a merge, or closing if PRs should go strictly one at a time (not decided). `main` has moved since it was built; it showed no conflict when last checked.

**Done or dropped.** #470 merged; #505 closed, its work went in with a batch; #654 closed (main already has that work); #518 closed (main no longer caches Lean); #693 closed. Branches `app-ci-fast`, `walk-fast`, `app-slow`, `cache-room`, `two-devices-shared`, `ci/470-*` are leftovers and can be deleted, after the note on `two-devices-shared` below.

**Tested** (#471, on this cloud container only): `tests/ci/queue.sh` 44 of 44 and `.github/tests/test_*.py` pass. Not tested: any CI run of it.

**Not finished, not started.**
- The two-devices story "a shared file reaches a second account" (another topic's #522) is still marked red on its branch. Both causes are in the test's setup: a box takes a users service only over https or on itself, and the story never picked the space. `two-devices-shared` (`ac3b18c86`, built on an older head of #522) fixes both; #768, a similar fix, was closed unmerged.
- CI times with warm caches were never measured against the 45-minute aim.

**Seen once each in that story suite, cause not found:** a shared-file send refused with `StaleContentPolicy` under load (stays queued; the retry was not checked); "a save survives quitting right after it" failed; "files open with one box away" failed with "storage is busy syncing".

**Seen reading part of #772** (git keys, unmerged; read at `62ca4544e`, not rechecked since): `workflows_kept` accepts workflow files matching any branch or tag, so a key without the workflows right could bring old workflows onto main; the `commonty` command path stores up to 2 GiB before checking the key's expiry or rights. The rest of #772 and its stack were not reviewed. Needs a second look.

**Traps and commands.**
- Unset `GH_TOKEN` and `GITHUB_TOKEN` for the `.github` tests and `queue.sh` (`test_vm_plan` fails with a token in the environment). `queue.sh` takes about 4 minutes.
- Regenerate `api.txt` with `python3 .github/api.py` after changing a public function.
- Two-devices stories: Linux, root, `ip`, node; build `commonty`, `commonty-storage-net`, `commonty-mail-box`, then `unshare --net sh -c 'ip link set lo up && exec cargo test -p commonty-two-devices --test stories -- --nocapture'`. A story marked red passes the test and keeps no logs; set `TWO_DEVICES_LOGS` and `TWO_DEVICES_KEEP=1`.
- A test that looks slow only on CI may run older code there than locally: compare the two first.
