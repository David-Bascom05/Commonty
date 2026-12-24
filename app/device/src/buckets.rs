//! The S3 address on this computer (docs/design/buckets.md). A bucket is a
//! Files space under the account's own record; the keys and their secrets are
//! sealed to this device, which alone makes and checks them. What serves them
//! is `commonty_buckets::local`; here is only where its state is kept and how
//! a bucket's space is opened.

use crate::device::Device;
use commonty_accounts_core::access::Kind;
use commonty_accounts_keys::content::Content;
use commonty_accounts_limited::rules::DEFAULT_LIFE;
use commonty_accounts_limited::store::Store as KeyStore;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::record_id;
use commonty_buckets::local::{bucket_name_ok, Keep, Local, May, Running};
use commonty_buckets::store::{Bucket, Failed};
use commonty_buckets_files::{Files, Spaces};
use commonty_storage::keys::{seal_to, DeviceKey};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// Where the address is, unless the machine already uses that port.
pub const PORT: u16 = 41731;

/// The device, as what outlives one call holds it: the window hands one that
/// reaches its own.
pub trait Holds: Clone + Send + Sync + 'static {
    fn device(&self) -> &Device;
}

impl Holds for Arc<Device> {
    fn device(&self) -> &Device {
        self
    }
}

/// The address while it is served. Locking drops it, and with it every secret
/// it held.
pub struct Address {
    local: Arc<Local>,
    running: Running,
}

/// What the screens ask.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    List {},
    Make { name: String },
    /// Stops serving a bucket and every key for it; its files stay.
    Forget { name: String },
    Key { bucket: String, name: String, under: String, may: May },
    Replace { id: String },
    Stop { id: String },
}

const LIMIT: u64 = 4 << 20;

/// One sealed file an account: another account signed in here later starts
/// with none of this one's buckets or keys.
fn state_name(device: &Device, what: &str) -> Result<String, String> {
    Ok(format!("{what}-{}.sealed", hex::encode(device.own_record()?)))
}

/// A sealed file of this device's: `what` it holds.
struct Kept<H>(H, &'static str);

/// The keys' sealed file, for a store that outlives the call that opened it
/// without holding the device.
struct KeptKeys {
    dir: std::path::PathBuf,
    name: String,
    key: Arc<dyn DeviceKey>,
}

impl Keep for KeptKeys {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        load(&self.dir, &self.name, self.key.as_ref())
    }

    fn save(&self, state: &[u8]) -> Result<(), String> {
        save(&self.dir, &self.name, self.key.as_ref(), state)
    }
}

fn load(dir: &std::path::Path, name: &str, key: &dyn DeviceKey) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(dir.join(name)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut sealed = Vec::new();
    file.take(LIMIT).read_to_end(&mut sealed).map_err(|e| e.to_string())?;
    Ok(Some(key.unseal(&sealed).map_err(|e| e.to_string())?))
}

fn save(dir: &std::path::Path, name: &str, key: &dyn DeviceKey, state: &[u8]) -> Result<(), String> {
    let sealed = seal_to(&key.seal_public(), state).map_err(|e| e.to_string())?;
    if sealed.len() as u64 >= LIMIT {
        return Err("too many buckets and keys for this device".into());
    }
    commonty_storage::boxes::atomic_write(dir, name, &sealed, None).map_err(|e| e.to_string())
}

impl<H: Holds> Keep for Kept<H> {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        let device = self.0.device();
        let key = device.with_client(|c| Ok(c.device_key()))?;
        load(&device.dir, &state_name(device, self.1)?, key.as_ref())
    }

    fn save(&self, state: &[u8]) -> Result<(), String> {
        let device = self.0.device();
        let key = device.with_client(|c| Ok(c.device_key()))?;
        save(&device.dir, &state_name(device, self.1)?, key.as_ref(), state)
    }
}

struct Own<H>(H);

impl<H: Holds> Spaces for Own<H> {
    fn buckets(&self) -> Vec<Bucket> {
        let held: Result<Vec<Bucket>, String> = (|| {
            let Some(bytes) = Kept(self.0.clone(), "buckets").load()? else { return Ok(Vec::new()) };
            let state: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let buckets: std::collections::BTreeMap<String, Bucket> =
                serde_json::from_value(state["buckets"].clone()).map_err(|e| e.to_string())?;
            Ok(buckets.into_values().collect())
        })();
        held.unwrap_or_default()
    }

