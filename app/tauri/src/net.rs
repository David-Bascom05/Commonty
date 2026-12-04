//! The app's own encrypted connections to the owner's boxes
//! (docs/design/app.md): storage/net's RemoteStore, straight to a box on a
//! shared network (Noise) or through the relay where it cannot, every
//! request signed by this device's key. Where the boxes are comes from the
//! storage Worker, signed with its key and checked by the client
//! (storage's locate.rs). None of it is the window's business
use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage_net::arbiter::Worker;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{parse_spec, Nearest, RemoteStore, Route};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Net {
    nearest: Arc<Nearest>,
    // relays whose Worker has been given the account this run
    told: Mutex<BTreeSet<String>>,
}

impl Net {
    /// Every box in the catalog named by a network address, reached as this
    /// device reaches it now (its key, or the recovery key while the account
    /// does not list it yet). Called again after a sync: boxes another device
    /// added, and the device's own key once the account lists it. How many
    /// boxes are on the network
    pub fn connect(&self, c: &mut Client) -> usize {
        let access = c.access();
        let mut n = 0;
        for b in c.cat.boxes.clone() {
            let Some((key, routes)) = parse_spec(&b.path) else {
                continue;
            };
            // the catalog's place is the key's: a record naming another is not taken
            if place_id(&key) != b.place {
                continue;
            }
            if let Some(account) = &access.account {
                for r in &routes {
                    if let Route::Relay(base) = r {
                        let new = self
                            .told
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(base.clone());
                        if new {
                            if let Err(e) = Worker::new(base, access.signer.clone()).account(account) {
                                eprintln!("the Worker did not take the account: {e}");
                            }
                        }
                    }
                }
            }
            let remote = RemoteStore::new(key, access.signer.clone(), routes);
            let store: Arc<dyn PieceStore> = Arc::new(self.nearest.track(b.place, remote));
            let store: Arc<dyn PieceStore> = match access.owner {
                Some(owner) => Arc::new(Scoped::new(store, &owner)),
                None => store,
            };
            c.attach(b.place, &b.region, &b.home, &b.name, store);
            n += 1;
        }
        c.ranker = self.nearest.clone();
        n
    }

    /// Where the boxes are, as the Worker last signed it; kept as it was when
    /// it does not answer. Only with the Worker's key known to the client
    pub fn locate(&self, c: &mut Client) {
        if c.worker_key.is_none() {
            return;
        }
        let Some(base) = relay(c) else { return };
        match Worker::new(&base, c.device_key()).where_now() {
            Ok((seen, named)) => {
                if let Err(e) = c.take_where(seen, named) {
                    eprintln!("where the boxes are: {e}");
                }
            }
            Err(e) => eprintln!("where the boxes are, not heard: {e}"),
        }
    }
}

/// The Worker the boxes' relay is: it saw them connect
fn relay(c: &Client) -> Option<String> {
    c.cat
        .boxes
        .iter()
        .filter_map(|b| parse_spec(&b.path))
        .flat_map(|(_, routes)| routes)
        .find_map(|r| match r {
            Route::Relay(base) => Some(base),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devkey::HeldKey;
    use commonty_app_keystore::FileStore;
    use commonty_storage::boxes::DirStore;
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::keys::{DeviceKey, Keys};
    use commonty_storage_net::remote::spec;
    use commonty_storage_net::server::PieceServer;
    use commonty_storage_net::service::direct;
    use ed25519_dalek::SigningKey;

    // one box on the loopback network, serving `owner`
    fn serve(rt: &tokio::runtime::Runtime, dir: &std::path::Path, owner: [u8; 32]) -> String {
        let key = SigningKey::from_bytes(&[11; 32]);
        let disk = Arc::new(DirStore::create(dir).unwrap());
        let server = Arc::new(PieceServer::new(disk, key.clone(), &[owner], &[], &[], 1 << 30));
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        rt.spawn(direct(listener, server, key.clone()));
        // a box takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        spec(
            &key.verifying_key().to_bytes(),
            &[Route::Direct(format!("http://{addr}"))],
        )
    }

    fn add(c: &mut Client, spec: &str) {
        let (key, _) = parse_spec(spec).unwrap();
        c.cat.boxes.push(BoxRec {
            place: place_id(&key),
            path: spec.to_string(),
            region: "r".into(),
            home: "h".into(),
            name: "box".into(),
        });
        c.save().unwrap();
    }

    #[test]
    fn the_app_lists_and_opens_another_devices_files_from_a_real_box() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        // the owner's laptop, on the command line, saves a file to the box
        let (mut laptop, recovery) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let spec = serve(&rt, &tmp.path().join("box"), laptop.owner());
        add(&mut laptop, &spec);
        let net = Net::default();
        assert_eq!(net.connect(&mut laptop), 1);
        laptop.put("letters/one.txt", b"from the laptop").unwrap();
        laptop.sync().unwrap();
        drop(laptop);

        // the app on an older device of the same owner: master key in a file,
        // the box in its catalog, its own key in the key store
        let app_dir = tmp.path().join("app");
        let keys = Keys::from_recovery(&recovery).unwrap();
        let mut old = Client::create(&app_dir, "phone", keys).unwrap();
        add(&mut old, &spec);
        drop(old);
        let store = FileStore::new(tmp.path().join("keys"));
        let device: Arc<dyn DeviceKey> = Arc::new(HeldKey::load(&store, Some("1234")).unwrap());
        let mut c = Client::open_with(&app_dir, device.clone()).unwrap();
        let net = Net::default();
        assert_eq!(net.connect(&mut c), 1);
        c.sync().unwrap();
        assert!(c.account().member(&device.public()).is_some());
        // reconnected with the device's own key now that the account lists it
        net.connect(&mut c);
        let names: Vec<String> = c.list().into_iter().map(|l| l.name).collect();
        assert_eq!(names, vec!["letters/one.txt".to_string()]);
        assert_eq!(c.get("letters/one.txt").unwrap(), b"from the laptop");
    }

    #[test]
    fn only_network_boxes_whose_place_is_their_key_are_connected() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("d"), "d").unwrap();
        let key = [5u8; 32];
        let good = spec(&key, &[Route::Direct("http://127.0.0.1:9".into())]);
        add(&mut c, &good);
        c.cat.boxes.push(BoxRec {
            place: 1,
            path: good.replace("05", "06"),
            region: "r".into(),
            home: "h".into(),
            name: "liar".into(),
        });
        c.cat.boxes.push(BoxRec {
            place: 2,
            path: tmp.path().join("plain").to_string_lossy().into_owned(),
            region: "r".into(),
            home: "h".into(),
            name: "dir".into(),
        });
        assert_eq!(Net::default().connect(&mut c), 1);
        assert!(c.store(place_id(&key)).is_some());
        assert!(c.store(1).is_none());
    }
}
