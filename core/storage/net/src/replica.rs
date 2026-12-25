//! Copies of one service talk box to box (docs/design/addresses.md, Copies
//! across homes): heartbeats, the standby's copy of the primary's state, and
//! a newer placement passed on, over the transport only, directly or through
//! a relay on one of our boxes. Never through the Cloudflare relay: iroh
//! does not know it, and a path through a relay named by a host (a box's
//! relay behind its tunnel) is closed before anything is said on it.
//!
//! The primary of a service is the first of its copies, in placement order,
//! heard from lately (this box counts itself); when it goes quiet the next
//! takes over.
use crate::copies::{Copies, Placement};
use crate::reach::Book;
use crate::wire::{hex, now, Key};
use commonty_storage::keys::Signers;
use commonty_transport::{Conn, Kind, NodeAddr, NodeKey, Path, Transport};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/copies/1";
// how often each copy tells the others it is there
pub const BEAT: Duration = Duration::from_secs(10);
// heard from within this many seconds: live
pub const LIVE: u64 = 35;
// the most a standby keeps of the primary's state, a beat at a time
pub const MOST_STATE: usize = 32 * 1024;
const MOST_MESSAGE: usize = MOST_STATE * 2 + 16 * 1024;
const DIAL: Duration = Duration::from_secs(8);
// the status the VM tests and the box report read, beside the boxes list
pub const STATUS: &str = "copies-status.json";

// Where a box answers on the transport, from its record in the book: its
// direct UDP addresses, and the relays on our boxes the book names (a
// dialer uses only those in its own set)
pub fn addr_of(book: &Book, key: &Key) -> NodeAddr {
    let mut a = NodeAddr::new(NodeKey(*key));
    if let Some(r) = book.records.get(key) {
        a.direct = r.addrs.iter().filter_map(|x| x.strip_prefix("udp://")?.parse().ok()).collect();
    }
    let mut relays: Vec<String> = book
        .records
        .values()
        .filter_map(|r| r.relay.as_ref().filter(|x| x.ok && !x.spec.is_empty()))
        .filter_map(|x| commonty_transport::RelaySpec::parse(&x.spec).map(|s| s.url))
        .collect();
    relays.sort();
    relays.dedup();
    a.relays = relays;
    a
}

// a path copies may use: direct, or a relay at an IP (one of our boxes'
// public relays); never one named by a host, which sits behind a tunnel
pub fn path_ok(p: &Path) -> bool {
    match p {
        Path::Direct(_) | Path::Other => true,
        // iroh writes the URL with a path ("https://203.0.113.5:443/")
        Path::Relayed(url) => url.strip_prefix("https://").and_then(|rest| rest.split('/').next()).is_some_and(|host| {
            host.parse::<std::net::SocketAddr>().is_ok()
                || host.parse::<std::net::IpAddr>().is_ok()
                || host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok())
        }),
    }
}

fn path_word(p: &Path) -> &'static str {
    match p {
        Path::Direct(_) => "direct",
        Path::Relayed(_) => "relayed",
        Path::Other => "other",
    }
}