    fn open(&self, bucket: &Bucket, writing: bool, f: &mut dyn FnMut(&mut Content<'_>)) -> Result<(), Failed> {
        let device = self.0.device();
        // locked, offline, or the space gone: said as unreachable
        let record = device.own_record().map_err(|_| Failed::Unavailable)?;
        let namespace = Namespace { record: hex::encode(record), service: "files".into(), thing: hex::encode(bucket) };
        device
            .with_shared(namespace, writing, |content| {
                f(content);
                Ok(())
            })
            .map_err(|_| Failed::Unavailable)
    }
}

/// This computer's one key store, the same for every service it checks keys
/// for, opened once a sitting. A lock drops it, and every secret with it.
pub fn keys<H: Holds>(held: &H) -> Result<Arc<KeyStore>, String> {
    keys_of(held.device())
}

pub(crate) fn keys_of(device: &Device) -> Result<Arc<KeyStore>, String> {
    let slot = || device.keys.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(up) = slot().as_ref() {
        return Ok(up.clone());
    }
    let sitting = device.sitting().ok_or("Commonty is locked")?;
    let key = device.with_client(|c| Ok(c.device_key()))?;
    let kept = KeptKeys { dir: device.dir.clone(), name: state_name(device, "keys")?, key };
    let opened = Arc::new(KeyStore::open(Box::new(kept))?);
    let mut slot = slot();
    if device.sitting() != Some(sitting) {
        return Err("Commonty is locked".into());
    }
    Ok(slot.get_or_insert(opened).clone())
}

/// Starts the address if it is not up: the app calls this while unlocked, so
/// a program's key works without any screen open. Nothing to do without a
/// bucket. Also writes down when keys were last used.
pub fn serve<H: Holds>(held: &H, port: u16) -> Result<(), String> {
    let device = held.device();
    device.unlocked_here()?;
    if !device.dir.join(state_name(device, "buckets")?).exists() {
        return Ok(());
    }
    address(held, port)?.0.keep_used()
}

/// One thing a screen asks, answered with what it then shows.
pub fn act<H: Holds>(held: &H, port: u16, action: Action) -> Result<Value, String> {
    let device = held.device();
    device.unlocked_here()?;
    let (local, at) = address(held, port)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
    // the one time a secret leaves: to the screen that asked for the key
    let mut made = None;
    match action {
        Action::List {} => {}
        Action::Make { name } => device.bucket_make(&local, &name)?,
        Action::Forget { name } => local.remove_bucket(&name, now)?,
        Action::Key { bucket, name, under, may } => {
            made = Some(local.make_key(&name, &bucket, &under, may, DEFAULT_LIFE, 10 << 30, now)?)
        }
        Action::Replace { id } => made = Some(local.replace_key(&id, now)?),
        Action::Stop { id } => local.stop_key(&id, now)?,
    }
    let buckets: Vec<String> = local.buckets().into_iter().map(|(name, _)| name).collect();
    Ok(json!({
        "address": format!("http://{at}"),
        "buckets": buckets,
        "keys": local.keys(),
        "made": made,
    }))
}

/// The one server, started if it is not. Opened with its slot free: a lock
/// takes the slot while holding the device's state, which opening reads.
fn address<H: Holds>(held: &H, port: u16) -> Result<(Arc<Local>, std::net::SocketAddr), String> {
    let device = held.device();
    let slot = || device.s3.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(up) = slot().as_ref() {
        return Ok((up.local.clone(), up.running.address));
    }
    let sitting = device.sitting().ok_or("Commonty is locked")?;
    let keys = keys(held)?;
    let local = Arc::new(Local::open(Arc::new(Files(Own(held.clone()))), Box::new(Kept(held.clone(), "buckets")), keys)?);
    let mut slot = slot();
    // a lock since then: nothing is served past it
    if device.sitting() != Some(sitting) {
        return Err("Commonty is locked".into());
    }
    if slot.is_none() {
        let running = local.serve(port)?;
        *slot = Some(Address { local, running });
    }
    let up = slot.as_ref().ok_or("the address did not start")?;
    Ok((up.local.clone(), up.running.address))
}

impl Device {
    fn own_record(&self) -> Result<[u8; 32], String> {
        Ok(record_id(&self.users()?.owner(), &self.account_key()?))
    }

    /// Makes a new, empty, private bucket.
    fn bucket_make(&self, local: &Local, name: &str) -> Result<(), String> {
        if !bucket_name_ok(name) {
            return Err("a bucket's name is 3 to 63 small letters, digits and single hyphens".into());
        }
        if local.buckets().iter().any(|(n, _)| n == name) {
            return Err("that bucket is here already".into());
        }
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let way = crate::signin::Speak(device.as_ref());
        let record = self.own_record()?;
        if users.access_read(&record, &account, &way).is_err() {
            users.access_create(&account, &way, &account, Kind::Personal)?;
        }
        let namespace = self.create_shared_namespace(&hex::encode(record), "files")?;
        let mut thing = [0; 32];
        hex::decode_to_slice(&namespace.thing, &mut thing).map_err(|e| e.to_string())?;
        // the space exists once something is committed to it
        self.with_shared(namespace, true, |content| content.commit().map(|_| ()))?;
        local.add_bucket(name, thing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_asks_in_these_words_only() {
        let read = |s: &str| serde_json::from_str::<Action>(s);
        assert!(matches!(read(r#"{"do":"list"}"#), Ok(Action::List {})));
        let key = r#"{"do":"key","bucket":"docs","name":"n","under":"","may":"add"}"#;
        assert!(matches!(read(key), Ok(Action::Key { may: May::Add, .. })));
        assert!(read(r#"{"do":"list","extra":1}"#).is_err());
        assert!(read(r#"{"do":"secret","id":"x"}"#).is_err());
    }
}
