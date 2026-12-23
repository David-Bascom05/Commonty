# Fleet repair simulator

`core/storage/fleetsim`: boxes repairing in simulated time. A box of this tree
is the real `Repairer::round` (and, where the tree has it, `urgent_batch`
between rounds); a box of 0.46 is v0.46's own `run_box` (`src/old.rs`, copied
from the tag). Simulated: the disks, the network, the relay's caps, the clock
(`commonty-storage-net`'s `sim-clock` feature, never in a release).

    cargo test --release -p commonty-storage-fleetsim -- --nocapture
    SIM_SEED=<n> ... <class>        replays one schedule
    SIM_SEEDS=<n> ... <class>       runs more
    ... --ignored                   the large fleets

## What must hold

- A lost box: every piece is back within 25 minutes (10 to wait, 10 to
  rebuild, one round to notice).
- No piece is rebuilt while its holder is up: a box of this tree rebuilds only
  after two questions went unanswered and 10 minutes passed since the holder
  last answered it. A question the relay's caps held back was not asked.
- The last copy on a box that is up is never deleted.
- After the owner's device has synced, no double stays but the one storage.md
  allows: the record keeps the lower box.
- A healthy fleet: nothing waiting, no mail, under 100,000 Cloudflare requests
  a day.

`tests/fleet.rs` holds these, over random schedules of questions unanswered,
busy, refused, late or out of date, between boxes and at a box's own store;
long rounds; the relay; 0.46 beside, updated in any order. `tests/breaks.rs`
holds schedules aimed at one fix's claims.

## Limits

- The storage Worker is not run: leases are the real `LocalArbiter`, its relay
  caps and its mail rule are copied from `worker.js`. So the Worker's homes
  are unknown and the fix's fast path for one house is never taken.
- Boxes run one after another, not at once; disk and lease times cost nothing.
- No damaged or lying pieces.
- The signed state boxes will publish (the next design) is not modelled: the
  invariants are stated over what is rebuilt and deleted, so they carry over.
