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
// the rest of a frame, `frame` the part read already
async fn read_frame(recv: &mut commonty_transport::RecvHalf, mut frame: Vec<u8>) -> io::Result<Vec<u8>> {
    let left = (MOST + 1).saturating_sub(frame.len());
    (&mut *recv).take(left as u64).read_to_end(&mut frame).await?;
    if frame.len() > MOST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    Ok(frame)
}

async fn say(s: &mut commonty_transport::Stream, answer: &[u8], within: Duration) {
    let _ = tokio::time::timeout(within, async {
        s.send.write_all(answer).await?;
        s.send.shutdown().await
    })
    .await;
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
        let another_box = conn.peer().kind == Kind::Box;
        let common = budget.connections.clone().try_acquire_owned().ok();
        let kept = if common.is_none() && another_box { budget.box_connections.take(conn.key()) } else { None };
        if common.is_none() && kept.is_none() {
            conn.close("storage connection budget exhausted");
            continue;
        }
        let server = server.clone();
        let observer = observer.clone().filter(|_| conn.peer().kind == Kind::Box);
        let budget = budget.clone();
        tokio::spawn(async move {
            let _connection_permit = (common, kept);
            let per_connection = Arc::new(tokio::sync::Semaphore::new(crate::resource::PER_CONNECTION));
            let mut tasks = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    stream = conn.accept() => {
                        let Ok(mut s) = stream else { break; };
                        // a request past these waits, and those after it stay
                        // in QUIC's window (at most 8 streams)
                        let Ok(local) = per_connection.clone().acquire_owned().await else { break; };
                        let server = server.clone();
                        // where another box's requests come from, for homes: only a
                        // request the box took from that box (Handle::handle_seen),
                        // only over a direct path, kept in memory only (observe.rs)
                        let seen_from = match (&observer, conn.path()) {
                            (Some(o), commonty_transport::Path::Direct(a)) => Some((o.clone(), conn.key().0, a)),
                            _ => None,
                        };
                        let (frames, busy_wait) = (budget.frames.clone(), budget.busy_wait);
                        let glance = if another_box { budget.glances.take(conn.key()) } else { None };
                        let frame_time = if another_box { crate::resource::BOX_FRAME_TIME } else { crate::resource::FRAME_TIME };
                        tasks.spawn(async move {
                            // another box's short question is answered past the
                            // line; more than one is read on once it has a slot
                            let mut start = Vec::new();
                            if let Some(pass) = glance {
                                let most = crate::resource::GLANCE;
                                let read = tokio::time::timeout(frame_time, (&mut s.recv).take(most as u64 + 1).read_to_end(&mut start)).await;
                                if !matches!(read, Ok(Ok(_))) { return; }
                                if crate::wire::Request::glance(&start, most).is_some() {
                                    let Ok((answer, _pass, _local)) = tokio::task::spawn_blocking(move || (server.handle(&start), pass, local)).await else { return; };
                                    say(&mut s, &answer, frame_time).await;
                                    return;
                                }
                            }
                            // Wait for a slot before reading: the request stays in
                            // QUIC's flow-control window. Past the wait, say busy.
                            let Ok(Ok(budget)) = tokio::time::timeout(busy_wait, frames.acquire_owned()).await else {
                                say(&mut s, crate::wire::BUSY, frame_time).await;
                                return;
                            };
                            let Ok(Ok(frame)) = tokio::time::timeout(frame_time, read_frame(&mut s.recv, start)).await else { return; };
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
                            say(&mut s, &answer, frame_time).await;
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
}

impl Link {
    pub fn new(rt: tokio::runtime::Handle) -> Arc<Link> {
        Arc::new(Link {
            transport: RwLock::new(None),
            rt,
            conns: Mutex::new(HashMap::new()),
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

    async fn once(&self, to: &NodeAddr, frame: &[u8]) -> io::Result<Vec<u8>> {
        let c = self.conn(to).await?;
        let mut s = c.open().await?;
        s.send.write_all(frame).await?;
        s.send.shutdown().await?;
        read_frame(&mut s.recv, Vec::new()).await
    }

    async fn exchange_async(&self, to: &NodeAddr, frame: &[u8]) -> io::Result<Vec<u8>> {
        match self.once(to, frame).await {
            Ok(a) => Ok(a),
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
        // A second request waits for a slot, then hears
        // busy (paused time runs the bounded wait): never a dropped stream.
        let mut refused = conn.open().await.unwrap();
        refused.send.write_all(b"second request").await.unwrap();
        refused.send.shutdown().await.unwrap();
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

    // a box answering whatever it is asked, once `open` lets it
    struct Slow {
        open: Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl crate::disks::Handle for Slow {
        fn handle(&self, frame: &[u8]) -> Vec<u8> {
            if crate::wire::Request::glance(frame, crate::resource::GLANCE).is_none() {
                self.open.lock().unwrap().recv().unwrap();
            }
            b"the answer".to_vec()
        }
    }
    async fn ask(conn: &Conn, frame: Vec<u8>) -> tokio::task::JoinHandle<Vec<u8>> {
        let mut s = conn.open().await.unwrap();
        tokio::spawn(async move {
            s.send.write_all(&frame).await.unwrap();
            s.send.shutdown().await.unwrap();
            let mut said = Vec::new();
            s.recv.read_to_end(&mut said).await.unwrap();
            said
        })
    }
    fn question(op: crate::wire::Op, b: u64) -> Vec<u8> {
        let key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        crate::wire::Request::new(op, "pieces/x", 0, b, [8; 32], vec![]).seal(&key, 1).unwrap()
    }

    // To a box of 0.46 anything but the answer is a lost piece, rebuilt at
    // once (storage-mixed): with every slot taken by a device, another box
    // still hears whether a piece is here
    #[tokio::test]
    async fn another_boxs_short_question_is_answered_while_devices_hold_every_slot() {
        use crate::wire::Op;
        let (roster, old, device, me) = (Roster::new(), NodeKey([51; 32]), NodeKey([52; 32]), NodeKey([53; 32]));
        for (key, kind) in [(old, Kind::Box), (device, Kind::Device), (me, Kind::Box)] {
            roster.set(key, Peer { kind, name: String::new(), owner: String::new() });
        }
        let hub = commonty_transport::mem::Hub::new();
        let server = hub.node(me, roster.clone(), vec![ALPN.to_vec()]);
        let (open, wait) = std::sync::mpsc::channel();
        let budget = crate::resource::Budget::new(1, 1);
        let task = tokio::spawn(serve_all_budget(server, Arc::new(Slow { open: Mutex::new(wait) }), None, None, None, None, None, None, budget.clone()));
        let theirs = hub.node(device, roster.clone(), vec![]).dial(&NodeAddr::new(me), ALPN).await.unwrap();
        let transfer = ask(&theirs, question(Op::Get, 0)).await;
        while budget.frames.available_permits() > 0 { tokio::task::yield_now().await; }
        // the device has the one connection and the one slot there are
        let box_node = hub.node(old, roster, vec![]);
        let conn = box_node.dial(&NodeAddr::new(me), ALPN).await.unwrap();
        let mut asked = Vec::new();
        for _ in 0..4 { asked.push(ask(&conn, question(Op::Range, 4096)).await); }
        for a in asked { assert_eq!(a.await.unwrap(), b"the answer"); }
        // a long one waits for the slot, and gets its answer
        let long = ask(&conn, question(Op::Get, 0)).await;
        open.send(()).unwrap(); open.send(()).unwrap();
        assert_eq!(long.await.unwrap(), b"the answer");
        assert_eq!(transfer.await.unwrap(), b"the answer");
        // a device's short question has no such place
        assert!(crate::wire::Request::glance(&question(Op::Get, 0), crate::resource::GLANCE).is_none());
        assert!(crate::wire::Request::glance(&question(Op::Range, 1 << 30), crate::resource::GLANCE).is_none());
        task.abort();
    }

    // a third request at once was dropped, which the caller heard as a
    // broken connection: it is held back, and answered
    #[tokio::test]
    async fn requests_past_a_connections_two_are_held_back_not_dropped() {
        let (roster, a, me) = (Roster::new(), NodeKey([61; 32]), NodeKey([62; 32]));
        for key in [a, me] { roster.set(key, Peer { kind: Kind::Device, name: String::new(), owner: String::new() }); }
        let hub = commonty_transport::mem::Hub::new();
        let server = hub.node(me, roster.clone(), vec![ALPN.to_vec()]);
        let (open, wait) = std::sync::mpsc::channel();
        let task = tokio::spawn(serve_all_budget(server, Arc::new(Slow { open: Mutex::new(wait) }), None, None, None, None, None, None, crate::resource::Budget::new(4, 4)));
        let conn = hub.node(a, roster, vec![]).dial(&NodeAddr::new(me), ALPN).await.unwrap();
        let mut asked = Vec::new();
        for _ in 0..6 { asked.push(ask(&conn, question(crate::wire::Op::Get, 0)).await); }
        for _ in 0..6 { open.send(()).unwrap(); }
        for a in asked { assert_eq!(a.await.unwrap(), b"the answer"); }
        task.abort();
    }
}
