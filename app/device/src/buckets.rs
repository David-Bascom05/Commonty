//! The S3 address on this computer (docs/design/buckets.md). A bucket is a
//! Files space under the account's own record; the keys and their secrets are
//! sealed to this device, which alone makes and checks them. What serves them
//! is `commonty_buckets::local`; here is only where its state is kept and how
//! a bucket's space is opened.
//!
//! A public bucket is served by a box, not from here. This device keeps what
//! publishing it takes (`Publication`), sealed like the rest, and sends each
//! new list to the site.

use crate::device::Device;
use commonty_accounts_core::access::Kind;
use commonty_accounts_keys::content::Content;
use commonty_accounts_limited::rules::DEFAULT_LIFE;
use commonty_accounts_limited::store::Store as KeyStore;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::record_id;
use commonty_buckets::local::{bucket_name_ok, Keep, Local, May, Running};
use commonty_buckets::public::List;
use commonty_buckets::store::{Bucket, Failed};
use commonty_buckets_files::publish::{list, publish, send, withdraw, Publication};
use commonty_buckets_files::{Files, Spaces};
use commonty_storage::keys::{seal_to, DeviceKey};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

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
    /// `asks`: replacing and deleting wait for a yes.
    Key { bucket: String, name: String, under: String, may: May, #[serde(default)] asks: bool },
    /// What waits for a yes; asked again while the screen is open, so it is
    /// not taken as the person being there.
    Waiting {},
    Answer { id: u64, yes: bool },
    Replace { id: String },
    Stop { id: String },
    /// Makes a bucket's files public at `host`, or sends what changed.
    Publish { name: String, host: String, listing: bool },
    Unpublish { name: String },
}

const LIMIT: u64 = 4 << 20;

/// One sealed file an account: another account signed in here later starts
/// with none of this one's buckets or keys.
pub(crate) fn state_name(device: &Device, what: &str) -> Result<String, String> {
    Ok(format!("{what}-{}.sealed", hex::encode(device.own_record()?)))
}

