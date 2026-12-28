//! Commonty on a NAS (docs/design/nas.md): a program in a container that
//! opens the folders its owner chose to the owner's own devices, and to
//! nobody else. It has one key of its own, which is no device's and no
//! box's. `pass` is what it shows our relays, `join` how an owner's device
//! lets it in, `proto` what the two say, and `folders` and `serve` the NAS's
//! side (unix).
pub mod client;
pub mod compose;
pub mod join;
pub mod pass;
pub mod proto;

#[cfg(unix)]
pub mod folders;
#[cfg(unix)]
pub mod run;
#[cfg(unix)]
pub mod serve;

pub type Key = [u8; 32];

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// What a person compares of a NAS's key: four groups of four
pub fn code(k: &Key) -> String {
    let h = hex::encode(&k[..8]);
    (0..4).map(|i| &h[i * 4..i * 4 + 4]).collect::<Vec<_>>().join(" ")
}

pub(crate) fn key_of(s: &str) -> Option<Key> {
    let mut k = [0; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    Some(k)
}
