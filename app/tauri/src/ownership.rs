//! Installed-client privacy credentials. Only ciphertext is kept beside app
//! settings; its opening key is the same protected per-device key as sign-in.
use crate::{device::Device, signin::Speak};
use commonty_accounts::{enrollment::Enrollment, fleet::DevicePrivacy, transport::Transport};
use commonty_storage::{client::Client, keys::{seal_to, DeviceKey}};
use std::sync::Arc;
use zeroize::Zeroizing;

fn context(fleet: &[u8; 32], device: &[u8; 32], name: &str) -> Vec<u8> {
    let mut b = b"commonty protected installed ownership state v1\0".to_vec();
    b.extend_from_slice(fleet); b.extend_from_slice(device); b.extend_from_slice(name.as_bytes()); b.push(0); b
}
impl Device {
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
    pub(crate) fn ownership_save(&self, key: &dyn DeviceKey, name: &str, secret: &[u8]) -> Result<(), String> {
        let fleet = self.cfg.owner.ok_or("fleet is not configured")?;
        let mut plain = Zeroizing::new(context(&fleet, &key.public(), name)); plain.extend_from_slice(secret);
        let sealed = seal_to(&key.seal_public(), &plain).map_err(|e| e.to_string())?;
        let file = format!("ownership-{}-{name}", hex::encode(key.public()));
        commonty_storage::boxes::atomic_write(&self.dir, &file, &sealed, None).map_err(|e| e.to_string())
    }
    fn privacy_for(&self, client: &Client) -> Result<DevicePrivacy, String> {
        let key = client.device_key();
        match self.ownership_open(key.as_ref(), "credential")? {
            Some(bytes) => DevicePrivacy::from_protected(&bytes),
            None => {
                let privacy = DevicePrivacy::generate();
                self.ownership_save(key.as_ref(), "credential", &privacy.protected_bytes())?;
                let saved = self.ownership_open(key.as_ref(), "credential")?.ok_or("privacy credential was not saved")?;
                let restored = DevicePrivacy::from_protected(&saved)?;
                if restored.signing.public() != privacy.signing.public() || restored.recipient() != privacy.recipient() { return Err("privacy credential storage changed its value".into()); }
                Ok(restored)
            }
        }
    }
    pub(crate) fn privacy(&self) -> Result<DevicePrivacy, String> { self.with_client(|c| self.privacy_for(c)) }

    /// Prepublication is independent of enrollment: ordinary sign-in/unlock
    /// maintains the public roster even when this person owns no boxes.
    pub(crate) fn publish_privacy(&self, client: &Client) {
        let result = (|| {
            let account = self.account_key()?;
            let privacy = self.privacy_for(client)?;
            let users = self.users()?;
            privacy.register(&users, &account, &Speak(client.device_key().as_ref()))
        })();
        if let Err(e) = result { eprintln!("protected ownership credential not published: {e}"); }
    }

    pub(crate) fn ban_account(&self, target: &[u8; 32]) -> Result<(), String> {
        let account = self.account_key()?; let users = self.users()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let registry = users.moderation(&account, &Speak(key.as_ref()))?;
        if registry.records.is_empty() {
            return self.with_client(|c| users.ban_member(&account, &Speak(c.device_key().as_ref()), target));
        }
        let checked = users.verify_moderation(&account, &Speak(key.as_ref()), registry)?;
        let privacy = self.privacy()?;
        let secrets = checked.registry().epochs.iter().map(|e| privacy.open_epoch(&users.owner(), &key.public(), e).map(|secret| (e.id, secret))).collect::<Result<Vec<_>, _>>()?;
        let records = checked.registry().records.values().cloned().collect::<Vec<_>>();
        self.with_client(|c| users.ban_with_partition(&account, &Speak(c.device_key().as_ref()), target, checked.registry().revision, &records, &secrets))
    }
    pub(crate) fn moderation_owners(&self) -> Result<serde_json::Value, String> {
        let account = self.account_key()?; let users = self.users()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let checked = users.verify_moderation(&account, &Speak(key.as_ref()), users.moderation(&account, &Speak(key.as_ref()))?)?;
        let privacy = self.privacy()?;
        let secrets = checked.registry().epochs.iter().map(|e| privacy.open_epoch(&users.owner(), &key.public(), e).map(|secret| (e.id, secret))).collect::<Result<Vec<_>, _>>()?;
        let owners = users.resolve_moderation(&checked, &secrets)?;
        self.with_client(|_| Ok(serde_json::json!(owners.iter().map(|(subject, owner)| serde_json::json!({ "subject": hex::encode(subject), "account": hex::encode(owner) })).collect::<Vec<_>>())))
    }

    pub(crate) fn ownership_client(&self) -> Result<Enrollment, String> {
        self.with_client(|_| Ok(()))?;
        let fleet = self.cfg.owner.ok_or("fleet is not configured")?;
        let names = self.cfg.names_key.ok_or("users authority key is not configured")?;
        let transport = self.ownership_transport()?;
        let pin = self.with_client(|c| {
            self.ownership_open(c.device_key().as_ref(), "log-pin")?.map(|b| serde_json::from_slice::<(u64, [u8; 32])>(&b).map_err(|_| "invalid protected accounts pin".to_string())).transpose()
        })?.unwrap_or((0, [0; 32]));
        Ok(Enrollment::new(Box::new(transport), fleet, self.cfg.admins.clone(), names, pin))
    }
    pub(crate) fn ownership_pin(&self, client: &Enrollment) -> Result<(), String> {
        let bytes = serde_json::to_vec(&client.pin()).map_err(|e| e.to_string())?;
        self.with_client(|c| self.ownership_save(c.device_key().as_ref(), "log-pin", &bytes))
    }
    /// Access is checked under the current device gate. The returned transport
    /// holds no account key; every later signing/source step still uses the
    /// device gate, so retaining its Arc is not an unlocked-session credential.
    pub(crate) fn ownership_transport(&self) -> Result<Arc<dyn Transport>, String> {
        self.with_client(|_| Ok(()))?;
        let mut route = self.ownership_route.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(route) = route.as_ref() { return self.with_client(|_| Ok(route.clone())); }
        #[cfg(any(desktop, target_os = "android"))]
        {
            let base = self.cfg.users_url.as_deref().ok_or("users service is not configured")?;
            let anonymous: Arc<dyn Transport> = Arc::new(commonty_accounts::anonymous::Anonymous::new(base, &self.dir)?);
            *route = Some(anonymous.clone()); self.with_client(|_| Ok(anonymous))
        }
        #[cfg(not(any(desktop, target_os = "android")))]
        { Err("ownership enrollment has no supported anonymous transport on this platform".into()) }
    }
}
