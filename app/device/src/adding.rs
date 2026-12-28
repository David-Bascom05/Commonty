//! A locked phone's own way to the boxes (docs/design/add-key.md): a
//! transport whose node key is the add key, open only while it sends. It goes
//! straight to a box, or through a relay on one of our boxes, which it shows
//! its grant. Nothing here needs the account's keys or its catalog.
use crate::net::{off_runtime, with_relays, Net};
use commonty_storage::keys::Key;
use commonty_storage::sending::DropBox;
use commonty_storage_net::config::place_id;
use commonty_storage_net::drops::DropAt;
use commonty_storage_net::link::{roster_of, Link};
use commonty_storage_net::remote::{parse_spec, Route};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::RelaySpec;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

/// Our relays, as the unlocked app last knew them
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Relays {
    pub via: Vec<String>,
    // as the boxes list writes them
    pub pinned: Vec<String>,
}

impl Net {
    /// The relays this device goes through now
    pub fn relays(&self) -> Relays {
        let (via, pinned) = self.relays_now();
        Relays { via, pinned: pinned.iter().map(RelaySpec::to_string).collect() }
    }
}

pub struct Way {
    adder: SigningKey,
    link: Arc<Link>,
    endpoint: Arc<IrohTransport>,
    // through which relays a box is asked for
    relays: Vec<String>,
    // None once it is closed
    rt: Option<tokio::runtime::Runtime>,
}

// the boxes whose address checks out, each with its key and routes
fn named(boxes: &[(u64, String)]) -> Vec<(u64, Key, Vec<Route>)> {
    boxes.iter().filter_map(|(place, at)| parse_spec(at).filter(|(k, _)| place_id(k) == *place).map(|(k, r)| (*place, k, r))).collect()
}

