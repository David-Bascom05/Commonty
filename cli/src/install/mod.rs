//! Making a new machine a box
mod command;
pub mod enrol;
pub mod finish;
pub mod lan;
pub mod machine;
pub mod ssh;
pub mod stick;
mod ticket;

pub(crate) use command::Scratch;
pub use command::{check_name, run, Install};
