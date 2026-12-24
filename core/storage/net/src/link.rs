// Storage over the transport (docs/design/transport.md): a box answers
// signed frames on iroh connections, one frame per stream, and callers reach
// it there before the Noise route and the Cloudflare relay. A connection
// only moves bytes: every request is still signed by its sender and every
// answer by the box, as on every other route.

use crate::server::PieceServer;
use crate::wire::{Key, MOST_FRAME};
use commonty_transport::{Conn, Kind, NodeAddr, NodeKey, Peer, Roster, Transport, Trust};
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/storage/1";

// the UDP port a box's transport listens on, the only one it may name
pub const PORT: u16 = 7481;

// a request or an answer, with its signature and header
const MOST: usize = MOST_FRAME + 4096;

const EXCHANGE: Duration = Duration::from_secs(180);

// a box that does not answer on the transport by then is tried on the next
// route
const DIAL: Duration = Duration::from_secs(10);

// A box whose packets are dropped (a cable out, no power) closes nothing and
// refuses nothing: a request to it would wait out every timeout, and then
// those of the other routes. The connection carries a keep-alive every 5 s,
// so one that has brought nothing for SILENT_LOOKS looks is silent. Looks are
// counted, not time: a device that was asleep has not looked (the change
// feed judges its box the same way, core/feed follow.rs)
const LOOK: Duration = Duration::from_millis(500);
const SILENT_LOOKS: u32 = 13;
// A box found silent is not asked for this long at most: requests fail at
// once while a dial every PROBE looks for it. After that it is asked as any
// other, so a network that only stops this way of reaching it is not without
// the box for longer
const LEFT_ALONE: Duration = Duration::from_secs(120);
const PROBE: Duration = Duration::from_secs(5);

/// The box went silent: it is not to be asked by another route either
#[derive(Debug)]
pub struct Silent;

impl std::fmt::Display for Silent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the box went silent")
    }
}

impl std::error::Error for Silent {}

fn silent() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, Silent)
}

/// Whether `e` says the box is silent
pub fn is_silent(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|e| e.is::<Silent>())
}

// returns once the box has not been heard for SILENT_LOOKS looks
async fn silence(conn: &Conn) {
    let Some(mut heard) = conn.heard() else { return std::future::pending().await };
    let mut still = 0;
    while still < SILENT_LOOKS {
        tokio::time::sleep(LOOK).await;
        match conn.heard() {
            Some(now) if now != heard => (heard, still) = (now, 0),
            _ => still += 1,
        }
    }
}

// Who a box lets connect: the boxes of the fleet (by the signed boxes list
// or its settings), the Worker's checkers, and the devices of owners it
// serves (their accounts on the box list them). Anyone else is refused
// before a frame arrives; a new device joins through the relay.
pub struct BoxTrust {
    pub boxes: Arc<Roster>,
    // the box's piece servers, one a disk: a device of an owner any serves
    pub servers: Vec<Arc<PieceServer>>,
}

impl Trust for BoxTrust {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        Box::pin(async move {
            if let Some(p) = self.boxes.get(key) {
                return Some(p);
            }
            static TRUST: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
            let permit = TRUST.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(8))).clone().try_acquire_owned().ok()?;
            let (servers, k) = (self.servers.clone(), key.0);
            // the accounts are read from the box's disks
            let kind = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                servers.iter().find_map(|s| s.knows(&k))
            })
                .await
                .ok()
                .flatten()?;
            Some(Peer {
                kind,
                name: hex::encode(&key.0[..8]),
                owner: String::new(),
            })
        })
    }
}

// The fleet's boxes as a device or a box trusts them: their network keys,
// as the boxes list or the settings name them
pub fn roster_of(boxes: &[(String, Key)]) -> HashMap<NodeKey, Peer> {
    boxes
        .iter()
        .map(|(name, key)| {
            (
                NodeKey(*key),
                Peer {
                    kind: Kind::Box,
                    name: name.clone(),
                    owner: String::new(),
                },
            )
        })
        .collect()
}

// grown as the frame comes: a buffer of the largest frame for every stream
// held 30 MB for a request of a few bytes
async fn read_frame(recv: &mut commonty_transport::RecvHalf) -> io::Result<Vec<u8>> {
    let mut frame = Vec::new();
    let n = (&mut *recv).take(MOST as u64 + 1).read_to_end(&mut frame).await?;
    if n > MOST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    Ok(frame)
}

