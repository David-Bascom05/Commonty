//! Commonty mail on the device and the box (docs/design/email.md): the sealed
//! message format the hold and members' apps write, opening it in order,
//! summaries and the inbox index, and mail between members.

#![forbid(unsafe_code)]

pub mod index;
pub mod keys;
pub mod member;
pub mod monty;
pub mod open;
pub mod sealed;
pub mod summary;
