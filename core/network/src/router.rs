// Packets between a node's local ports (a device's interface, a VM on a box,
// the app's own network) and the other carriers of its networks, as
// datagrams on one transport connection per pair of carriers (a packet larger
// than the path takes goes on a stream of that connection instead). Every
// packet is checked against the networks in force when it arrives
// (`rules::admit`), so a node the records drop is refused from that moment,
// and its connections are closed.

use crate::addr::{NetId, Tag};
use crate::dns::{self, Names};
use crate::packet;
use crate::rules::{self, Network};
use bytes::{Bytes, BytesMut};
use commonty_transport::{Conn, Kind, NodeAddr, NodeKey, Peer, SendHalf, Transport};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

pub const ALPN: &[u8] = b"commonty/net/1";

/// The `owner` of a peer let in only because a network carries it: a node
/// that serves other protocols takes nothing else from it (`only_network`).
pub const NET_ONLY: &str = "commonty/net only";

/// Whether a connection must be refused: a peer let in only for the
/// networks, on any protocol but theirs.
pub fn only_network(peer: &Peer, alpn: &[u8]) -> bool {
    peer.owner == NET_ONLY && alpn != ALPN
}

const QUEUE: usize = 512;
// packets held for a peer while it is dialed
const PENDING: usize = 64;
const DIAL: Duration = Duration::from_secs(15);
/// a node with no port here is asked to wake at most once in this long
pub const WAKE_EVERY: Duration = Duration::from_secs(5);

/// Called with a local node's `name.owner` when a packet for it arrives
/// and no port is attached for it (an asleep game server: games.md, Where
/// they run). Called on the packet's path: it must not block.
pub type Wake = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct View {
    nets: Vec<Network>,
    by_tag: HashMap<Tag, usize>,
    // each local node's own: what its network(s) let it resolve
    names: HashMap<(Tag, String), Names>,
}

/// A local node's end: packets for it come out of `rx`; it sends with `Router::send`.
pub struct Port {
    pub net: NetId,
    /// the node's `name.owner`
    pub node: String,
    pub rx: mpsc::Receiver<Bytes>,
}

struct Link {
    conn: Conn,
    stream: tokio::sync::Mutex<Option<SendHalf>>,
}

#[derive(Default)]
struct Peers {
    links: HashMap<NodeKey, Vec<Arc<Link>>>,
    pending: HashMap<NodeKey, Vec<Bytes>>,
}

pub struct Router {
    me: NodeKey,
    transport: Arc<dyn Transport>,
    view: RwLock<Arc<View>>,
    locals: Mutex<HashMap<(Tag, String), mpsc::Sender<Bytes>>>,
    peers: Mutex<Peers>,
    hints: RwLock<HashMap<NodeKey, NodeAddr>>,
    wake: RwLock<Option<Wake>>,
    woken: Mutex<HashMap<String, std::time::Instant>>,
    /// packets refused (by rule, by address or as unknown), for tests and logs
    pub refused: std::sync::atomic::AtomicU64,
}

fn frame(tag: &Tag, p: &[u8]) -> Bytes {
    let mut b = BytesMut::with_capacity(8 + p.len());
    b.extend_from_slice(tag);
    b.extend_from_slice(p);
    b.freeze()
}

impl Router {
    pub fn new(transport: Arc<dyn Transport>) -> Arc<Router> {
        Arc::new(Router {
            me: transport.key(),
            transport,
            view: RwLock::new(Arc::new(View::default())),
            locals: Mutex::new(HashMap::new()),
            peers: Mutex::new(Peers::default()),
            hints: RwLock::new(HashMap::new()),
            wake: RwLock::new(None),
            woken: Mutex::new(HashMap::new()),
            refused: Default::default(),
        })
    }

    pub fn key(&self) -> NodeKey {
        self.me
    }

