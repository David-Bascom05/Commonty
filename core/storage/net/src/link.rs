// Storage over the transport (docs/design/transport.md): a box answers
// signed frames on iroh connections, one frame per stream, and callers reach
// it there before the Noise route and the Cloudflare relay. A connection
// only moves bytes: every request is still signed by its sender and every
// answer by the box, as on every other route.

use crate::server::PieceServer;
use crate::wire::{Key, MOST_FRAME};
use commonty_transport::{Conn, Kind, NodeAddr, NodeKey, Peer, Roster, Transport, Trust};
use futures_util::future::BoxFuture;
use commonty_storage::boxes::patience;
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

// A request is given up once nothing at all has arrived from the box for
// this long: QUIET for a hurried one (boxes::patience), which has others to
// ask, GONE for any other. While it waits a small datagram goes every PROBE,
// which a box that is there acknowledges however long its disks take
const QUIET: Duration = Duration::from_secs(1);
const GONE: Duration = Duration::from_secs(5);
const PROBE: Duration = Duration::from_millis(200);

// a box given up on is not asked over the transport for AWAY_FIRST, twice as
// long each time it stays so, at most AWAY_MOST; any answer ends it
const AWAY_FIRST: Duration = Duration::from_secs(5);
const AWAY_MOST: Duration = Duration::from_secs(10);

fn gone() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, "the box went silent")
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
    // the boxes given up on: until when they are not asked, and for how long
    // the next time
    away: Mutex<HashMap<NodeKey, (tokio::time::Instant, Duration)>>,
}

impl Link {
    pub fn new(rt: tokio::runtime::Handle) -> Arc<Link> {
        Arc::new(Link {
            transport: RwLock::new(None),
            rt,
            conns: Mutex::new(HashMap::new()),
            away: Mutex::default(),
        })
    }

    pub fn set(&self, transport: Arc<dyn Transport>) {
        *self.transport.write().unwrap_or_else(|e| e.into_inner()) = Some(transport);
    }

    // the transport and every connection let go; Net routes fail at once
    pub fn clear(&self) {
        self.transport.write().unwrap_or_else(|e| e.into_inner()).take();
        let mut conns = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        for conn in conns.values() { conn.close("storage link cleared"); }
        self.away.lock().unwrap_or_else(|e| e.into_inner()).clear();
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

    // one frame on the box's connection, given up as `silent` once nothing
    // has arrived from it for `quiet`
    async fn once(&self, to: &NodeAddr, frame: &[u8], quiet: Duration) -> io::Result<Vec<u8>> {
        let c = self.conn(to).await?;
        let answer = async {
            let mut s = c.open().await?;
            s.send.write_all(frame).await?;
            s.send.shutdown().await?;
            read_frame(&mut s.recv).await
        };
        let silence = async {
            let (mut heard, mut since) = (c.heard(), tokio::time::Instant::now());
            loop {
                // a peer that takes no datagram is left to its own timeouts
                let probed = c.send_datagram(Default::default()).is_ok();
                tokio::time::sleep(PROBE).await;
                if !probed || c.heard() != heard {
                    (heard, since) = (c.heard(), tokio::time::Instant::now());
                } else if since.elapsed() >= quiet {
                    break;
                }
            }
        };
        tokio::select! {
            a = answer => a,
            _ = silence => Err(patience::silent()),
        }
    }

    fn is_away(&self, key: &NodeKey) -> bool {
        let away = self.away.lock().unwrap_or_else(|e| e.into_inner());
        away.get(key).is_some_and(|(until, _)| tokio::time::Instant::now() < *until)
    }

    fn give_up(&self, key: &NodeKey) {
        if let Some(c) = self.conns.lock().unwrap_or_else(|e| e.into_inner()).remove(key) {
            c.close("silent");
        }
        let mut away = self.away.lock().unwrap_or_else(|e| e.into_inner());
        let now = tokio::time::Instant::now();
        // one pause at a time: requests given up together count once
        let pause = match away.get(key) {
            Some((until, last)) if now < *until => *last,
            Some((_, last)) => (*last * 2).min(AWAY_MOST),
            None => AWAY_FIRST,
        };
        away.insert(*key, (now + pause, pause));
    }

    // Whether the box was given up on and has not been reached since, for a
    // caller with another way to it. Nobody waits to find out: once the pause
    // is over, one dial goes in the background
    pub fn down(self: &Arc<Link>, to: &NodeAddr) -> bool {
        let mut away = self.away.lock().unwrap_or_else(|e| e.into_inner());
        let Some((until, pause)) = away.get_mut(&to.key) else { return false };
        let now = tokio::time::Instant::now();
        if now >= *until {
            // held off while the dial runs, so that one goes at a time
            *until = now + GONE;
            let (link, to, pause) = (self.clone(), to.clone(), *pause);
            self.rt.spawn(async move {
                link.forget(&to.key);
                let reached = matches!(tokio::time::timeout(GONE, link.conn(&to)).await, Ok(Ok(_)));
                let mut away = link.away.lock().unwrap_or_else(|e| e.into_inner());
                if reached {
                    away.remove(&to.key);
                } else {
                    let pause = (pause * 2).min(AWAY_MOST);
                    away.insert(to.key, (tokio::time::Instant::now() + pause, pause));
                }
            });
        }
        true
    }

    // whether there is a connection to use again, the box not being `down`
    pub fn back(self: &Arc<Link>, to: &NodeAddr) -> bool {
        !self.down(to) && self.conns.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&to.key)
    }

    async fn exchange_async(&self, to: &NodeAddr, frame: &[u8], hurry: bool) -> io::Result<Vec<u8>> {
        if self.is_away(&to.key) {
            return Err(if hurry { patience::silent() } else { gone() });
        }
        let answer = if hurry {
            // the connection is kept: a box that was only slow goes on using it
            tokio::time::timeout(QUIET, self.conn(to)).await.map_err(|_| patience::silent())??;
            self.once(to, frame, QUIET).await
        } else {
            match self.once(to, frame, GONE).await {
                Err(e) if !patience::was_silent(&e) && e.kind() != io::ErrorKind::TimedOut => {
                    // a kept connection may have ended: one new try on a fresh one
                    self.forget(&to.key);
                    self.once(to, frame, GONE).await
                }
                r => r,
            }
        };
        match answer {
            Ok(a) => {
                self.away.lock().unwrap_or_else(|e| e.into_inner()).remove(&to.key);
                Ok(a)
            }
            Err(e) if hurry => {
                if !patience::was_silent(&e) {
                    self.forget(&to.key);
                }
                Err(e)
            }
            // silent, or no connection made in time
            Err(e) if patience::was_silent(&e) || e.kind() == io::ErrorKind::TimedOut => {
                self.give_up(&to.key);
                Err(gone())
            }
            Err(e) => {
                self.forget(&to.key);
                Err(e)
            }
        }
    }

    // one frame to the box at `to`, its answer back; waited on from a plain
    // thread (a caller inside some runtime gets one of its own for the wait)
    pub fn exchange(&self, to: &NodeAddr, frame: &[u8]) -> io::Result<Vec<u8>> {
        // read here: the wait may be on a thread of its own
        let hurry = patience::is_hurried();
        let wait = || {
            self.rt.block_on(async {
                tokio::time::timeout(EXCHANGE, self.exchange_async(to, frame, hurry))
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
