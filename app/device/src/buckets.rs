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
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::record_id;
use commonty_buckets::local::{bucket_name_ok, Keep, Local, May, Running};
use commonty_buckets::public::List;
use commonty_buckets::store::{Bucket, Failed, Store};
use commonty_buckets_files::publish::{list, publish, send, withdraw, Publication};
use commonty_buckets_files::{Files, Spaces};
use commonty_storage::keys::seal_to;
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
    /// The buckets Files shows as folders: none without any made here.
    Names {
        /// Also while a shared space is chosen: a search looks everywhere.
        #[serde(default)]
        every: bool,
    },
    /// A bucket's objects, as Files lists them.
    Files { name: String },
    /// One object, shown as a file of Files is.
    Open { name: String, file: String },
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
fn unread(_: Failed) -> String {
    "the bucket cannot be read now: its boxes or the users service did not answer".into()
}

fn state_name(device: &Device) -> Result<String, String> {
    Ok(format!("buckets-{}.sealed", hex::encode(device.own_record()?)))
}

/// A file sealed to this device, None if it was never written.
fn load_sealed(device: &Device, name: &str) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(device.dir.join(name)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut sealed = Vec::new();
    file.take(LIMIT).read_to_end(&mut sealed).map_err(|e| e.to_string())?;
    let key = device.with_client(|c| Ok(c.device_key()))?;
    Ok(Some(key.unseal(&sealed).map_err(|e| e.to_string())?))
}

fn save_sealed(device: &Device, name: &str, bytes: &[u8]) -> Result<(), String> {
    let key = device.with_client(|c| Ok(c.device_key()))?;
    let sealed = seal_to(&key.seal_public(), bytes).map_err(|e| e.to_string())?;
    if sealed.len() as u64 >= LIMIT {
        return Err("too much for this device to keep".into());
    }
    commonty_storage::boxes::atomic_write(&device.dir, name, &sealed, None).map_err(|e| e.to_string())
}

struct Kept<H>(H);

impl<H: Holds> Keep for Kept<H> {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        let device = self.0.device();
        load_sealed(device, &state_name(device)?)
    }

    fn save(&self, state: &[u8]) -> Result<(), String> {
        let device = self.0.device();
        save_sealed(device, &state_name(device)?, state)
    }
}

struct Own<H>(H);

impl<H: Holds> Spaces for Own<H> {
    fn buckets(&self) -> Vec<Bucket> {
        let held: Result<Vec<Bucket>, String> = (|| {
            let Some(bytes) = Kept(self.0.clone()).load()? else { return Ok(Vec::new()) };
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

/// Starts the address if it is not up: the app calls this while unlocked, so
/// a program's key works without any screen open. Nothing to do without a
/// bucket. Also writes down when keys were last used.
pub fn serve<H: Holds>(held: &H, port: u16) -> Result<(), String> {
    let device = held.device();
    device.unlocked_here()?;
    if !device.dir.join(state_name(device)?).exists() {
        return Ok(());
    }
    address(held, port)?.0.keep_used()
}

/// One thing a screen asks, answered with what it then shows.
pub fn act<H: Holds>(held: &H, port: u16, action: Action) -> Result<Value, String> {
    let device = held.device();
    device.unlocked_here()?;
    // Files asks these: they start no address and need no key
    match &action {
        Action::Names { every } => return device.bucket_names(held, port, *every),
        Action::Files { name } => return device.bucket_files(held, port, name),
        Action::Open { name, file } => return device.bucket_open(held, port, name, file),
        _ => {}
    }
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
        Action::Waiting {} | Action::Names { .. } | Action::Files { .. } | Action::Open { .. } => {}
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
    let local = Arc::new(Local::open(Arc::new(Files(Own(held.clone()))), Box::new(Kept(held.clone())))?);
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
    pub(crate) fn own_record(&self) -> Result<[u8; 32], String> {
        Ok(record_id(&self.users()?.owner(), &self.account_key()?))
    }

    fn bucket_names<H: Holds>(&self, held: &H, port: u16, every: bool) -> Result<Value, String> {
        // a shared space chosen shows that space's files alone
        // none without an account: a search asks every device
        if self.account_key().is_err() || (!every && self.settings().space.is_some()) || !self.dir.join(state_name(self)?).exists() {
            return Ok(json!([]));
        }
        let names: Vec<String> = address(held, port)?.0.buckets().into_iter().map(|(name, _)| name).collect();
        Ok(json!(names))
    }

    fn bucket_thing<H: Holds>(&self, held: &H, port: u16, name: &str) -> Result<Bucket, String> {
        let (local, _) = address(held, port)?;
        local.buckets().into_iter().find(|(n, _)| n == name).map(|(_, thing)| thing).ok_or_else(|| "no such bucket".into())
    }

    fn bucket_files<H: Holds>(&self, held: &H, port: u16, name: &str) -> Result<Value, String> {
        let thing = self.bucket_thing(held, port, name)?;
        let listed = Files(Own(held.clone())).list(&thing, "", "", usize::MAX).map_err(unread)?;
        Ok(listed.into_iter().map(|(name, l)| json!({ "name": name, "size": l.size, "time": l.modified })).collect())
    }

    fn bucket_open<H: Holds>(&self, held: &H, port: u16, name: &str, file: &str) -> Result<Value, String> {
        let thing = self.bucket_thing(held, port, name)?;
        let store = Files(Own(held.clone()));
        let listed = store.list(&thing, file, "", 1).map_err(unread)?;
        let size = listed.first().filter(|(n, _)| n == file).ok_or("no such file")?.1.size;
        // not fetched when it is too large to show
        let view = if size > commonty_app_core::commands::VIEW_LIMIT as u64 {
            commonty_app_core::commands::View { name: file.into(), size, text: None }
        } else {
            let object = store.get(&thing, file).map_err(unread)?.ok_or("no such file")?;
            commonty_app_core::commands::view(file, &object.data)
        };
        serde_json::to_value(view).map_err(|e| e.to_string())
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
        if let Err(read) = users.access_read(&record, &account, &way) {
            // refused as out of turn: the record is there, and why it could
            // not be read is what to say
            users.access_create(&account, &way, &account, Kind::Personal).map_err(|made| if made.contains("Index") { read } else { made })?;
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
        assert!(matches!(read(r#"{"do":"names"}"#), Ok(Action::Names { every: false })));
        assert!(matches!(read(r#"{"do":"files","name":"docs"}"#), Ok(Action::Files { .. })));
        assert!(matches!(read(r#"{"do":"open","name":"docs","file":"a/b"}"#), Ok(Action::Open { .. })));
        assert!(matches!(read(r#"{"do":"answer","id":1,"yes":false}"#), Ok(Action::Answer { yes: false, .. })));
    }
}
