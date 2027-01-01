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
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, Semaphore, OwnedSemaphorePermit};

pub const ALPN: &[u8] = commonty_transport::NETWORKS;

/// The `owner` of a peer let in only because a network carries it: a node
/// that serves other protocols takes nothing else from it (`only_network`).
pub const NET_ONLY: &str = "commonty/net only";

/// Whether a connection must be refused: a peer let in only for the
/// networks, on any protocol but theirs and an owner's way out, which asks
/// for itself whose key it is (a device that is locked goes on using it).
pub fn only_network(peer: &Peer, alpn: &[u8]) -> bool {
    peer.owner == NET_ONLY && alpn != ALPN && alpn != crate::out::link::ALPN
}

// packets on their way to all peers, at most
const QUEUE: usize = 2048;
// packets waiting for one local node
const PORT: usize = 512;
// and to one peer: a connection of our own stack sends its whole window
// (userspace, WINDOW) at once, and what finds no room here is lost
const LINK: usize = 256;
// packets held for a peer while it is dialed
const PENDING: usize = 64;
const DIAL: Duration = Duration::from_secs(15);
const CONNECTIONS: usize = 32;
const PER_PEER: usize = 2;
const READERS: usize = 64;
const READERS_PER_CONNECTION: usize = 2;
const LOCAL_PORTS: usize = 64;
// questions for names asked elsewhere at once: past that one is lost, and asked again
const ASKED: usize = 64;
const FRAME_TIME: Duration = Duration::from_secs(30);

/// a node with no port here is asked to wake at most once in this long
pub const WAKE_EVERY: Duration = Duration::from_secs(5);

/// Called with a local node's `name.owner` when a packet for it arrives
/// and no port is attached for it (an asleep game server: games.md, Where
/// they run). Called on the packet's path: it must not block.
pub type Wake = Arc<dyn Fn(&str) + Send + Sync>;

/// Asks another server a question for a name that is not ours; None: nobody
/// answered. Not cut short here, so it gives up by itself.
pub type Elsewhere = Arc<dyn Fn(Bytes) -> Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send>> + Send + Sync>;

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

struct Queued {
    bytes: Bytes,
    // One maximum-MTU frame reserved across dialing, queueing and writing.
    _permit: OwnedSemaphorePermit,
}
struct Link {
    conn: Conn,
    out: mpsc::Sender<Queued>,
    _permit: OwnedSemaphorePermit,
}

#[derive(Default)]
struct Peers {
    links: HashMap<NodeKey, Vec<Arc<Link>>>,
    pending: HashMap<NodeKey, Vec<Queued>>,
}

pub struct Router {
    me: NodeKey,
    transport: Arc<dyn Transport>,
    view: RwLock<Arc<View>>,
    locals: Mutex<HashMap<(Tag, String), mpsc::Sender<Bytes>>>,
    peers: Mutex<Peers>,
    hints: RwLock<HashMap<NodeKey, NodeAddr>>,
    stopped: std::sync::atomic::AtomicBool,
    packets: Arc<Semaphore>,
    connections: Arc<Semaphore>,
    dials: Arc<Semaphore>,
    readers: Arc<Semaphore>,
    wake: RwLock<Option<Wake>>,
    woken: Mutex<HashMap<String, std::time::Instant>>,
    elsewhere: RwLock<Option<Elsewhere>>,
    asked: Arc<Semaphore>,
    /// packets refused (by rule, by address or as unknown), for tests and logs
    pub refused: std::sync::atomic::AtomicU64,
    /// connections closed because their key carries no node ours may reach
    /// (as the records held say), for tests and logs
    pub not_on_network: std::sync::atomic::AtomicU64,
    // when that was last said in the log
    said_not_on_network: Mutex<Option<std::time::Instant>>,
}

