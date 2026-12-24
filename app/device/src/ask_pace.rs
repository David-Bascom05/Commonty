//! What the apps that ask the controller for a list share (Computers,
//! Games): how often, and the device's SSH key
use crate::device::Device;
use ed25519_dalek::SigningKey;
use zeroize::Zeroizing;

/// where the device's SSH key is kept, sealed to the device key
const SSH_KEY: &str = "computer-ssh-key";

/// The controller asked for the list at most once a minute however often
/// the page or a program asks (2026-12-12: a loop spent the account's daily
/// request budget in an hour), and after a failure not again for a minute,
/// doubling up to an hour. Between, the last answer, or the last failure.
/// While a change this device made is under way (an order its box has not
/// answered), every LIST_BUSY_EVERY seconds for at most BUSY_FOR after it,
/// so the page sees a restart through as it happens
pub const LIST_EVERY: u64 = 60;
pub const LIST_MOST_WAIT: u64 = 3600;
pub const LIST_BUSY_EVERY: u64 = 4;
pub const BUSY_FOR: u64 = 600;

/// An Ed25519 public key in OpenSSH's one-line form
pub fn openssh_public(key: &[u8; 32]) -> String {
    use base64::Engine;
    let mut blob = Vec::with_capacity(51);
    for part in [b"ssh-ed25519".as_slice(), key.as_slice()] {
        blob.extend_from_slice(&(part.len() as u32).to_be_bytes());
        blob.extend_from_slice(part);
    }
    format!("ssh-ed25519 {}", base64::engine::general_purpose::STANDARD.encode(blob))
}

impl Device {
    /// This device's SSH key for its computers, made the first time
    pub fn ssh_key(&self) -> Result<SigningKey, String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        if let Some(b) = self.ownership_open(key.as_ref(), SSH_KEY)? {
            let s: [u8; 32] = b.as_slice().try_into().map_err(|_| "the SSH key kept here is damaged")?;
            return Ok(SigningKey::from_bytes(&s));
        }
        let mut s = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(s.as_mut()).map_err(|e| e.to_string())?;
        self.ownership_save(key.as_ref(), SSH_KEY, s.as_ref())?;
        Ok(SigningKey::from_bytes(&s))
    }
}
