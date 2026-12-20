//! Commonty game servers' rules, with no I/O (docs/design/games.md). The
//! app, the runner in a server's VM and the placement all read these.
pub mod access;
pub mod allowance;
pub mod catalogue;
pub mod idle;
pub mod render;
pub mod settings;
pub mod spec;
pub mod state;