// Answers every stream of every connection the transport accepts
pub async fn serve(transport: Arc<dyn Transport>, server: Arc<dyn crate::disks::Handle>) {
    serve_with(transport, server, None, None).await
}

// The same, and other boxes' word on this box's relay (relay_check), when
// it offers one: from boxes only
pub async fn serve_with(
    transport: Arc<dyn Transport>,
    server: Arc<dyn crate::disks::Handle>,
    role: Option<Arc<crate::relay_check::RelayRole>>,
    feed: Option<Arc<commonty_feed::Hub>>,
) {
    serve_all(transport, server, role, feed, None, None, None, None, None, Vec::new()).await
}

// What answers another protocol on a connection (convert.rs: a device's
// order to convert a video)
pub type Other = Arc<dyn Fn(Conn) -> BoxFuture<'static, ()> + Send + Sync>;

// The same, and converting for owners' devices when the box offers it
#[allow(clippy::too_many_arguments)]
pub async fn serve_all(
    transport: Arc<dyn Transport>,
    server: Arc<dyn crate::disks::Handle>,
    role: Option<Arc<crate::relay_check::RelayRole>>,
    feed: Option<Arc<commonty_feed::Hub>>,
    convert: Option<Other>,
    network: Option<Arc<commonty_network::Router>>,
    compute_now: Option<Other>,
    game: Option<Other>,
    observer: Option<Arc<crate::observe::Observer>>,
    // other protocols, each answered by its own (copies: replica.rs, front.rs)
    extra: Vec<(&'static [u8], Other)>,
) {
    serve_all_budget(transport, server, role, feed, convert, network, compute_now, game, observer, extra, crate::resource::network().clone()).await
}

#[allow(clippy::too_many_arguments)]
async fn serve_all_budget(
    transport: Arc<dyn Transport>,
    server: Arc<dyn crate::disks::Handle>,
    role: Option<Arc<crate::relay_check::RelayRole>>,
    feed: Option<Arc<commonty_feed::Hub>>,
    convert: Option<Other>,
    network: Option<Arc<commonty_network::Router>>,
    compute_now: Option<Other>,
    game: Option<Other>,
    observer: Option<Arc<crate::observe::Observer>>,
    extra: Vec<(&'static [u8], Other)>,
    budget: crate::resource::Budget,
) {
    while let Some(conn) = transport.accept().await {
        // a key let in only because a private network carries it takes that
        // protocol alone: never storage, the feed or converting
        if commonty_network::only_network(conn.peer(), conn.alpn()) {
            conn.close("only the private networks for this key");
            continue;
        }
        // the private networks' packets (docs/design/compute.md, Networking):
        // the router refuses a key its networks do not carry
        if conn.alpn() == commonty_network::ALPN {
            match &network {
                Some(r) => r.take(conn),
                None => conn.close("no private networks here"),
            }
            continue;
        }
        if conn.alpn() == commonty_movies_convert::order::ALPN {
            match &convert {
                Some(c) => {
                    tokio::spawn(c(conn));
                }
                None => conn.close("no converting here"),
            }
            continue;
        }
        // what an owner's computer on this box is doing now
        if conn.alpn() == crate::compute_now::ALPN {
            match &compute_now {
                Some(c) => {
                    tokio::spawn(c(conn));
                }
                None => conn.close("no computers here"),
            }
            continue;
        }
        // a game server's runner, for the devices on its network
        if conn.alpn() == crate::game::ALPN {
            match &game {
                Some(c) => {
                    tokio::spawn(c(conn));
                }
                None => conn.close("no game servers here"),
            }
            continue;
        }
        // the live change feed: devices that follow, and other boxes
        if conn.alpn() == commonty_feed::ALPN {
            match &feed {
                Some(hub) => {
                    tokio::spawn(hub.clone().handle(conn));
                }
                None => conn.close("no feed here"),
            }
            continue;
        }
        if let Some((_, answer)) = extra.iter().find(|(a, _)| *a == conn.alpn()) {
            tokio::spawn(answer(conn));
            continue;
        }
        if conn.alpn() == crate::relay_check::CHECK_ALPN && conn.peer().kind == Kind::Box {
            if let Some(r) = &role {
                tokio::spawn(crate::relay_check::answer(conn, r.clone()));
                continue;
            }
        }
        if conn.alpn() != ALPN {
            conn.close("no such protocol");
            continue;
        }
        let Ok(connection_permit) = budget.connections.clone().try_acquire_owned() else {
            conn.close("storage connection budget exhausted");
            continue;
        };
        let server = server.clone();
        let observer = observer.clone().filter(|_| conn.peer().kind == Kind::Box);
        let budget = budget.clone();
        tokio::spawn(async move {
            let _connection_permit = connection_permit;
            let per_connection = Arc::new(tokio::sync::Semaphore::new(crate::resource::PER_CONNECTION));
            let mut tasks = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    stream = conn.accept() => {
                        let Ok(mut s) = stream else { break; };
                        let Ok(local) = per_connection.clone().try_acquire_owned() else { continue; };
                        let server = server.clone();
                        // where another box's requests come from, for homes: only a
                        // request the box took from that box (Handle::handle_seen),
                        // only over a direct path, kept in memory only (observe.rs)
                        let seen_from = match (&observer, conn.path()) {
                            (Some(o), commonty_transport::Path::Direct(a)) => Some((o.clone(), conn.key().0, a)),
                            _ => None,
                        };
                        let (frames, busy_wait) = (budget.frames.clone(), budget.busy_wait);
                        tasks.spawn(async move {
                            // Wait for a slot before reading: the request stays in
                            // QUIC's flow-control window. Past the wait, say busy.
                            let Ok(Ok(budget)) = tokio::time::timeout(busy_wait, frames.acquire_owned()).await else {
                                let _ = tokio::time::timeout(crate::resource::FRAME_TIME, async {
                                    s.send.write_all(crate::wire::BUSY).await?;
                                    s.send.shutdown().await
                                }).await;
                                return;
                            };
                            let Ok(Ok(frame)) = tokio::time::timeout(crate::resource::FRAME_TIME, read_frame(&mut s.recv)).await else { return; };
                            // The blocking task owns permits: cancellation cannot free
                            // admission while disk work is still running.
                            let Ok(((answer, seen), _budget, _local)) = tokio::task::spawn_blocking(move || {
                                (server.handle_seen(&frame), budget, local)
                            }).await else { return; };
                            if let (Some((o, key, a)), Some(signer)) = (seen_from, seen) {
                                // the request's signer is the connection's own key
                                if signer == key {
                                    o.note(key, a, crate::wire::now());
                                }
                            }
                            if answer.len() > MOST { return; }
                            let _ = tokio::time::timeout(crate::resource::FRAME_TIME, async {
                                s.send.write_all(&answer).await?;
                                s.send.shutdown().await
                            }).await;
                        });
                    }
                    _ = tasks.join_next(), if !tasks.is_empty() => {}
                }
            }
            tasks.abort_all();
        });
    }
}

