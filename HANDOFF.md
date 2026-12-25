# Handoff: storage boxes over the Cloudflare relay

**For:** boxes that only the relay joins must repair themselves within the
relay's daily and minute limits, lose nothing, and never leave a piece without
its record. Wishes and decisions so far: prove a fault with a test before
claiming it; never loosen a limit or a test; small PRs to main, each with its
tests; public texts say only what the code does now. The rollout order agreed:
the Worker's lease change, then the boxes one by one, then the relay limits.

## Branches and PRs, in the order to land

| PR | Branch, head | Base | State |
|---|---|---|---|
| #762 | `relay-record-reserve` `cb31cecc9` | main | ready; changes a live service (storage Worker) |
| #692 | `relay-restart` `6cd97cf53` | main | ready; changes a box |
| none | `relay-measures` `3f4c874ba` | on #762 | WIP: a measuring tool, not to land as it is |
| #668, #669 | `relay-emptied-disk`, `relay-one-piece-a-box` | | closed, in main with batch 7 |
| none | `claude/relay-faults-opus-kaad5h` `3dad42345` | old | fault tests of the first rounds; some outdated, not to land |

#762 and #692 do not depend on each other. #762 goes live no later than the
Worker's relay limits.

## Done and tested

- **#762:** the last 60 of a mailbox's 1,000 frames a day take only a receipt,
  an account or a record, six for each sender. Whole boxes, 12 of them with 144
  pieces: a record waited 59 minutes at most in 24 runs; without it 10 hours or
  more in 10 of 12.
- **#692:** a box keeps its day's count of frames and what the others last said
  (`relay-day.json`, `relay-told.json`). Started 8 times a day it sends 93
  frames, as one left running; before, 304 to 329.
- Both together on main at `91f0b24e`: 86 storage Worker, 8 budget and 946
  storage crate tests passed. Not run: VM tests, GitHub runs, a real box or
  Worker, main after `91f0b24e`.

## Unfinished

Nothing in the two PRs. Next step: a look at each by someone else, then land.
#671 (another session's) is reviewed: main does its work since `6e2599a8`, and
closing it is suggested in the comment there.

## Known limits and traps

- The 60 frames are enough for about 20 boxes caught between a piece and its
  record at once. Members' devices have no part in them.
- Pieces have 60 frames a day less, so the last may wait one more midnight.
- A box that lost 80 pieces' worth of a neighbour rebuilds about 23 a day; the
  daily frames set that pace.
- One `CARGO_TARGET_DIR` for each worktree: a shared one links the other
  branch's library.
- Do not edit `worker.js` in place to see a test fail while another run reads
  it; copy the folder.

## Commands

```
cargo test -p commonty-storage -p commonty-storage-core -p commonty-storage-net
(cd workers/storage && node --test worker.test.mjs)
(cd workers/budget && node --test)
python3 .github/api.py --check
# on relay-measures; OLD=1 is without the reserve
N=12 SETS=144 MEMBERS=3 AT=3600 cargo test -p commonty-storage-net \
  --test relay_measure -- --ignored --nocapture
```

## Waits for a decision or a second look

- #762 (live service) and #692 (boxes): the second look.
- Whether members' devices should have part of the reserve for their records.
- One private point, told to the coordinator.
