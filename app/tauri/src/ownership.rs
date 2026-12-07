//! Banning (docs/design/accounts.md, Bans and download access): an admin's
//! signed ban in the names log stops the account's uploads and jobs and keeps
//! its downloads for thirty days. Protected per-device state for ownership
//! records is kept beside the app's settings, sealed to this device's key.
use crate::{device::Device, signin::Speak};
use commonty_storage::keys::{seal_to, DeviceKey};
use zeroize::Zeroizing;

fn context(fleet: &[u8; 32], device: &[u8; 32], name: &str) -> Vec<u8> {
    let mut b = b"commonty protected installed ownership state v1\0".to_vec();
    b.extend_from_slice(fleet); b.extend_from_slice(device); b.extend_from_slice(name.as_bytes()); b.push(0); b
}
impl Device {
    #[allow(dead_code)]
    pub(crate) fn ownership_open(&self, key: &dyn DeviceKey, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let fleet = self.cfg.owner.ok_or("fleet is not configured")?;
        let file = format!("ownership-{}-{name}", hex::encode(key.public()));
        let bytes = match std::fs::read(self.dir.join(file)) {
            Ok(bytes) => bytes, Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None), Err(e) => return Err(e.to_string()),
        };
        let mut plain = Zeroizing::new(key.unseal(&bytes).map_err(|e| e.to_string())?);
        let prefix = context(&fleet, &key.public(), name);
        if !plain.starts_with(&prefix) { return Err("protected ownership record belongs to another context".into()); }
        plain.drain(..prefix.len()); Ok(Some(plain))
    }
    #[allow(dead_code)]
    pub(crate) fn ownership_save(&self, key: &dyn DeviceKey, name: &str, secret: &[u8]) -> Result<(), String> {
        let fleet = self.cfg.owner.ok_or("fleet is not configured")?;
        let mut plain = Zeroizing::new(context(&fleet, &key.public(), name)); plain.extend_from_slice(secret);
        let sealed = seal_to(&key.seal_public(), &plain).map_err(|e| e.to_string())?;
        let file = format!("ownership-{}-{name}", hex::encode(key.public()));
        commonty_storage::boxes::atomic_write(&self.dir, &file, &sealed, None).map_err(|e| e.to_string())
    }

    /// An admin bans an account: a signed policy entry in the names log.
    pub(crate) fn ban_account(&self, target: &[u8; 32]) -> Result<(), String> {
        let account = self.account_key()?; let users = self.users()?;
        self.with_client(|client| users.ban_member(&account, &Speak(client.device_key().as_ref()), target))
    }
}