// The caller's side: one transport for every box it reaches, a connection
// kept per box while it works. Called from plain threads (the storage
// client is synchronous); the transport runs on `rt`.
// The transport may come after the link (a box's trust reads its piece
// server, which is made after the stores that use the link), and go before
// it (a device's key leaves memory when the app locks).
pub struct Link {
    transport: RwLock<Option<Arc<dyn Transport>>>,
    rt: tokio::runtime::Handle,
    conns: Mutex<HashMap<NodeKey, Conn>>,
    // boxes found silent, and when
    silent: Mutex<HashMap<NodeKey, tokio::time::Instant>>,
    me: std::sync::Weak<Link>,
}

impl Link {
    pub fn new(rt: tokio::runtime::Handle) -> Arc<Link> {
        Arc::new_cyclic(|me| Link {
            me: me.clone(),
            transport: RwLock::new(None),
            rt,
            silent: Mutex::default(),
            conns: Mutex::new(HashMap::new()),
        })
    }

    pub fn set(&self, transport: Arc<dyn Transport>) {
        *self.transport.write().unwrap_or_else(|e| e.into_inner()) = Some(transport);
        self.silent.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    // the transport and every connection let go; Net routes fail at once
    pub fn clear(&self) {
        self.transport.write().unwrap_or_else(|e| e.into_inner()).take();
        self.silent.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let mut conns = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        for conn in conns.values() { conn.close("storage link cleared"); }
        conns.clear();
    }

    pub fn transport(&self) -> Option<Arc<dyn Transport>> {
        self.transport.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    async fn conn(&self, to: &NodeAddr) -> io::Result<Conn> {
        let kept = self
            .conns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&to.key)
            .cloned();
        if let Some(c) = kept {
            return Ok(c);
        }
        let t = self
            .transport()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no transport yet"))?;
        let c = tokio::time::timeout(DIAL, t.dial(to, ALPN))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no connection"))??;
        let mut conns = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        if conns.len() >= crate::resource::CONNECTIONS {
            if let Some(key) = conns.keys().next().copied() {
                if let Some(old) = conns.remove(&key) { old.close("storage connection cache evicted"); }
            }
        }
        conns.insert(to.key, c.clone());
        Ok(c)
    }

    fn forget(&self, key: &NodeKey) {
        self.conns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    fn left_alone(&self, key: &NodeKey) -> bool {
        let mut silent = self.silent.lock().unwrap_or_else(|e| e.into_inner());
        silent.retain(|_, since| since.elapsed() < LEFT_ALONE);
        silent.contains_key(key)
    }

    // the box noted silent, and looked for by a dial now and then, no request
    // waiting on it
    fn leave_alone(&self, to: &NodeAddr) {
        let since = tokio::time::Instant::now();
        if self.silent.lock().unwrap_or_else(|e| e.into_inner()).insert(to.key, since).is_some() {
            return;
        }
        let (me, to) = (self.me.clone(), to.clone());
        self.rt.spawn(async move {
            loop {
                tokio::time::sleep(PROBE).await;
                let Some(link) = me.upgrade() else { return };
                if !link.silent.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&to.key) || since.elapsed() >= LEFT_ALONE {
                    return;
                }
                let Some(t) = link.transport() else { return };
                if matches!(tokio::time::timeout(DIAL, t.dial(&to, ALPN)).await, Ok(Ok(_))) {
                    link.silent.lock().unwrap_or_else(|e| e.into_inner()).remove(&to.key);
                    return;
                }
            }
        });
    }

    async fn once(&self, to: &NodeAddr, frame: &[u8]) -> io::Result<Vec<u8>> {
        if self.left_alone(&to.key) {
            return Err(silent());
        }
        let c = self.conn(to).await?;
        let ask = async {
            let mut s = c.open().await?;
            s.send.write_all(frame).await?;
            s.send.shutdown().await?;
            read_frame(&mut s.recv).await
        };
        tokio::select! {
            answer = ask => answer,
            _ = silence(&c) => {
                c.close("not heard");
                self.forget(&to.key);
                self.leave_alone(to);
                Err(silent())
            }
        }
    }

    async fn exchange_async(&self, to: &NodeAddr, frame: &[u8]) -> io::Result<Vec<u8>> {
        match self.once(to, frame).await {
            Ok(a) => Ok(a),
            Err(e) if is_silent(&e) => Err(e),
            // a kept connection may have ended: one new try on a fresh one
            Err(_) => {
                self.forget(&to.key);
                self.once(to, frame).await
            }
        }
    }

    // one frame to the box at `to`, its answer back; waited on from a plain
    // thread (a caller inside some runtime gets one of its own for the wait)
    pub fn exchange(&self, to: &NodeAddr, frame: &[u8]) -> io::Result<Vec<u8>> {
        let wait = || {
            self.rt.block_on(async {
                tokio::time::timeout(EXCHANGE, self.exchange_async(to, frame))
                    .await
                    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no answer"))?
            })
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            static BRIDGES: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
            let _permit = BRIDGES.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(16))).clone()
                .try_acquire_owned().map_err(|_| io::Error::new(io::ErrorKind::WouldBlock, "storage bridge busy"))?;
            std::thread::scope(|s| s.spawn(wait).join().map_err(|_| io::Error::other("the transport's thread"))?)
        } else {
            wait()
        }
    }

    // how the connection to `key` travels now, if there is one
    pub fn path(&self, key: &NodeKey) -> Option<commonty_transport::Path> {
        self.conns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .map(|c| c.path())
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Sink(AtomicUsize);
    impl crate::disks::Handle for Sink {
        fn handle(&self, _: &[u8]) -> Vec<u8> { self.0.fetch_add(1, Ordering::SeqCst); vec![] }
    }
    #[tokio::test(start_paused = true)]
    async fn partial_frames_are_admitted_before_read_and_expire_without_disk_work() {
        let roster = Roster::new();
        let a = NodeKey([31; 32]); let b = NodeKey([32; 32]);
        for key in [a, b] { roster.set(key, Peer { kind: Kind::Box, name: String::new(), owner: String::new() }); }
        let hub = commonty_transport::mem::Hub::new();
        let server = hub.node(b, roster.clone(), vec![ALPN.to_vec()]);
        let client = hub.node(a, roster, vec![]);
        let sink = Arc::new(Sink(AtomicUsize::new(0)));
        let budget = crate::resource::Budget::new(1, 1);
        let task = tokio::spawn(serve_all_budget(server, sink.clone(), None, None, None, None, None, None, None, Vec::new(), budget.clone()));
        let conn = client.dial(&NodeAddr::new(b), ALPN).await.unwrap();
        let mut first = conn.open().await.unwrap();
        // Larger than MemTransport's pipe, so completion proves the reader is active.
        first.send.write_all(&vec![1; 1 << 20]).await.unwrap();
        assert_eq!(budget.frames.available_permits(), 0);
        // A second request waits for a slot without being read, then hears
        // busy (paused time runs the bounded wait): never a dropped stream.
        let mut refused = conn.open().await.unwrap();
        refused.send.write_all(b"second request").await.unwrap();
        let mut said = Vec::new();
        refused.recv.read_to_end(&mut said).await.unwrap();
        assert_eq!(said, crate::wire::BUSY);
        // Paused time advances deterministically to the incomplete-frame deadline.
        let permit = budget.frames.acquire().await.unwrap();
        assert_eq!(sink.0.load(Ordering::SeqCst), 0);
        drop(permit); drop(first);
        conn.close("test complete"); task.abort();
    }
    #[tokio::test]
    async fn cancelling_a_connection_does_not_release_running_disk_work_budget() {
        struct Blocking {
            started: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
            finish: Mutex<std::sync::mpsc::Receiver<()>>,
        }
        impl crate::disks::Handle for Blocking {
            fn handle(&self, _: &[u8]) -> Vec<u8> {
                self.started.lock().unwrap().take().unwrap().send(()).unwrap();
                self.finish.lock().unwrap().recv().unwrap(); vec![]
            }
        }
        let roster = Roster::new(); let a = NodeKey([41;32]); let b = NodeKey([42;32]);
        for key in [a,b] { roster.set(key, Peer { kind: Kind::Box, name:String::new(), owner:String::new() }); }
        let hub = commonty_transport::mem::Hub::new();
        let server = hub.node(b, roster.clone(), vec![ALPN.to_vec()]);
        let client = hub.node(a, roster, vec![]);
        let (started, wait_started) = tokio::sync::oneshot::channel();
        let (finish, wait_finish) = std::sync::mpsc::channel();
        let budget = crate::resource::Budget::new(1, 1);
        let task = tokio::spawn(serve_all_budget(server, Arc::new(Blocking { started:Mutex::new(Some(started)), finish:Mutex::new(wait_finish) }), None,None,None,None,None,None,None,Vec::new(),budget.clone()));
        let conn = client.dial(&NodeAddr::new(b), ALPN).await.unwrap();
        let mut stream = conn.open().await.unwrap();
        stream.send.write_all(b"signed request placeholder").await.unwrap(); stream.send.shutdown().await.unwrap();
        wait_started.await.unwrap();
        conn.close("cancel while disk work is running");
        assert!(budget.frame().is_none());
        finish.send(()).unwrap();
        let _returned = budget.frames.acquire().await.unwrap();
        task.abort();
    }

}

