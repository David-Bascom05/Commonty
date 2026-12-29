//! Friends (docs/design/people.md): two people who both said yes. This crate
//! holds the list a person keeps of others (`list`), what a choice or
//! something received does to it, and what travels between two people
//! (`item`): sealed to the other account, one length whatever it says.
//!
//! Being friends gives no access to anything: nothing here is read where a
//! grant is checked. A person may let their friends join a game server of
//! theirs (`servers`): that choice makes grants, one for each who joins. Who an account's devices are, and who is a person, come
//! from the names log (`Facts`), never from what was received.

#![forbid(unsafe_code)]

pub mod face;
pub mod item;
pub mod link;
pub mod list;
pub mod servers;

pub type Key = [u8; 32];
pub type Id = [u8; 16];

pub const DAY: u64 = 24 * 60 * 60;
/// How far two clocks may differ
pub const SKEW: u64 = 5 * 60;

/// What the names log says
pub trait Facts {
    /// a member's account: not a guest's, not removed
    fn is_person(&self, account: &Key) -> bool;
    /// whether the log lists `device` for `account` now
    fn has_device(&self, account: &Key, device: &Key) -> bool;
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(b)
}
