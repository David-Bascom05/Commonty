//! The S3 address on this computer (docs/design/buckets.md). A bucket is a
//! Files space under the account's own record; the keys and their secrets are
//! sealed to this device, which alone makes and checks them. What serves them
//! is `commonty_buckets::local`; here is only where its state is kept and how
//! a bucket's space is opened.

use crate::device::Device;
use commonty_accounts_core::access::Kind;
use commonty_accounts_keys::content::Content;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::record_id;
use commonty_buckets::local::{Keep, Local};
use commonty_buckets::store::{Bucket, Failed};
use commonty_buckets_files::{Files, Spaces};
use commonty_storage::keys::seal_to;
use std::sync::Arc;

const STATE: &str = "buckets.sealed";
const LIMIT: u64 = 4 << 20;

struct Kept(Arc<Device>);

impl Keep for Kept {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        use std::io::Read;
        let file = match std::fs::File::open(self.0.dir.join(STATE)) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let mut sealed = Vec::new();
        file.take(LIMIT).read_to_end(&mut sealed).map_err(|e| e.to_string())?;
        let device = self.0.with_client(|c| Ok(c.device_key()))?;
        Ok(Some(device.unseal(&sealed).map_err(|e| e.to_string())?))
    }

    fn save(&self, state: &[u8]) -> Result<(), String> {
        let device = self.0.with_client(|c| Ok(c.device_key()))?;
        let sealed = seal_to(&device.seal_public(), state).map_err(|e| e.to_string())?;
        if sealed.len() as u64 >= LIMIT {
            return Err("too many buckets and keys for this device".into());
        }
        commonty_storage::boxes::atomic_write(&self.0.dir, STATE, &sealed, None).map_err(|e| e.to_string())
    }
}

struct Own(Arc<Device>);

impl Own {
    fn record(&self) -> Result<String, String> {
        let users = self.0.users()?;
        Ok(hex::encode(record_id(&users.owner(), &self.0.account_key()?)))
    }
}

impl Spaces for Own {
    fn buckets(&self) -> Vec<Bucket> {
        let held: Result<Vec<Bucket>, String> = (|| {
            let Some(bytes) = Kept(self.0.clone()).load()? else { return Ok(Vec::new()) };
            let state: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let buckets = state["buckets"].clone();
            let buckets: std::collections::BTreeMap<String, Bucket> =
                serde_json::from_value(buckets).map_err(|e| e.to_string())?;
            Ok(buckets.into_values().collect())
        })();
        held.unwrap_or_default()
    }

    fn open(&self, bucket: &Bucket, writing: bool, f: &mut dyn FnMut(&mut Content<'_>)) -> Result<(), Failed> {
        // locked, offline, or the space gone: said as unreachable
        let record = self.record().map_err(|_| Failed::Unavailable)?;
        let namespace = Namespace { record, service: "files".into(), thing: hex::encode(bucket) };
        self.0
            .with_shared(namespace, writing, |content| {
                f(content);
                Ok(())
            })
            .map_err(|_| Failed::Unavailable)
    }
}

impl Device {
    /// This computer's S3 address: serve it while unlocked, and drop it on lock.
    pub fn buckets_local(self: &Arc<Self>) -> Result<Local, String> {
        Local::open(Arc::new(Files(Own(self.clone()))), Box::new(Kept(self.clone())))
    }

    /// Makes a new, empty, private bucket.
    pub fn bucket_make(self: &Arc<Self>, local: &Local, name: &str) -> Result<(), String> {
        if !commonty_buckets::local::bucket_name_ok(name) {
            return Err("a bucket's name is 3 to 63 small letters, digits and single hyphens".into());
        }
        if local.buckets().iter().any(|(n, _)| n == name) {
            return Err("that bucket is here already".into());
        }
        let users = self.users()?;
        let account = self.account_key()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let way = crate::signin::Speak(device.as_ref());
        let record = record_id(&users.owner(), &account);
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