#[cfg(test)]
mod silence_tests {
    use super::*;
    use commonty_transport::{Connection, Error, Path, Stream};
    use futures_util::future::BoxFuture;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    // a box that takes requests and never answers, heard or not
    struct Far {
        inner: Arc<dyn Transport>,
        // None: its keep-alives still come
        cut: Arc<std::sync::atomic::AtomicBool>,
        dials: Arc<AtomicUsize>,
    }

    struct Counted {
        inner: Conn,
        cut: Arc<std::sync::atomic::AtomicBool>,
        heard: AtomicU64,
    }

    impl Connection for Counted {
        fn key(&self) -> NodeKey { self.inner.key() }
        fn peer(&self) -> &Peer { self.inner.peer() }
        fn alpn(&self) -> &[u8] { self.inner.alpn() }
        fn open(&self) -> BoxFuture<'_, Result<Stream, Error>> { self.inner.open() }
        fn accept(&self) -> BoxFuture<'_, Result<Stream, Error>> { self.inner.accept() }
        fn send_datagram(&self, data: commonty_transport::Bytes) -> Result<(), Error> { self.inner.send_datagram(data) }
        fn recv_datagram(&self) -> BoxFuture<'_, Result<commonty_transport::Bytes, Error>> { self.inner.recv_datagram() }
        fn max_datagram(&self) -> Option<usize> { self.inner.max_datagram() }
        fn path(&self) -> Path { self.inner.path() }
        fn heard(&self) -> Option<u64> {
            Some(match self.cut.load(Ordering::SeqCst) {
                true => self.heard.load(Ordering::SeqCst),
                false => self.heard.fetch_add(1, Ordering::SeqCst),
            })
        }
        fn close(&self, reason: &str) { self.inner.close(reason) }
        fn closed(&self) -> BoxFuture<'_, ()> { self.inner.closed() }
    }

