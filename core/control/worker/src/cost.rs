//! SQLite rows the controller writes per operation, at most: Cloudflare's
//! free plan allows 100,000 a day for the whole account, and these are what
//! the daily budget (workers/budget/budget.mjs) counts for the controller.
//! `controller_rows_written_a_day` (tests/scheduling.rs) measures each on
//! the engine and storage as they are, at 100 members and 40 boxes, and
//! fails when one is above its number here. A setAlarm is a row besides,
//! and so is the one-row snapshot each save that writes anything adds
//! (glue.rs), counted in the numbers below.
/// An alarm over a fleet with nothing new (the clock written hourly)
pub const ROWS_PER_ALARM: u64 = 1;
/// A box's report with nothing new (a heartbeat, or a stop already taken)
pub const ROWS_PER_REPORT: u64 = 0;
/// A client request and its challenge that change nothing (a job-take with
/// nothing waiting, an allowance read)
pub const ROWS_PER_CLIENT: u64 = 0;
/// The names log's window renewed (every ten minutes): the metadata record,
/// the manifest, the record it replaced and the snapshot
pub const ROWS_PER_RENEWAL: u64 = 4;
/// A box's socket closing: its seen and sequence written
pub const ROWS_PER_CLOSE: u64 = 5;
/// A CI job's call that changes it (submitted, placed, started, reported):
/// its records, the metadata, the manifest, the records they replaced and
/// the snapshot
pub const ROWS_PER_JOB_CALL: u64 = 11;
/// A box's ask for its things' placements on the private networks (twice a
/// day, and on a hint): signed afresh, nothing kept
pub const ROWS_PER_NET_ASK: u64 = 0;
/// A member's call that changes a computer (made, started, stopped,
/// deleted, restored, purged): its record, the box's orders, its placement on the network,
/// the metadata, the manifest and the snapshot (measured: 6)
pub const ROWS_PER_COMPUTER_CALL: u64 = 6;
/// A box's ask for the orders for its computers: signed afresh, nothing kept
pub const ROWS_PER_COMPUTE_ASK: u64 = 0;
/// A box's ask that says what came of the orders it handed on (the agent
/// holds successes until it has handed on all that waited, so a computer
/// made and started is one): the box's orders, the manifest and the
/// snapshot (measured: 3), and the computer's record when one failed or a
/// purge is done
pub const ROWS_PER_COMPUTE_REPORT: u64 = 4;
/// A hint a box could not be sent at once (pace.rs), kept until its minute
/// rolls over: its row written, rewritten when the other kind joins it, and
/// deleted once sent. Nothing for a hint sent at once
pub const ROWS_PER_KEPT_HINT: u64 = 3;
/// A member's game server made (as a computer: its record, the box's
/// orders, its placement, the metadata, the manifest and the snapshot;
/// measured: 6)
pub const ROWS_PER_GAME_CREATE: u64 = 6;
/// A chip-in given or taken back: the server's record, the manifest and
/// the snapshot (measured: 3), and the box's orders when it stops the
/// server
pub const ROWS_PER_CHIP_IN: u64 = 4;
