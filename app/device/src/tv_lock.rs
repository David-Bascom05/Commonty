//! A TV's PIN (docs/design/tv.md, The PIN). A person sets it on a device of
//! theirs; the TV gets what checks it with its list, and nothing tells the PIN
//! itself. It keeps out whoever holds the remote. Whoever takes the TV apart
//! has the list's key and may guess as fast as they can: six digits do not
//! stand against that, and removing the TV does.
use crate::devkey::check_new_pin;
use commonty_app_keystore::stretch;
use serde::{Deserialize, Serialize};
use std::time::Duration;

// what a TV with 1 GB of memory has to spare, under a second on it
const KIB: u32 = 32 * 1024;
const PASSES: u32 = 3;
/// Wrong tries before the first wait, and how long each wait after them is
const FREE: u32 = 5;
const WAITS: [u64; 4] = [60, 5 * 60, 15 * 60, 60 * 60];

/// What checks a PIN. Each PIN set has a salt of its own, which names it
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    pub salt: [u8; 16],
    kib: u32,
    passes: u32,
    check: [u8; 32],
}

impl Lock {
    pub fn new(pin: &str) -> Result<Lock, String> {
        check_new_pin(pin)?;
        let mut salt = [0; 16];
        getrandom::getrandom(&mut salt).map_err(|e| format!("no randomness: {e}"))?;
        let check = *stretch(pin, &salt, KIB, PASSES).map_err(|e| e.to_string())?;
        Ok(Lock { salt, kib: KIB, passes: PASSES, check })
    }

    pub fn opens(&self, pin: &str) -> Result<bool, String> {
        if check_new_pin(pin).is_err() {
            return Ok(false);
        }
        let got = stretch(pin, &self.salt, self.kib, self.passes).map_err(|e| e.to_string())?;
        // compared as BLAKE3 outputs: Hash's == is constant-time
        Ok(blake3::Hash::from(*got) == blake3::Hash::from(self.check))
    }
}

/// The wrong tries at one PIN, as the TV keeps them
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Tries {
    /// the salt of the PIN they were at
    pub of: [u8; 16],
    pub wrong: u32,
}

impl Tries {
    pub fn at(&self, lock: &Lock) -> u32 {
        if self.of == lock.salt { self.wrong } else { 0 }
    }
}

/// How long there is no next try after `wrong` of them
pub(crate) fn wait(wrong: u32) -> Duration {
    let n = wrong.checked_sub(FREE).map_or(0, |n| WAITS[(n as usize).min(WAITS.len() - 1)]);
    Duration::from_secs(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_opens_its_own_lock_and_is_not_in_it() {
        let lock = Lock::new("204816").unwrap();
        assert!(lock.opens("204816").unwrap());
        for other in ["204817", "", "2048160", "20481"] {
            assert!(!lock.opens(other).unwrap(), "{other}");
        }
        assert!(!serde_json::to_string(&lock).unwrap().contains("204816"));
        assert_ne!(lock, Lock::new("204816").unwrap(), "the same PIN twice does not show");
        assert!(Lock::new("1234").is_err() && Lock::new("12345a").is_err());
    }

    #[test]
    fn wrong_tries_wait_longer_and_never_without_end() {
        assert_eq!((0..11).map(|n| wait(n).as_secs()).collect::<Vec<_>>(), [0, 0, 0, 0, 0, 60, 300, 900, 3600, 3600, 3600]);
        assert_eq!(wait(u32::MAX).as_secs(), 3600);
    }
}