    fn view(&self) -> Arc<View> {
        self.view.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn networks(&self) -> Vec<Network> {
        self.view().nets.clone()
    }

    /// What a local node resolves.
    pub fn names(&self, net: &NetId, node: &str) -> Names {
        self.view().names.get(&(net.tag(), node.to_string())).cloned().unwrap_or_default()
    }

    /// The networks as the records say now, replacing the last: every
    /// connection to a key that no longer carries a node ours may reach is
    /// closed, and every local port whose node is gone or moved ends.
    pub fn set(&self, nets: Vec<Network>) {
        let by_tag = nets.iter().enumerate().map(|(i, n)| (n.id.tag(), i)).collect();
        let names = nets
            .iter()
            .flat_map(|n| n.nodes.iter().filter(|x| x.carrier == self.me).map(move |x| (n.id, x.key())))
            .map(|(id, k)| ((id.tag(), k.clone()), Names::for_node(&nets, &id, &k)))
            .collect();
        let v = Arc::new(View { nets, by_tag, names });
        *self.view.write().unwrap_or_else(|e| e.into_inner()) = v.clone();
        let gone: Vec<Arc<Link>> = {
            let mut p = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            let drop: Vec<NodeKey> = p.links.keys().filter(|k| !rules::peers(&v.nets, &self.me, k)).copied().collect();
            drop.iter().flat_map(|k| {
                p.pending.remove(k);
                p.links.remove(k).unwrap_or_default()
            }).collect()
        };
        for l in gone {
            l.conn.close("403 not on a network with this node");
        }
        self.locals.lock().unwrap_or_else(|e| e.into_inner()).retain(|(tag, node), _| {
            v.by_tag.get(tag).is_some_and(|&i| v.nets[i].nodes.iter().any(|n| n.key() == *node && n.carrier == self.me))
        });
    }

    /// Where carriers may be reached (from the signed boxes list); a key with
    /// no hint is dialed through our relays.
    pub fn set_hints(&self, hints: HashMap<NodeKey, NodeAddr>) {
        *self.hints.write().unwrap_or_else(|e| e.into_inner()) = hints;
    }

    /// What the records make of a key, for the transport's trust: a peer
    /// only while it carries a node one of ours may reach.
    pub fn knows(&self, key: &NodeKey) -> Option<Peer> {
        let v = self.view();
        rules::peers(&v.nets, &self.me, key).then(|| Peer { kind: Kind::Device, name: key.hex()[..16].to_string(), owner: NET_ONLY.to_string() })
    }

    /// The port of a node this key carries, replacing any it had.
    pub fn attach(&self, net: &NetId, node: &str) -> Option<Port> {
        let v = self.view();
        let n = &v.nets[*v.by_tag.get(&net.tag())?];
        n.nodes.iter().find(|x| x.key() == node && x.carrier == self.me)?;
        let (tx, rx) = mpsc::channel(QUEUE);
        self.locals.lock().unwrap_or_else(|e| e.into_inner()).insert((net.tag(), node.to_string()), tx);
        Some(Port { net: *net, node: node.to_string(), rx })
    }

    /// The nodes this key carries now, as (network, `name.owner`).
    pub fn local_nodes(&self) -> Vec<(NetId, String)> {
        let v = self.view();
        v.nets.iter().flat_map(|n| n.nodes.iter().filter(|x| x.carrier == self.me).map(|x| (n.id, x.key()))).collect()
    }

    /// What to call when a packet comes for a node this key carries but
    /// has no port for (`Wake`); the packet itself is dropped as before.
    pub fn set_wake(&self, wake: Wake) {
        *self.wake.write().unwrap_or_else(|e| e.into_inner()) = Some(wake);
    }

    fn deliver(&self, tag: &Tag, node: &str, p: Bytes) {
        let tx = self.locals.lock().unwrap_or_else(|e| e.into_inner()).get(&(*tag, node.to_string())).cloned();
        match tx {
            Some(tx) if !tx.is_closed() => {
                let _ = tx.try_send(p);
            }
            // a port whose end went (its VM stopped) is no port
            _ => self.wake(node),
        }
    }

    fn wake(&self, node: &str) {
        let Some(wake) = self.wake.read().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        {
            let now = std::time::Instant::now();
            let mut woken = self.woken.lock().unwrap_or_else(|e| e.into_inner());
            if woken.get(node).is_some_and(|at| now.duration_since(*at) < WAKE_EVERY) {
                return;
            }
            if woken.len() >= 4096 {
                woken.retain(|_, at| now.duration_since(*at) < WAKE_EVERY);
            }
            woken.insert(node.to_string(), now);
        }
        wake(node);
    }

    fn refuse(&self) {
        self.refused.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// A packet a local node sent: answered here (its network's DNS),
    /// delivered to another local node, or sent to the destination's carrier.
    pub fn send(self: &Arc<Self>, net: &NetId, node: &str, p: Bytes) {
        let tag = net.tag();
        let v = self.view();
        let Some(&ni) = v.by_tag.get(&tag) else { return self.refuse() };
        let n = &v.nets[ni];
        let Some(a) = n.nodes.iter().position(|x| x.key() == node && x.carrier == self.me) else { return self.refuse() };
        let Some((src, dst)) = packet::addrs(&p) else { return self.refuse() };
        if dst == IpAddr::V6(n.id.dns6()) || dst == IpAddr::V4(n.id.dns4()) {
            if n.nodes[a].has(src) {
                if let Some((sport, 53, q)) = packet::udp(&p) {
                    let names = v.names.get(&(tag, node.to_string())).cloned().unwrap_or_default();
                    if let Some(r) = dns::answer(&names, q).and_then(|a| packet::make_udp(dst, 53, src, sport, &a)) {
                        self.deliver(&tag, node, r.into());
                    }
                }
            }
            return;
        }
        let Some(b) = rules::route(n, a, src, dst) else { return self.refuse() };
        let to = &n.nodes[b];
        if to.carrier == self.me {
            return self.deliver(&tag, &to.key(), p);
        }
        self.to_peer(to.carrier, frame(&tag, &p));
    }

    fn to_peer(self: &Arc<Self>, key: NodeKey, f: Bytes) {
        let link = {
            let mut p = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            match p.links.get(&key).and_then(|l| l.last()).cloned() {
                Some(l) => l,
                None => {
                    let q = p.pending.entry(key).or_default();
                    let first = q.is_empty();
                    if q.len() < PENDING {
                        q.push(f);
                    }
                    if first {
                        let me = self.clone();
                        tokio::spawn(async move { me.dial(key).await });
                    }
                    return;
                }
            }
        };
        self.write(link, f);
    }

    fn write(self: &Arc<Self>, link: Arc<Link>, f: Bytes) {
        if link.conn.max_datagram().is_some_and(|m| f.len() <= m) && link.conn.send_datagram(f.clone()).is_ok() {
            return;
        }
        tokio::spawn(async move {
            let mut s = link.stream.lock().await;
            if s.is_none() {
                match link.conn.open().await {
                    Ok(st) => *s = Some(st.send),
                    Err(_) => return,
                }
            }
            let w = s.as_mut().expect("opened");
            let len = (f.len() as u16).to_be_bytes();
            if w.write_all(&len).await.is_err() || w.write_all(&f).await.is_err() {
                *s = None;
            }
        });
    }

    async fn dial(self: Arc<Self>, key: NodeKey) {
        let addr = self.hints.read().unwrap_or_else(|e| e.into_inner()).get(&key).cloned().unwrap_or(NodeAddr::new(key));
        let r = tokio::time::timeout(DIAL, self.transport.dial(&addr, ALPN)).await;
        match r {
            Ok(Ok(c)) => self.take(c),
            _ => {
                self.peers.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(&key);
            }
        }
    }

    /// A connection on `ALPN`, dialed or accepted: refused unless its key
    /// carries a node ours may reach; then read until it closes.
    pub fn take(self: &Arc<Self>, conn: Conn) {
        let key = conn.key();
        if !rules::peers(&self.view().nets, &self.me, &key) {
            conn.close("403 not on a network with this node");
            return;
        }
        let link = Arc::new(Link { conn: conn.clone(), stream: tokio::sync::Mutex::new(None) });
        let pending = {
            let mut p = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            p.links.entry(key).or_default().push(link.clone());
            p.pending.remove(&key).unwrap_or_default()
        };
        for f in pending {
            self.write(link.clone(), f);
        }
        let me = self.clone();
        let c = conn.clone();
        tokio::spawn(async move {
            while let Ok(d) = c.recv_datagram().await {
                me.heard(&key, d);
            }
        });
        let me = self.clone();
        let c = conn.clone();
        tokio::spawn(async move {
            while let Ok(mut s) = c.accept().await {
                let me = me.clone();
                tokio::spawn(async move {
                    let mut len = [0u8; 2];
                    while s.recv.read_exact(&mut len).await.is_ok() {
                        let n = u16::from_be_bytes(len) as usize;
                        if n > 8 + packet::MTU {
                            return;
                        }
                        let mut buf = vec![0u8; n];
                        if s.recv.read_exact(&mut buf).await.is_err() {
                            return;
                        }
                        me.heard(&key, buf.into());
                    }
                });
            }
        });
        let me = self.clone();
        tokio::spawn(async move {
            conn.closed().await;
            let mut p = me.peers.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(l) = p.links.get_mut(&key) {
                l.retain(|x| !Arc::ptr_eq(x, &link));
                if l.is_empty() {
                    p.links.remove(&key);
                }
            }
        });
    }

    fn heard(&self, from: &NodeKey, f: Bytes) {
        if f.len() < 8 + 20 || f.len() > 8 + packet::MTU {
            return self.refuse();
        }
        let tag: Tag = f[..8].try_into().expect("8 bytes");
        let p = f.slice(8..);
        let v = self.view();
        let Some(&ni) = v.by_tag.get(&tag) else { return self.refuse() };
        let n = &v.nets[ni];
        let Some((src, dst)) = packet::addrs(&p) else { return self.refuse() };
        let Some((_, b)) = rules::admit(n, from, src, dst) else { return self.refuse() };
        if n.nodes[b].carrier != self.me {
            return self.refuse();
        }
        self.deliver(&tag, &n.nodes[b].key(), p);
    }

    /// Takes every connection a transport of its own accepts (a node with
    /// no other protocol on its transport); others hand theirs to `take`.
    pub async fn serve(self: Arc<Self>) {
        while let Some(c) = self.transport.accept().await {
            if c.alpn() == ALPN {
                self.take(c);
            } else {
                c.close("no such protocol");
            }
        }
    }

    /// Closes every connection: the node is leaving.
    pub fn shutdown(&self) {
        let all: Vec<Arc<Link>> = self.peers.lock().unwrap_or_else(|e| e.into_inner()).links.drain().flat_map(|(_, l)| l).collect();
        for l in all {
            l.conn.close("leaving");
        }
    }

    pub fn connected(&self, key: &NodeKey) -> bool {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).links.contains_key(key)
    }
}

/// The transport's trust for a node that is only on networks: what the
/// router knows, and nothing else. Made before the transport, told the
/// router once it exists.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_only_peer_takes_no_other_protocol() {
        let p = Peer { kind: Kind::Device, name: "x".into(), owner: NET_ONLY.into() };
        for alpn in [&b"commonty/storage/1"[..], b"commonty/feed/1", b"commonty/convert/1", b""] {
            assert!(only_network(&p, alpn));
        }
        assert!(!only_network(&p, ALPN));
        let device = Peer { kind: Kind::Device, name: "x".into(), owner: String::new() };
        assert!(!only_network(&device, b"commonty/storage/1"));
    }
}

