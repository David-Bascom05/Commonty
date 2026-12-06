//! The app's shared-content session. MLS state is always device-sealed at rest,
//! loaded only under the same lock/idle/agent guard as personal content, and
//! dropped before releasing that guard. No organisation root secret exists.
use crate::device::{now, Device};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::{content::{BoxStore, Content}, KeyRing};
use commonty_accounts_worker::content::Namespace;
use commonty_storage::{boxes::{atomic_write, PieceStore}, keys::{seal_to, DeviceKey}};
use commonty_storage_net::{remote::{parse_spec, RemoteStore}, shared::SharedStore};
use std::sync::Arc;
use zeroize::Zeroizing;

struct Way(Arc<dyn DeviceKey>);
impl Speaker for Way {
    fn public(&self) -> Key { self.0.public() }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] { self.0.sign(bytes) }
}

impl Device {
    pub(crate) fn shared_namespace(&self, service: &str, thing: Key) -> Option<Namespace> {
        self.settings().space.map(|record| Namespace { record, service: service.into(), thing: hex::encode(thing) })
    }

    pub(crate) fn with_shared<T>(&self, namespace: Namespace, run: impl FnOnce(&mut Content<'_>) -> Result<T, String>) -> Result<T, String> {
        let users: Arc<Users> = self.users()?;
        let account = self.account_key()?;
        self.with_client(|client| {
            let device = client.device_key();
            let way: Arc<dyn Speaker> = Arc::new(Way(device.clone()));
            let root = self.dir.join("shared");
            let path = root.join("keyring.sealed");
            let mut ring = match std::fs::read(&path) {
                Ok(sealed) => {
                    let bytes = Zeroizing::new(device.unseal(&sealed).map_err(|e| e.to_string())?);
                    KeyRing::load_saved(users.owner(), account, way.clone(), &bytes)?
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => KeyRing::new(users.owner(), account, way.clone()),
                Err(e) => return Err(e.to_string()),
            };
            let save = {
                let root = root.clone();
                let device = device.clone();
                Arc::new(move |bytes: Zeroizing<Vec<u8>>| -> Result<(), String> {
                    let sealed = seal_to(&device.seal_public(), &bytes).map_err(|e| e.to_string())?;
                    atomic_write(&root, "keyring.sealed", &sealed, None).map_err(|e| e.to_string())
                })
            };
            ring.set_persist(save.clone());
            ring.publish(self.cfg.transport.as_ref())?;
            let boxes: Vec<_> = client.cat.boxes.iter().filter_map(|b| {
                let (key, routes) = parse_spec(&b.path)?;
                if commonty_storage_net::config::place_id(&key) != b.place { return None; }
                let raw: Arc<dyn PieceStore> = Arc::new(RemoteStore::new(key, device.clone(), routes));
                let store = Arc::new(SharedStore::new(raw, users.clone(), account, way.clone(), namespace.clone()));
                Some(BoxStore { disk: key, store: store as Arc<dyn PieceStore> })
            }).collect();
            let result = Content::open(&users, self.cfg.transport.as_ref(), account, way.as_ref(), &mut ring, namespace, &boxes)
                .and_then(|mut content| run(&mut content));
            save(ring.save())?;
            result
        })
    }

    pub(crate) fn shared_save(&self, namespace: Namespace, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.with_shared(namespace, |content| {
            content.put(name, bytes, now())?;
            content.commit().map(|_| ())
        })
    }
}