/// A file sealed to this device, None if it was never written.
fn load_sealed(device: &Device, name: &str) -> Result<Option<Vec<u8>>, String> {
    let key = device.with_client(|c| Ok(c.device_key()))?;
    load(&device.dir, name, key.as_ref())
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

pub(crate) fn save_sealed(device: &Device, name: &str, bytes: &[u8]) -> Result<(), String> {
    let key = device.with_client(|c| Ok(c.device_key()))?;
    save(&device.dir, name, key.as_ref(), bytes)
}

fn save(dir: &std::path::Path, name: &str, key: &dyn DeviceKey, bytes: &[u8]) -> Result<(), String> {
    let sealed = seal_to(&key.seal_public(), bytes).map_err(|e| e.to_string())?;
    if sealed.len() as u64 >= LIMIT {
        return Err("too much for this device to keep".into());
    }
    commonty_storage::boxes::atomic_write(dir, name, &sealed, None).map_err(|e| e.to_string())
}

/// A sealed file of this device's: `what` it holds.
struct Kept<H>(H, &'static str);

impl<H: Holds> Keep for Kept<H> {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        let device = self.0.device();
        load_sealed(device, &state_name(device, self.1)?)
    }

    fn save(&self, state: &[u8]) -> Result<(), String> {
        let device = self.0.device();
        save_sealed(device, &state_name(device, self.1)?, state)
    }
}

/// The keys' sealed file, for a store that outlives the call that opened it
/// without holding the device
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

// Keys made before they had a file of their own are in the buckets' one.
// They are copied over before anything opens or saves either, so a change to
// the buckets cannot drop them first
fn keys_from_the_buckets_file(device: &Device) -> Result<(), String> {
    let name = state_name(device, "keys")?;
    if device.dir.join(&name).exists() {
        return Ok(());
    }
    let Some(old) = load_sealed(device, &state_name(device, "buckets")?)? else { return Ok(()) };
    let state: Value = serde_json::from_slice(&old).map_err(|e| format!("the buckets' state: {e}"))?;
    match state.get("keys") {
        Some(_) => save_sealed(device, &name, &old),
        None => Ok(()),
    }
}

/// This computer's one key store, the same for every service it checks keys
/// for, opened once a sitting. A lock drops it, and every secret with it.
pub fn keys<H: Holds>(held: &H) -> Result<Arc<KeyStore>, String> {
    keys_of(held.device())
}

pub fn keys_of(device: &Device) -> Result<Arc<KeyStore>, String> {
    let slot = || device.keys.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(up) = slot().as_ref() {
        return Ok(up.clone());
    }
    let sitting = device.sitting().ok_or("Commonty is locked")?;
    keys_from_the_buckets_file(device)?;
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
    // why a site did not take what was just published
    let mut not_sent = None;
    match action {
        Action::List {} => {}
        Action::Make { name } => device.bucket_make(&local, &name)?,
        // never left served with nothing on this device to stop it
        Action::Forget { name } => {
            device.bucket_unpublish(&name, true)?;
            local.remove_bucket(&name, now)?
        }
        Action::Publish { name, host, listing } => not_sent = device.bucket_publish(&local, &name, host.trim(), listing)?,
        Action::Unpublish { name } => device.bucket_unpublish(&name, false)?,
        Action::Key { bucket, name, under, may, asks } => {
            let make = if asks { Local::make_asking_key } else { Local::make_key };
            made = Some(make(&local, &name, &bucket, &under, may, DEFAULT_LIFE, 10 << 30, now)?)
        }
        Action::Waiting {} => {}
        // a question already gone is what the screen then shows
        Action::Answer { id, yes } => drop(local.answer(id, yes, now)),
        Action::Replace { id } => made = Some(local.replace_key(&id, now)?),
        Action::Stop { id } => local.stop_key(&id, now)?,
    }
    let buckets: Vec<String> = local.buckets().into_iter().map(|(name, _)| name).collect();
    Ok(json!({
        "address": format!("http://{at}"),
        "buckets": buckets,
        "keys": local.keys(),
        "waiting": local.waiting(now).into_iter().map(|w| {
            let named = local.keys().into_iter().find(|k| k.id == w.key).map(|k| k.name);
            json!({ "id": w.id, "key": named, "what": w.what })
        }).collect::<Vec<_>>(),
        "made": made,
        "public": device.published()?,
        "not_sent": not_sent,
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

    fn publications_name(&self) -> Result<String, String> {
        Ok(format!("public-{}.sealed", hex::encode(self.own_record()?)))
    }

    fn publications(&self) -> Result<BTreeMap<String, Publication>, String> {
        match load_sealed(self, &self.publications_name()?)? {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            None => Ok(BTreeMap::new()),
        }
    }

    fn keep_publications(&self, all: &BTreeMap<String, Publication>) -> Result<(), String> {
        let bytes = serde_json::to_vec(all).map_err(|e| e.to_string())?;
        save_sealed(self, &self.publications_name()?, &bytes)
    }

    /// The buckets that are public, as the screen shows them: none of it secret.
    fn published(&self) -> Result<Value, String> {
        let account = self.account_key()?;
        Ok(self
            .publications()?
            .into_iter()
            .filter(|(_, p)| p.public)
            .map(|(name, p)| (name, json!({ "host": p.host, "listing": p.listing, "setup": p.site(&account) })))
            .collect::<serde_json::Map<_, _>>()
            .into())
    }

    /// Makes `name`'s files public and gives the list to the site at `host`.
    /// The answer says why the site did not take it, if it did not.
    fn bucket_publish(&self, local: &Local, name: &str, host: &str, listing: bool) -> Result<Option<String>, String> {
        let bucket = local.buckets().into_iter().find(|(n, _)| n == name).ok_or("no such bucket")?.1;
        let _one = self.publishing.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.publications()?;
        let mut publication = match all.get(name) {
            Some(kept) => kept.clone(),
            None => {
                let (mut seed, mut id) = ([0; 32], [0; 32]);
                getrandom::getrandom(&mut seed).and_then(|_| getrandom::getrandom(&mut id)).map_err(|e| e.to_string())?;
                Publication::new(host, listing, seed, id).ok_or("that is not a site's name")?
            }
        };
        if !publication.serve_at(host) {
            return Err("that is not a site's name".into());
        }
        publication.listing = listing;

        let record = self.own_record()?;
        let last_name = format!("public-{}-{}.sealed", hex::encode(record), hex::encode(bucket));
        // the hashes of what was published before: a file kept is not read again
        let last: Option<List> = load_sealed(self, &last_name)?.and_then(|b| serde_json::from_slice(&b).ok());
        let namespace = Namespace { record: hex::encode(record), service: "files".into(), thing: hex::encode(bucket) };
        let made = self.with_shared(namespace, false, |content| list(content, &bucket, 0, listing, false, last.as_ref()))?;

        // marked public before it is ordered: an order whose answer was lost
        // can still be withdrawn
        publication.public = true;
        all.insert(name.into(), publication.clone());
        self.keep_publications(&all)?;
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let way = crate::signin::Speak(device.as_ref());
        let signed = publish(&users, &account, &way, &publication.id, &publication.member(), made)?;
        // only a saving of work: a list too large to keep is made again
        let _ = save_sealed(self, &last_name, &signed.bytes);
        Ok(send(&signed, 15, Duration::from_secs(1), https_put(&publication.host)).err())
    }

    /// Private again, if it was ever published; `forget` drops its key too.
    fn bucket_unpublish(&self, name: &str, forget: bool) -> Result<(), String> {
        let _one = self.publishing.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.publications()?;
        let Some(publication) = all.get_mut(name) else { return Ok(()) };
        if publication.public {
            let users = self.users()?;
            let account = self.account_key()?;
            let device = self.with_client(|c| Ok(c.device_key()))?;
            withdraw(&users, &account, &crate::signin::Speak(device.as_ref()), &publication.id)?;
            publication.public = false;
        }
        if forget {
            all.remove(name);
        }
        self.keep_publications(&all)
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

/// One request to a site, over HTTPS only and without following anywhere.
fn https_put(host: &str) -> impl FnMut(&str, &[u8]) -> Result<u16, String> {
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(120)))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let site = format!("https://{host}");
    move |path, body| {
        agent.put(format!("{site}{path}")).send(body).map(|r| r.status().as_u16()).map_err(|e| format!("the site: {e}"))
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
        let public = r#"{"do":"publish","name":"docs","host":"docs.example","listing":false}"#;
        assert!(matches!(read(public), Ok(Action::Publish { listing: false, .. })));
        assert!(matches!(read(r#"{"do":"unpublish","name":"docs"}"#), Ok(Action::Unpublish { .. })));
        assert!(matches!(read(r#"{"do":"waiting"}"#), Ok(Action::Waiting {})));
        assert!(matches!(read(r#"{"do":"answer","id":1,"yes":false}"#), Ok(Action::Answer { yes: false, .. })));
    }
}
