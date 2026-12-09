//! SQLite rows the controller writes per operation, at most: Cloudflare's
//! free plan allows 100,000 a day for the whole account, and these are what
//! the daily budget (workers/budget/budget.mjs) counts for the controller.
//! `controller_rows_written_a_day` (tests/scheduling.rs) measures each on
//! the engine and storage as they are, at 100 members and 40 boxes, and
//! fails when one is above its number here. A setAlarm is a row besides.
/// An alarm over a fleet with nothing new (the clock written hourly)
pub const ROWS_PER_ALARM: u64 = 1;
/// A box's report with nothing new (a heartbeat, or a stop already taken)
pub const ROWS_PER_REPORT: u64 = 0;
/// A client request and its challenge that change nothing (a job-take with
/// nothing waiting, an allowance read)
pub const ROWS_PER_CLIENT: u64 = 0;
/// The names log's window renewed (every ten minutes): the metadata record,
/// the manifest and the record it replaced
pub const ROWS_PER_RENEWAL: u64 = 3;
/// A box's socket closing: its seen and sequence written
pub const ROWS_PER_CLOSE: u64 = 4;
/// A CI job's call that changes it (submitted, placed, started, reported):
/// its records, the metadata, the manifest and the records they replaced
pub const ROWS_PER_JOB_CALL: u64 = 10;
