# Handoff: device storage, and nothing waits for a sync

**What for.** Testing storage across devices, then the owner's rule: nothing a person or program does ever waits for, or is refused because of, a sync; a CI gate keeps it so. Also: one finished feature = one small PR with its tests, finish before starting. The sync engine (a second thread that owns all box traffic) is stopped until the owner decides.

## PRs, in landing order
| PR | head | base | state |
|---|---|---|---|
| #1023 gate: every action listed, `ok` ones run under a held sync | 14b83389b9 | main | ready |
| #1024 Mail held-sync test | 4a72cda18a | #1023 | ready |
| #1025 Passwords held-sync test | d01120f3b3 | #1024 | ready |
| #964 writes and the room question give way; Git actions under a held sync | 836e9bdbeb | old gate branch (#907, replaced) | draft; second read of last commit pending |
| #918 `photos add` waits for no box | 20fa2bfbbe | old gate branch | draft; second look (changes when originals are sent) |
| #597 then #871 shared space: cost of a save | c30a6c6125, 13c6b28199 | main | ready; #871 conflicts in app/org/src/e2e_saves.rs after #597 |
| #591 a folder older than its box catalog takes that in first | 69213ea0f1 | main | ready; second look; will conflict with #704 |
| #534 two-device tests and their page | 4a033704d1 | main | ready |
| #704 a box keeps the newer of a device's catalogs | 48bc46e1d2 | main | draft, on hold for another session's mend (one widening.rs test red without it) |

Merged: #976, #979. Reviews posted: #700 (changes needed), #707 (approve after #700). Unmerged branches that are dropped or replaced: `...-ctq03f-{cut,signal,nowait,cost,engine1,engine2}`.

## Next steps
1. Move #964 and #918 onto #1023 (cherry-pick their own commits; `app/actions.tsv` will conflict), then mark ready.
2. Held-sync rows still `unproven`: about three quarters (Projects, Music, Games, settings, devices, organisations, terminal commands). `file_add`/`file_dropped`/`file_save` of Pages too. main gains actions often, so expect test_actions.py to fail on a stale head.
3. Known waits, not mended: making a repository public waits until every box answered (app/git/src/beside.rs); each Git action takes about 2 s while a box is silent.
4. After #979, design only: reserve room on a box once per batch in blocks, falling back to piece by piece when a block is refused; check how unused grants expire first.
5. One private point, told to the coordinator.

## Build, test, traps
- Tests of signed-in devices can reach the live services. Run cargo with traffic blocked: set HTTP(S)_PROXY and ALL_PROXY to http://127.0.0.1:9 and CARGO_NET_OFFLINE=true (`cargo fetch` first). #1023 fixes the shared helper; app/device/src/device.rs's test helper and tests/hooks.rs still start from the fleet's settings, unchecked.
- `python3 -B -m unittest discover -s .github/tests`; `python3 .github/api.py` rewrites api.txt; `gitleaks detect --config .gitleaks.toml --source . --log-opts=origin/main..HEAD`.
- As root two tests fail that pass otherwise (they use read-only folders): `a_sync_that_failed_part_way_is_not_whole`, `a_photo_from_before_chunk_keys_goes_into_an_album`. One test_vm_plan test fails where a GitHub token is in the environment.
- A thread-local "give way" pass must be taken along, or cleared, on rayon's shared pool (#964).
- Full app crate tests were last run on #1023 before main was merged in again; after that only Python and the held-sync tests. #591, #597, #871, #534 merge cleanly with today's main but were not retested on it.
