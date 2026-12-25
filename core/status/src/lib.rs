//! How a service is, typed, and how that is decided from what was seen
//! (docs/design/uptime.md). Control keeps the history; the pages' words are
//! generated from these types (`js`, and a test holds the file to it).

mod error;
mod js;
mod services;
mod watch;

pub use error::Error;
pub use js::js;
pub use services::*;
pub use watch::*;