impl Way {
    /// `shows`: what our relays let the add key in by (`relay_gate::adder_token`)
    pub fn open(adder: &SigningKey, boxes: &[(u64, String)], relays: &Relays, shows: &str) -> Result<Way, String> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_name("adding").enable_all().build().map_err(|e| e.to_string())?;
        // it takes no connection, and makes one only with these boxes
        let trust = commonty_transport::Roster::new();
        trust.replace(roster_of(&named(boxes).iter().map(|(p, k, _)| (p.to_string(), *k)).collect::<Vec<_>>()));
        let mut c = Config::new(adder.to_bytes(), trust);
        c.relays = relays.via.clone();
        c.pinned = relays.pinned.iter().filter_map(|r| RelaySpec::parse(r)).collect();
        c.relay_token = (!shows.is_empty()).then(|| shows.to_string());
        let through = c.relays.iter().cloned().chain(c.pinned.iter().map(|r| r.url.clone())).collect();
        let endpoint = off_runtime(|| rt.block_on(IrohTransport::bind(c))).map_err(|e| e.to_string())?;
        let link = Link::new(rt.handle().clone());
        link.set(endpoint.clone());
        Ok(Way { adder: adder.clone(), link, endpoint, relays: through, rt: Some(rt) })
    }

    /// The boxes to put parts down at, in the space of `owner`
    pub fn boxes(&self, owner: &Key, boxes: &[(u64, String)]) -> Vec<(u64, Box<dyn DropBox>)> {
        let mut out: Vec<(u64, Box<dyn DropBox>)> = vec![];
        for (place, key, mut routes) in named(boxes) {
            with_relays(&mut routes, &key, &self.relays);
            if let Some(b) = DropAt::new(owner, key, Arc::new(self.adder.clone()), routes, Some(self.link.clone())) {
                out.push((place, Box::new(b)));
            }
        }
        out
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        self.link.clear();
        let Some(rt) = self.rt.take() else { return };
        let endpoint = self.endpoint.clone();
        off_runtime(|| {
            let _ = rt.block_on(async move { tokio::time::timeout(Duration::from_secs(2), commonty_transport::Transport::close(endpoint.as_ref())).await });
        });
        rt.shutdown_background();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_accounts_core::policy::Purpose;
    use commonty_storage::boxes::DirStore;
    use commonty_storage::catalog::BoxRec;
    use commonty_storage::client::Client;
    use commonty_storage::dropped::About;
    use commonty_storage::keys::KeySigner;
    use commonty_storage::sending::{Sent, Upload};
    use commonty_storage_net::link::{serve_with, BoxTrust, ALPN};
    use commonty_storage_net::relay_gate::{adder_token, RelayGate};
    use commonty_storage_net::remote::spec;
    use commonty_storage_net::removed::{RootGate, RootSource};
    use commonty_storage_net::server::PieceServer;
    use commonty_storage_net::service::direct;
    use commonty_transport::relay::{Relay, RelayCert};
    use commonty_transport::{NodeAddr, Roster, Transport};
    use std::collections::BTreeMap;

    struct One(Key);
    impl RootSource for One {
        fn roots(&self) -> Result<BTreeMap<Key, Key>, String> { Ok([(self.0, self.0)].into()) }
        fn allows(&self, _: &Key, _: Purpose, _: u64) -> Result<bool, String> { Ok(true) }
    }

    // a box that answers on the transport alone, and a relay it serves
    #[test]
    fn an_add_key_reaches_a_box_straight_and_through_a_relay_by_its_grant() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let (mut laptop, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        let key = SigningKey::from_bytes(&[12; 32]);
        let box_key = key.verifying_key().to_bytes();
        let disk = Arc::new(DirStore::create(&tmp.path().join("box")).unwrap());
        let server = Arc::new(PieceServer::new(disk, key.clone(), &[laptop.owner()], &[], &[], 1 << 30).uploads_on_a_disk_of(500 << 20, 1000 << 20));

        // the relay, taken by its pin as the boxes list has it
        let cert = RelayCert::make().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let roster = Roster::new();
        roster.replace(roster_of(&[("box".into(), box_key)]));
        let gate = RelayGate::new(roster, Some(Arc::new(RootGate::new(Box::new(One(laptop.owner())), 0))));
        let urls = [format!("https://{at}")];
        let relay = rt.block_on(Relay::spawn_public_on(listener, "127.0.0.1:0".parse().unwrap(), &cert, &urls, gate, 0)).unwrap();
        let pinned = RelaySpec::new(at, relay.quic_addr().unwrap().port(), cert.pin());

        let mut c = Config::new(key.to_bytes(), Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![server.clone()] }));
        c.alpns = vec![ALPN.to_vec()];
        c.bind = vec!["127.0.0.1:0".parse().unwrap()];
        c.pinned = vec![pinned.clone()];
        let on_box = rt.block_on(IrohTransport::bind(c)).unwrap();
        assert!(rt.block_on(on_box.online(Duration::from_secs(30))));
        rt.spawn(serve_with(on_box.clone(), server.clone(), None, None));

        // the unlocked device: its account on the box, then the grant
        let place = place_id(&box_key);
        let straight = spec(&box_key, &[Route::Net(NodeAddr { relays: vec![], ..on_box.addr() })]);
        // the web relay every box names, which an add key never uses
        let away = spec(&box_key, &[Route::Relay("http://127.0.0.1:9".into())]);
        let house = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let joins = Route::Direct(format!("http://{}", house.local_addr().unwrap()));
        rt.spawn(direct(house, server, key.clone()));
        laptop.cat.boxes.push(BoxRec { place, path: spec(&box_key, &[joins]), region: "r".into(), home: "h".into(), name: "box".into() });
        laptop.save().unwrap();
        let net = Net::default();
        assert_eq!(net.connect(&mut laptop), 1);
        laptop.put("a", b"b").unwrap();
        laptop.sync().unwrap();
        let now = crate::device::now();
        let adder = SigningKey::from_bytes(&[33; 32]);
        let granting = laptop.granting();
        let g = granting.next(&adder.public(), 0, now).unwrap();
        assert_eq!(granting.put(&g), vec![place]);

        let owner = laptop.owner();
        let chain = laptop.account().encode();
        let relays = Relays { via: vec![], pinned: vec![pinned.to_string()] };
        let send = |at: &str, relays: &Relays, shows: &str, file: &[u8]| -> bool {
            let to = [(place, at.to_string())];
            let way = Way::open(&adder, &to, relays, shows).unwrap();
            let boxes = way.boxes(&owner, &to);
            let boxes: Vec<(u64, &dyn DropBox)> = boxes.iter().map(|(p, b)| (*p, b.as_ref())).collect();
            assert_eq!(boxes.len(), 1);
            let about = About { name: "a.jpg".into(), kind: String::new(), folder: "Camera".into(), time: 1 };
            let mut u = Upload::begin(about, std::io::Cursor::new(file)).unwrap();
            let sent = u.go(&adder, (g.grant.gen, &g.inbox), &mut std::io::Cursor::new(file), &boxes, now, &mut |_| Ok(true));
            matches!(sent, Ok(Sent::All))
        };
        let there = || laptop.drops().waiting().len();
        assert!(send(&straight, &Relays::default(), "", b"at home"));
        assert_eq!(there(), 1);
        // from away there is the relay alone: it lets the key in by its grant
        assert!(!send(&away, &relays, "", b"shows nothing"));
        assert_eq!(there(), 1);
        assert!(send(&away, &relays, &adder_token(&chain, &g.signed), b"from away"));
        assert_eq!(there(), 2);
        // a box named by another's key is not asked at all
        let to = [(place ^ 1, straight.clone())];
        assert!(Way::open(&adder, &to, &relays, "").unwrap().boxes(&owner, &to).is_empty());
    }
}
