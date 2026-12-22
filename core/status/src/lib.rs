//! The typed state every service broadcasts (docs/design/uptime.md). Defined
//! here once: the Rust services use these types, and `workers/status/types.js`,
//! which the Workers and the pages use, is generated from them (`js`; a test
//! holds the committed file to it).
//!
//! A beat carries the errors the service has now. Its state is computed from
//! them and never sent, so no service can say it works while carrying an error
//! that means it does not.

mod beat;
mod judge;
mod js;
mod services;

pub use beat::*;
pub use judge::*;
pub use js::js;
pub use services::*;

/// a service says how it is at least this often
pub const BEAT_SECS: u64 = 300;
/// and this much later it is down: a missing broadcast is downtime
pub const GRACE_SECS: u64 = 90;