#[derive(Default)]
pub struct NetTrust(std::sync::OnceLock<std::sync::Weak<Router>>);

impl NetTrust {
    pub fn new() -> Arc<NetTrust> {
        Arc::new(NetTrust::default())
    }

    pub fn set(&self, r: &Arc<Router>) {
        let _ = self.0.set(Arc::downgrade(r));
    }
}

impl commonty_transport::Trust for NetTrust {
    fn check<'a>(&'a self, key: &'a NodeKey) -> futures_util::future::BoxFuture<'a, Option<Peer>> {
        let p = self.0.get().and_then(|w| w.upgrade()).and_then(|r| r.knows(key));
        Box::pin(async move { p })
    }
}

/// Keeps the router's networks those the keeper's records make, at once on
/// every change; never returns.
pub async fn follow_records(keeper: Arc<crate::kept::Keeper>, router: Arc<Router>) {
    let mut seen = u64::MAX;
    let mut since = 0u32;
    loop {
        let now_changes = keeper.changes.load(std::sync::atomic::Ordering::SeqCst);
        if now_changes != seen || since >= 600 {
            seen = now_changes;
            since = 0;
            let (k, r) = (keeper.clone(), router.clone());
            let _ = tokio::task::spawn_blocking(move || {
                let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                r.set(k.networks(t));
            })
            .await;
        }
        since += 1;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A key the box trusts already, or one the router's networks carry.
pub struct Either {
    pub first: Arc<dyn commonty_transport::Trust>,
    pub net: Arc<NetTrust>,
}

impl commonty_transport::Trust for Either {
    fn check<'a>(&'a self, key: &'a NodeKey) -> futures_util::future::BoxFuture<'a, Option<Peer>> {
        Box::pin(async move {
            if let Some(p) = self.first.check(key).await {
                return Some(p);
            }
            self.net.check(key).await
        })
    }
}