// (service, box): when last heard, and by which kind of path
type Heard = BTreeMap<(String, Key), (u64, &'static str)>;

pub type SignersOf = Arc<dyn Fn(&Key) -> Option<Signers> + Send + Sync>;

pub struct Replicas {
    pub copies: Arc<Copies>,
    transport: Arc<dyn Transport>,
    heard: Mutex<Heard>,
    // each service's state as this box holds it: its number and bytes
    state: Mutex<BTreeMap<String, (u64, Vec<u8>)>>,
    signers: SignersOf,
    status_at: Option<PathBuf>,
}

impl Replicas {
    pub fn new(copies: Arc<Copies>, transport: Arc<dyn Transport>, signers: SignersOf, state: Option<PathBuf>) -> Arc<Replicas> {
        Arc::new(Replicas {
            copies,
            transport,
            heard: Mutex::default(),
            state: Mutex::default(),
            signers,
            status_at: state.map(|d| d.join(STATUS)),
        })
    }

    fn heard(&self) -> std::sync::MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(|e| e.into_inner())
    }

    // the copies heard from lately, this box among them
    pub fn live(&self, service: &str, copies: &[Key], t: u64) -> Vec<Key> {
        let heard = self.heard();
        copies
            .iter()
            .filter(|k| **k == self.copies.me || heard.get(&(service.to_string(), **k)).is_some_and(|(at, _)| t.saturating_sub(*at) <= LIVE))
            .copied()
            .collect()
    }

    // the first live copy in placement order. None while the boxes list has
    // run out and others hold a copy too: they are then not heard, by the
    // list and not by being gone, and each would take itself for the first
    pub fn primary(&self, service: &str, copies: &[Key], t: u64) -> Option<Key> {
        if copies.len() > 1 && self.copies.listed.lapsed() {
            return None;
        }
        self.live(service, copies, t).first().copied()
    }

    // the primary's state, handed to the standbys with every beat
    pub fn set_state(&self, service: &str, data: Vec<u8>) -> Result<u64, String> {
        if data.len() > MOST_STATE {
            return Err(format!("at most {MOST_STATE} bytes a beat"));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let seq = st.get(service).map_or(1, |(n, _)| n + 1);
        st.insert(service.to_string(), (seq, data));
        Ok(seq)
    }

    pub fn state(&self, service: &str) -> Option<(u64, Vec<u8>)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).get(service).cloned()
    }

    fn beat_for(&self, service: &str) -> Value {
        let mut m = json!({ "service": service, "at": now() });
        if let Some(id) = crate::wire::unhex32(service) {
            if let Some(p) = self.copies.placement(&id) {
                m["placement"] = p.to_json();
            }
        }
        if let Some((seq, data)) = self.state(service) {
            m["seq"] = json!(seq);
            m["state"] = json!(hex(&data));
        }
        m
    }

    // what another copy said: counted only from a copy of a service this
    // box holds too, over a path copies may use
    pub fn take(&self, from: &Key, path: &Path, m: &Value) -> bool {
        if !path_ok(path) {
            return false;
        }
        let Some(service) = m["service"].as_str().filter(|s| s.len() <= 64) else { return false };
        let mine = self.copies.mine();
        let Some((_, copies)) = mine.iter().find(|(s, _)| s == service) else { return false };
        // a newer placement, from another copy: the device's signature counts
        if let Some(p) = Placement::from_json(&m["placement"]) {
            if let Some(s) = (self.signers)(&p.owner) {
                self.copies.newer(p, &s);
            }
        }
        if !copies.contains(from) {
            return false;
        }
        self.heard().insert((service.to_string(), *from), (now(), path_word(path)));
        if let (Some(seq), Some(data)) = (m["seq"].as_u64(), m["state"].as_str()) {
            let data = hex::decode(data).unwrap_or_default();
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if data.len() <= MOST_STATE && st.get(service).is_none_or(|(n, _)| seq > *n) {
                st.insert(service.to_string(), (seq, data));
            }
        }
        true
    }

    // Answers other copies on one connection
    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != Kind::Box || !path_ok(&conn.path()) {
            conn.close("copies talk box to box, never through a tunnel");
            return;
        }
        let from = conn.key().0;
        while let Ok(mut s) = conn.accept().await {
            let mut buf = Vec::new();
            if (&mut s.recv).take(MOST_MESSAGE as u64 + 1).read_to_end(&mut buf).await.is_err() || buf.len() > MOST_MESSAGE {
                continue;
            }
            let ok = serde_json::from_slice::<Value>(&buf).is_ok_and(|m| self.take(&from, &conn.path(), &m));
            let _ = s.send.write_all(if ok { b"ok" } else { b"no" }).await;
            let _ = s.send.shutdown().await;
        }
    }

    async fn tell(&self, to: &Key, conns: &mut BTreeMap<Key, Conn>, m: &Value) -> Result<&'static str, String> {
        let conn = match conns.get(to) {
            Some(c) if path_ok(&c.path()) => c.clone(),
            _ => {
                let addr = addr_of(&self.copies.listed.book(), to);
                let c = tokio::time::timeout(DIAL, self.transport.dial(&addr, ALPN))
                    .await
                    .map_err(|_| "no answer".to_string())?
                    .map_err(|e| e.to_string())?;
                conns.insert(*to, c.clone());
                c
            }
        };
        if !path_ok(&conn.path()) {
            conn.close("not a path for copies");
            conns.remove(to);
            return Err("only through a tunnel".into());
        }
        let mut s = conn.open().await.map_err(|e| {
            conns.remove(to);
            e.to_string()
        })?;
        s.send.write_all(&serde_json::to_vec(m).unwrap_or_default()).await.map_err(|e| e.to_string())?;
        s.send.shutdown().await.map_err(|e| e.to_string())?;
        let mut answer = Vec::new();
        let _ = tokio::time::timeout(DIAL, (&mut s.recv).take(16).read_to_end(&mut answer)).await;
        Ok(path_word(&conn.path()))
    }

    // Each beat: every copy of every service this box holds told it is here
    pub async fn beat(self: Arc<Self>) {
        let mut conns: BTreeMap<Key, Conn> = BTreeMap::new();
        loop {
            for (service, copies) in self.copies.mine() {
                let m = self.beat_for(&service);
                for to in copies.iter().filter(|k| **k != self.copies.me) {
                    if let Err(e) = self.tell(to, &mut conns, &m).await {
                        eprintln!("copies: {} not told about {}: {e}", &hex(to)[..8], &service[..service.len().min(16)]);
                    }
                }
            }
            self.write_status();
            tokio::time::sleep(BEAT).await;
        }
    }

    pub fn status(&self) -> Value {
        let t = now();
        let heard = self.heard().clone();
        let services: Vec<Value> = self
            .copies
            .mine()
            .into_iter()
            .map(|(service, copies)| {
                let live: Vec<Value> = self
                    .live(&service, &copies, t)
                    .iter()
                    .map(|k| {
                        let path = if *k == self.copies.me { "self" } else { heard.get(&(service.clone(), *k)).map_or("", |(_, p)| *p) };
                        json!({ "box": hex(k), "path": path })
                    })
                    .collect();
                json!({
                    "service": service,
                    "copies": copies.iter().map(|k| hex(k)).collect::<Vec<_>>(),
                    "live": live,
                    "primary": self.primary(&service, &copies, t).map(|k| hex(&k)),
                    "seq": self.state(&service).map(|s| s.0),
                })
            })
            .collect();
        json!({ "at": t, "box": hex(&self.copies.me), "services": services, "placement": self.copies.status() })
    }

    fn write_status(&self) {
        let Some(path) = &self.status_at else { return };
        let tmp = path.with_extension("tmp");
        let _ = std::fs::write(&tmp, serde_json::to_vec(&self.status()).unwrap_or_default()).and_then(|_| std::fs::rename(&tmp, path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copies::{CopiesConfig, FleetService};
    use crate::listed::Listed;
    use commonty_transport::mem::Hub;
    use commonty_transport::{Peer, Roster};
    use ed25519_dalek::SigningKey;

    fn k(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    #[test]
    fn copies_never_use_a_relay_behind_a_tunnel() {
        assert!(path_ok(&Path::Direct("10.0.0.1:7481".parse().unwrap())));
        assert!(path_ok(&Path::Relayed("https://203.0.113.5:443".into())));
        assert!(path_ok(&Path::Relayed("https://20.0.0.1:8443/".into())), "as iroh writes it");
        assert!(path_ok(&Path::Relayed("https://[2001:db8::5]:443/".into())));
        assert!(path_ok(&Path::Relayed("https://203.0.113.5/".into())));
        assert!(!path_ok(&Path::Relayed("https://relay-home1.commonty.org/".into())));
        assert!(!path_ok(&Path::Relayed("https://relay-home1.commonty.org".into())));
        assert!(!path_ok(&Path::Relayed("https://storage.commonty.workers.dev/relay".into())));
    }

    // two copies of a fleet service hear each other's beats over the
    // transport, the standby takes the primary's state, and when the
    // primary goes quiet the standby is primary
    #[tokio::test]
    async fn copies_beat_hand_over_state_and_take_over() {
        let net = Hub::new();
        let roster = Roster::new();
        for n in [1u8, 2] {
            roster.set(NodeKey(k(n).verifying_key().to_bytes()), Peer { kind: Kind::Box, name: format!("b{n}"), owner: String::new() });
        }
        let cfg = CopiesConfig { room: Some((4000, 8 << 30)), fleet: vec![FleetService { name: "git".into(), want: 2, cpu_millis: 100, memory: 1 << 20, local: None }], ..CopiesConfig::default() };
        // one book both boxes hold, with both rooms
        let make = |n: u8| Copies::new(Arc::new(k(n)), Arc::new(Listed::default()), cfg.clone(), vec![], None);
        let (c1, c2) = (make(1), make(2));
        let r1 = c1.sign_room(now());
        let r2 = c2.sign_room(now());
        for c in [&c1, &c2] {
            let mut b = Book::default();
            for (n, r) in [(1u8, &r1), (2, &r2)] {
                b.take(crate::reach::Record { key: k(n).verifying_key().to_bytes(), addrs: vec![], addrs_at: 0, addrs_sig: None, relay: None, room: Some(r.clone()) });
            }
            c.listed.replace(vec![
                crate::arbiter::FleetBox { name: "b1".into(), key: k(1).verifying_key().to_bytes(), at: 1, tpm_sig: None, addrs: vec![], relay: None },
                crate::arbiter::FleetBox { name: "b2".into(), key: k(2).verifying_key().to_bytes(), at: 1, tpm_sig: None, addrs: vec![], relay: None },
            ]);
            c.listed.take_book(b);
            assert_eq!(c.round(), vec!["git".to_string()]);
        }
        let t1 = net.node(NodeKey(k(1).verifying_key().to_bytes()), roster.clone(), vec![ALPN.to_vec()]);
        let t2 = net.node(NodeKey(k(2).verifying_key().to_bytes()), roster.clone(), vec![ALPN.to_vec()]);
        let none: SignersOf = Arc::new(|_| None);
        let (p1, p2) = (Replicas::new(c1.clone(), t1.clone(), none.clone(), None), Replicas::new(c2.clone(), t2.clone(), none, None));
        for (t, p) in [(t1.clone(), p1.clone()), (t2.clone(), p2.clone())] {
            tokio::spawn(async move {
                while let Some(c) = t.accept().await {
                    tokio::spawn(p.clone().answer(c));
                }
            });
        }
        let copies = c1.holders("git");
        assert_eq!(copies.len(), 2);
        let first = copies[0];
        let (prim, stand) = if first == c1.me { (p1.clone(), p2.clone()) } else { (p2.clone(), p1.clone()) };
        prim.set_state("git", b"wal 1".to_vec()).unwrap();
        let mut conns = BTreeMap::new();
        let other = if first == c1.me { c2.me } else { c1.me };
        prim.tell(&other, &mut conns, &prim.beat_for("git")).await.unwrap();
        let mut conns2 = BTreeMap::new();
        stand.tell(&first, &mut conns2, &stand.beat_for("git")).await.unwrap();
        let t = now();
        assert_eq!(prim.live("git", &copies, t).len(), 2);
        assert_eq!(stand.primary("git", &copies, t), Some(first));
        assert_eq!(stand.state("git"), Some((1, b"wal 1".to_vec())));
        // the primary goes quiet: the standby is primary
        stand.heard().clear();
        assert_eq!(stand.primary("git", &copies, t), Some(other));
        // its list run out, a copy is not the primary by being alone; the
        // list read again, it is as before
        let at = stand.copies.listed.boxes();
        stand.copies.listed.replace_at(at.clone(), t - crate::listed::FRESH_FOR - 1);
        assert_eq!(stand.primary("git", &copies, t), None);
        stand.copies.listed.replace(at);
        assert_eq!(stand.primary("git", &copies, t), Some(other));
        // restarted with its kept list refused (a full disk, an older file
        // put back): none held is not none there
        let dir = tempfile::TempDir::new().unwrap();
        let wk = [9; 32];
        std::fs::write(dir.path().join(crate::listed::DATED), format!("{t} {t}")).unwrap();
        let listed = Arc::new(Listed::kept_at(dir.path().join(crate::listed::FILE), &wk));
        assert!(listed.boxes().is_empty());
        let c = Copies::new(Arc::new(k(1)), listed, CopiesConfig::default(), vec![], None);
        let p = Replicas::new(c, t1.clone(), Arc::new(|_: &Key| None), None);
        assert_eq!(p.primary("git", &copies, t), None, "each copy would take the lead");
        // a box that holds no copy is not heard
        assert!(!stand.take(&k(9).verifying_key().to_bytes(), &Path::Other, &json!({ "service": "git" })));
    }
}