/// a connection closed as on no network is said in the log at most this often
const SAY_EVERY: Duration = Duration::from_secs(10);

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
            stopped: Default::default(),
            packets: Arc::new(Semaphore::new(QUEUE)),
            connections: Arc::new(Semaphore::new(CONNECTIONS)),
            dials: Arc::new(Semaphore::new(CONNECTIONS)),
            readers: Arc::new(Semaphore::new(READERS)),
            wake: RwLock::new(None),
            woken: Mutex::new(HashMap::new()),
            elsewhere: RwLock::new(None),
            asked: Arc::new(Semaphore::new(ASKED)),
            refused: Default::default(),
            not_on_network: Default::default(),
            said_not_on_network: Mutex::new(None),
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
            p.pending.retain(|k, _| rules::peers(&v.nets, &self.me, k));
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
    /// only while it carries a node one of ours may reach, or is the own key of
    /// a device whose network key does (packets come from that one alone).
    pub fn knows(&self, key: &NodeKey) -> Option<Peer> {
        let v = self.view();
        (rules::peers(&v.nets, &self.me, key) || rules::device_peers(&v.nets, &self.me, key)).then(|| Peer { kind: Kind::Device, name: key.hex()[..16].to_string(), owner: NET_ONLY.to_string() })
    }

    /// Whether a key is the own key of a device that may reach a node here,
    /// never a network key: who may ask what is not a packet
    pub fn device(&self, key: &NodeKey) -> bool {
        rules::device_peers(&self.view().nets, &self.me, key)
    }

    /// The port of a node this key carries, replacing any it had.
    pub fn attach(&self, net: &NetId, node: &str) -> Option<Port> {
        let v = self.view();
        let n = &v.nets[*v.by_tag.get(&net.tag())?];
        n.nodes.iter().find(|x| x.key() == node && x.carrier == self.me)?;
        let mut locals = self.locals.lock().unwrap_or_else(|e| e.into_inner());
        let key = (net.tag(), node.to_string());
        if locals.len() >= LOCAL_PORTS && !locals.contains_key(&key) { return None; }
        let (tx, rx) = mpsc::channel(PORT);
        locals.insert(key, tx);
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

    /// Where the system asks this node's name server for every name: who
    /// knows those that are neither under `.internal` nor a private address's. Without it they are refused.
    pub fn set_elsewhere(&self, to: Elsewhere) {
        *self.elsewhere.write().unwrap_or_else(|e| e.into_inner()) = Some(to);
    }

    // whether `q`, from the local node `node` at `from`, is another server's
    // to answer; the answer comes from `dst`, where it was asked
    fn asks_elsewhere(self: &Arc<Self>, tag: Tag, node: &str, q: &[u8], (dst, from): (IpAddr, (IpAddr, u16))) -> bool {
        if !dns::is_elsewhere(q) {
            return false;
        }
        let Some(to) = self.elsewhere.read().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
        let Ok(permit) = self.asked.clone().try_acquire_owned() else {
            self.refuse();
            return true;
        };
        let (me, node, q) = (self.clone(), node.to_string(), Bytes::copy_from_slice(q));
        tokio::spawn(async move {
            let _permit = permit;
            let a = to(q.clone()).await;
            // the networks as they are now, all of them
            let v = me.view();
            let own = |a: IpAddr| v.nets.iter().any(|n| n.id.contains(a) && (a.is_ipv6() || n.nodes.iter().any(|x| x.v4.is_some())));
            if let Some(r) = dns::from_elsewhere(&q, a, &own).and_then(|a| packet::make_udp(dst, 53, from.0, from.1, &a)) {
                me.deliver(&tag, &node, r.into());
            }
        });
        true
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

    // counted, and said in the log at most once in SAY_EVERY with the count
    // (no key or address: a node's peers are its own business)
    fn closed_not_on_network(&self) {
        let n = self.not_on_network.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let mut said = self.said_not_on_network.lock().unwrap_or_else(|e| e.into_inner());
        if said.is_none_or(|t| t.elapsed() >= SAY_EVERY) {
            *said = Some(std::time::Instant::now());
            eprintln!("network: closed a connection from a key on no network with this node, as the records held say ({n} so far)");
        }
    }

    /// A packet a local node sent: answered here (its network's DNS),
    /// delivered to another local node, or sent to the destination's carrier.
    pub fn send(self: &Arc<Self>, net: &NetId, node: &str, p: Bytes) {
        if self.stopped.load(std::sync::atomic::Ordering::Acquire) || p.len() > packet::MTU { return self.refuse(); }
        let tag = net.tag();
        let v = self.view();
        let Some(&ni) = v.by_tag.get(&tag) else { return self.refuse() };
        let n = &v.nets[ni];
        let Some(a) = n.nodes.iter().position(|x| x.key() == node && x.carrier == self.me) else { return self.refuse() };
        let Some((src, dst)) = packet::addrs(&p) else { return self.refuse() };
        if dst == IpAddr::V6(n.id.dns6()) || dst == IpAddr::V4(n.id.dns4()) {
            if n.nodes[a].has(src) {
                if let Some((sport, 53, q)) = packet::udp(&p) {
                    if self.asks_elsewhere(tag, node, q, (dst, (src, sport))) {
                        return;
                    }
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
        if f.len() > 8 + packet::MTU { return self.refuse(); }
        let Ok(permit) = self.packets.clone().try_acquire_owned() else { return self.refuse(); };
        let f = Queued { bytes: f, _permit: permit };
        let link = {
            let mut p = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            if self.stopped.load(std::sync::atomic::Ordering::Acquire) { return self.refuse(); }
            match p.links.get(&key).and_then(|l| l.last()).cloned() {
                Some(l) => l,
                None => {
                    if p.pending.len() >= CONNECTIONS && !p.pending.contains_key(&key) { return self.refuse(); }
                    let q = p.pending.entry(key).or_default();
                    let first = q.is_empty();
                    if q.len() < PENDING { q.push(f); } else { self.refuse(); }
                    if first {
                        let Ok(permit) = self.dials.clone().try_acquire_owned() else {
                            p.pending.remove(&key);
                            return self.refuse();
                        };
                        let me = self.clone();
                        tokio::spawn(async move { let _permit = permit; me.dial(key).await });
                    }
                    return;
                }
            }
        };
        self.write(link, f);
    }

    fn write(self: &Arc<Self>, link: Arc<Link>, frame: Queued) {
        // Enqueue synchronously before any spawn/await, preserving stream FIFO.
        // IP is lossy: excess packets are refused, never retained in new tasks.
        if link.out.try_send(frame).is_err() { self.refuse(); }
    }

    async fn writer(conn: Conn, mut queue: mpsc::Receiver<Queued>) {
        let mut stream: Option<SendHalf> = None;
        loop {
            let packet = tokio::select! {
                _ = conn.closed() => break,
                packet = queue.recv() => match packet { Some(p) => p, None => break },
            };
            if conn.max_datagram().is_some_and(|m| packet.bytes.len() <= m)
                && conn.send_datagram(packet.bytes.clone()).is_ok() { continue; }
            let write = async {
                if stream.is_none() { stream = Some(conn.open().await.map_err(std::io::Error::other)?.send); }
                let send = stream.as_mut().expect("opened");
                send.write_all(&(packet.bytes.len() as u16).to_be_bytes()).await?;
                send.write_all(&packet.bytes).await
            };
            let result = tokio::select! {
                _ = conn.closed() => break,
                result = tokio::time::timeout(FRAME_TIME, write) => result,
            };
            if !matches!(result, Ok(Ok(()))) { conn.close("network stream stalled"); break; }
        }
        // Dropping the queue returns all reservations, including on cancellation.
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
        if self.stopped.load(std::sync::atomic::Ordering::Acquire) {
            self.peers.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(&key);
            conn.close("leaving");
            return;
        }
        if !rules::peers(&self.view().nets, &self.me, &key) {
            self.peers.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(&key);
            conn.close("403 not on a network with this node");
            self.closed_not_on_network();
            return;
        }
        let Ok(connection_permit) = self.connections.clone().try_acquire_owned() else {
            self.peers.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(&key);
            conn.close("network connection budget exhausted"); self.refuse(); return;
        };
        let (out, queue) = mpsc::channel(LINK);
        let link = Arc::new(Link { conn: conn.clone(), out, _permit: connection_permit });
        {
            let mut p = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            if self.stopped.load(std::sync::atomic::Ordering::Acquire) { conn.close("leaving"); return; }
            if p.links.get(&key).is_some_and(|links| links.len() >= PER_PEER) {
                p.pending.remove(&key);
                conn.close("network peer connection budget exhausted"); self.refuse(); return;
            }
            // Drain pre-dial packets before making the link visible to senders.
            for frame in p.pending.remove(&key).unwrap_or_default() { self.write(link.clone(), frame); }
            p.links.entry(key).or_default().push(link.clone());
        }
        tokio::spawn(Self::writer(conn.clone(), queue));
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
            let per_connection = Arc::new(Semaphore::new(READERS_PER_CONNECTION));
            let mut tasks = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    incoming = c.accept() => {
                        let Ok(mut stream) = incoming else { break; };
                        let Ok(local) = per_connection.clone().try_acquire_owned() else { me.refuse(); continue; };
                        let Ok(global) = me.readers.clone().try_acquire_owned() else { me.refuse(); continue; };
                        let me = me.clone();
                        tasks.spawn(async move {
                            let (_local, _global) = (local, global);
                            loop {
                                let read = async {
                                    let mut len = [0u8; 2]; stream.recv.read_exact(&mut len).await?;
                                    let n = u16::from_be_bytes(len) as usize;
                                    if n > 8 + packet::MTU { return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,"network packet exceeds MTU")); }
                                    let mut packet = vec![0; n]; stream.recv.read_exact(&mut packet).await?;
                                    Ok::<_,std::io::Error>(packet)
                                };
                                let Ok(Ok(packet)) = tokio::time::timeout(FRAME_TIME,read).await else { break; };
                                me.heard(&key, packet.into());
                            }
                        });
                    }
                    _ = c.closed() => break,
                    _ = tasks.join_next(), if !tasks.is_empty() => {}
                }
            }
            tasks.abort_all();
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
        self.stopped.store(true, std::sync::atomic::Ordering::Release);
        let all: Vec<Arc<Link>> = {
            let mut peers = self.peers.lock().unwrap_or_else(|e| e.into_inner());
            peers.pending.clear();
            peers.links.drain().flat_map(|(_, l)| l).collect()
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    async fn connected_pair() -> (Arc<Router>, Arc<Router>, Conn, Conn) {
        use crate::rules::{Entry, Kind, Role};
        let hub = commonty_transport::mem::Hub::new();
        let mut routers = Vec::new();
        for k in 1..=2 {
            let trust = NetTrust::new();
            let t = hub.node(NodeKey([k;32]), trust.clone(), vec![ALPN.to_vec()]);
            let r = Router::new(t);
            trust.set(&r);
            routers.push(r);
        }
        let net = Network::new(NetId::of("member", &[10;32]), Kind::Member, "alice", (1..=2).map(|k| Entry {
            name: format!("node{k}"), owner: "alice".into(), carrier: NodeKey([k;32]), device: None, role: Role::Full, hosted: false,
        }).collect());
        for r in &routers { r.set(vec![net.clone()]); }
        let conn = routers[0].transport.dial(&NodeAddr::new(routers[1].key()), ALPN).await.unwrap();
        let remote = routers[1].transport.accept().await.unwrap();
        (routers.remove(0), routers.remove(0), conn, remote)
    }

    async fn until(mut condition: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !condition() { tokio::task::yield_now().await; }
        }).await.expect("bounded work completes");
    }

    #[tokio::test]
    async fn a_whole_window_sent_at_once_finds_room() {
        let (router, _peer, conn, remote) = connected_pair().await;
        let key = remote.key();
        router.take(conn);
        let peer = if key == router.key() { NodeKey([2; 32]) } else { key };
        // no yielding: nothing is written meanwhile
        for _ in 0..crate::userspace::WINDOW.div_ceil(packet::MTU - 60) {
            router.to_peer(peer, vec![0; packet::MTU + 8].into());
        }
        assert_eq!(router.refused.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    // a system that asks one server for every name (Android's VPN)
    #[tokio::test]
    async fn names_that_are_not_ours_are_asked_elsewhere_and_ours_never() {
        let (router, _peer, _conn, _remote) = connected_pair().await;
        let net = NetId::of("member", &[10; 32]);
        let me = router.view().nets[0].nodes.iter().find(|n| n.carrier == router.key()).unwrap().clone();
        let mut port = router.attach(&net, &me.key()).unwrap();
        let ask = |name: &str, nth: u8| {
            let mut q = vec![7, nth, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
            for l in name.split('.') {
                q.push(l.len() as u8);
                q.extend(l.as_bytes());
            }
            q.extend([0, 0, 1, 0, 1]);
            router.send(&net, &me.key(), packet::make_udp(me.v6.into(), 4000 + nth as u16, net.dns6().into(), 53, &q).unwrap().into());
        };
        let mut said = async || {
            let p = tokio::time::timeout(Duration::from_secs(5), port.rx.recv()).await.unwrap().unwrap();
            assert_eq!(packet::addrs(&p), Some((net.dns6().into(), me.v6.into())));
            let (53, to, a) = packet::udp(&p).unwrap() else { panic!("not from the name server") };
            assert_eq!((a[0], to), (7, 4000 + a[1] as u16));
            (a[1], a[3] & 15, a.len())
        };
        // nobody was named: refused, as wherever the system asks us for ours alone
        ask("site.test", 1);
        assert_eq!(said().await.1, 5);

        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        router.set_elsewhere(Arc::new(move |q| {
            h.lock().unwrap().push(q[1]);
            Box::pin(async move {
                // longer than a packet of the network's, and one without an answer
                (q[1] != 3).then(|| [&[0, 0, 0x81, 0x80][..], &q[4..], &[0; 3000]].concat())
            })
        }));
        ask("site.test", 2);
        assert!(matches!(said().await, (2, 0, 3000..)));
        ask("site.test", 3);
        assert_eq!(said().await.1, 2, "failed, which is said at once");
        for (name, nth, code) in [("node1.internal", 4, 0), ("nobody.internal", 5, 3), ("internal", 6, 3)] {
            ask(name, nth);
            let (n, c, _) = said().await;
            assert_eq!((n, c), (nth, code), "{name}");
        }
        assert_eq!(*heard.lock().unwrap(), [2, 3]);
        until(|| router.asked.available_permits() == ASKED).await;
    }

    #[tokio::test]
    async fn a_strangers_name_leads_to_no_node_of_ours() {
        let (router, _peer, _conn, _remote) = connected_pair().await;
        let net = router.view().nets[0].clone();
        let me = net.nodes.iter().find(|n| n.carrier == router.key()).unwrap().clone();
        let other = net.nodes.iter().find(|n| n.carrier != router.key()).unwrap().v6;
        let mut port = router.attach(&net.id, &me.key()).unwrap();
        for (a, code) in [("2606:2800::14".parse().unwrap(), 0), (other, 5)] {
            router.set_elsewhere(Arc::new(move |q| {
                let a = [&[0, 0, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0][..], &q[12..], &[0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 1, 0, 16], &a.octets()].concat();
                Box::pin(async move { Some(a) })
            }));
            let q = [&[7, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0][..], b"\x04shop\x04test\0\0\x1c\0\x01"].concat();
            router.send(&net.id, &me.key(), packet::make_udp(me.v6.into(), 4000, net.id.dns6().into(), 53, &q).unwrap().into());
            let p = tokio::time::timeout(Duration::from_secs(5), port.rx.recv()).await.unwrap().unwrap();
            assert_eq!(packet::udp(&p).unwrap().2[3] & 15, code, "{a}");
        }
    }

    #[tokio::test]
    async fn questions_nobody_answers_are_only_so_many() {
        let (router, _peer, _conn, _remote) = connected_pair().await;
        router.set_elsewhere(Arc::new(|_| Box::pin(std::future::pending())));
        let q = [&[7, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0][..], b"\x04test\0\0\x01\0\x01"].concat();
        let at = IpAddr::from([100, 64, 0, 1]);
        for _ in 0..ASKED + 10 {
            assert!(router.asks_elsewhere([0; 8], "node1.alice", &q, (at, (at, 1))));
        }
        assert_eq!(router.asked.available_permits(), 0);
        assert_eq!(router.refused.load(std::sync::atomic::Ordering::Relaxed), 10);
    }

    #[tokio::test]
    async fn stream_writer_is_fifo_and_queue_reservations_are_bounded() {
        let (router, _peer, conn, remote) = connected_pair().await;
        router.take(conn);
        let key = remote.key();
        assert_eq!(key, router.key());
        let peer_key = NodeKey([2;32]);
        // No yielding: the real writer cannot consume anything yet. Excess
        // packets must be rejected synchronously, without creating tasks.
        for i in 0..LINK + 100 {
            let mut f = vec![0; packet::MTU + 8];
            f[..8].copy_from_slice(&(i as u64).to_be_bytes());
            router.to_peer(peer_key, f.into());
        }
        assert_eq!(router.packets.available_permits(), QUEUE - LINK);
        assert_eq!(router.refused.load(std::sync::atomic::Ordering::Relaxed), 100);
        let mut incoming = remote.accept().await.unwrap();
        for i in 0..LINK {
            let n = incoming.recv.read_u16().await.unwrap() as usize;
            let mut data = vec![0; n];
            incoming.recv.read_exact(&mut data).await.unwrap();
            assert_eq!(u64::from_be_bytes(data[..8].try_into().unwrap()), i as u64);
        }
        until(|| router.packets.available_permits() == QUEUE).await;
        // Queue a fresh batch and cancel before the writer can consume it.
        for _ in 0..LINK { router.to_peer(peer_key, vec![0; packet::MTU + 8].into()); }
        assert_eq!(router.packets.available_permits(), QUEUE - LINK);
        router.shutdown();
        until(|| router.packets.available_permits() == QUEUE && router.connections.available_permits() == CONNECTIONS).await;
    }

    // A connection from a key the records held put on no network with this
    // node is closed, and counted: the network-vm failure of 2026-12-22 was
    // such closes, silent, from a box that had dropped a chain
    #[tokio::test]
    async fn a_connection_from_a_key_on_no_network_is_closed_and_counted() {
        let (router, _peer, conn, remote) = connected_pair().await;
        router.set(vec![]);
        router.take(conn);
        tokio::time::timeout(Duration::from_secs(5), remote.closed()).await.unwrap();
        assert_eq!(router.not_on_network.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert!(!router.connected(&NodeKey([2; 32])));
        router.shutdown();
    }

    #[tokio::test]
    async fn rejected_dial_releases_pending_packet_reservations() {
        let (router, peer, conn, _remote) = connected_pair().await;
        let _full = router.connections.clone().try_acquire_many_owned(CONNECTIONS as u32).unwrap();
        router.to_peer(peer.key(), vec![0; 100].into());
        assert_eq!(router.packets.available_permits(), QUEUE - 1);
        assert_eq!(router.dials.available_permits(), CONNECTIONS - 1);
        router.take(conn);
        assert_eq!(router.packets.available_permits(), QUEUE);
        assert!(router.peers.lock().unwrap().pending.is_empty());
        assert_eq!(router.dials.available_permits(), CONNECTIONS - 1, "a rejected connection cannot release an unfinished dial task's admission");
        router.shutdown();
    }

    #[tokio::test]
    async fn repeated_peer_connections_cannot_multiply_connection_tasks() {
        let (router, peer, conn, first_remote) = connected_pair().await;
        router.take(conn);
        let mut held = vec![first_remote];
        for _ in 1..PER_PEER {
            let local = router.transport.dial(&NodeAddr::new(peer.key()), ALPN).await.unwrap();
            held.push(peer.transport.accept().await.unwrap());
            router.take(local);
        }
        assert_eq!(router.connections.available_permits(), CONNECTIONS - PER_PEER);
        let extra = router.transport.dial(&NodeAddr::new(peer.key()), ALPN).await.unwrap();
        let extra_remote = peer.transport.accept().await.unwrap();
        router.take(extra);
        tokio::time::timeout(Duration::from_secs(5), extra_remote.closed()).await.unwrap();
        assert_eq!(router.connections.available_permits(), CONNECTIONS - PER_PEER);
        assert_eq!(router.refused.load(std::sync::atomic::Ordering::Relaxed), 1);
        router.shutdown();
        until(|| router.connections.available_permits() == CONNECTIONS).await;
    }

    #[tokio::test]
    async fn unfinished_stream_readers_are_limited_and_cancel_with_connection() {
        let (router, _peer, conn, remote) = connected_pair().await;
        router.take(conn);
        let mut held = Vec::new();
        for _ in 0..READERS_PER_CONNECTION + 1 {
            let mut stream = remote.open().await.unwrap();
            stream.send.write_all(&[0]).await.unwrap();
            held.push(stream);
        }
        until(|| router.refused.load(std::sync::atomic::Ordering::Relaxed) == 1).await;
        assert_eq!(router.readers.available_permits(), READERS - READERS_PER_CONNECTION);
        remote.close("test cancellation");
        until(|| router.readers.available_permits() == READERS && router.connections.available_permits() == CONNECTIONS).await;
        drop(held);
    }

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