    impl Transport for Far {
        fn key(&self) -> NodeKey { self.inner.key() }
        fn addr(&self) -> NodeAddr { self.inner.addr() }
        fn dial<'a>(&'a self, to: &'a NodeAddr, alpn: &'a [u8]) -> BoxFuture<'a, Result<Conn, Error>> {
            Box::pin(async move {
                self.dials.fetch_add(1, Ordering::SeqCst);
                if self.cut.load(Ordering::SeqCst) {
                    return std::future::pending().await;
                }
                let inner = self.inner.dial(to, alpn).await?;
                Ok(Arc::new(Counted { inner, cut: self.cut.clone(), heard: AtomicU64::new(0) }) as Conn)
            })
        }
        fn accept(&self) -> BoxFuture<'_, Option<Conn>> { self.inner.accept() }
        fn close(&self) -> BoxFuture<'_, ()> { self.inner.close() }
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_box_is_given_up_within_seconds_and_a_slow_one_is_not() {
        let roster = Roster::new();
        let (a, b) = (NodeKey([41; 32]), NodeKey([42; 32]));
        for key in [a, b] {
            roster.set(key, Peer { kind: Kind::Box, name: String::new(), owner: String::new() });
        }
        let hub = commonty_transport::mem::Hub::new();
        let server = hub.node(b, roster.clone(), vec![ALPN.to_vec()]);
        // streams taken and held, none answered
        tokio::spawn(async move {
            while let Some(conn) = server.accept().await {
                tokio::spawn(async move {
                    let mut held = Vec::new();
                    while let Ok(s) = conn.accept().await {
                        held.push(s);
                    }
                });
            }
        });
        let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let dials = Arc::new(AtomicUsize::new(0));
        let link = Link::new(tokio::runtime::Handle::current());
        link.set(Arc::new(Far { inner: hub.node(a, roster, vec![]), cut: cut.clone(), dials: dials.clone() }));
        let to = NodeAddr::new(b);

        // only slow: still waited for a minute on
        let slow = tokio::time::timeout(Duration::from_secs(60), link.exchange_async(&to, b"ask")).await;
        assert!(slow.is_err(), "a box that is heard was given up");

        cut.store(true, Ordering::SeqCst);
        let began = tokio::time::Instant::now();
        let e = link.exchange_async(&to, b"ask").await.unwrap_err();
        assert!(is_silent(&e), "{e}");
        assert!(began.elapsed() <= Duration::from_secs(7), "{:?}", began.elapsed());
        assert_eq!(dials.load(Ordering::SeqCst), 1, "dialled again while a request waited");
        // the next request fails at once
        let began = tokio::time::Instant::now();
        assert!(is_silent(&link.exchange_async(&to, b"ask").await.unwrap_err()));
        assert_eq!(began.elapsed(), Duration::ZERO);
        // and the box is asked again once it answers a dial
        cut.store(false, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(!link.left_alone(&b));
    }
}
