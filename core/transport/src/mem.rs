// Nodes joined inside one process, for tests of what is built on the
// trait (forwarding, the private network): the same trust rule as iroh,
// streams as in-memory pipes, datagrams as a queue.

use crate::{
    Conn, Connection, Error, NodeAddr, NodeKey, Path, Peer, RecvHalf, SendHalf, Stream, Transport,
    Trust,
};
use bytes::Bytes;
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{mpsc, watch, Mutex};

const PIPE: usize = 256 << 10;
const MOST_DATAGRAM: usize = 1200;

// the switchboard: which key answers where
#[derive(Default)]
pub struct Hub {
    nodes: StdMutex<HashMap<NodeKey, Arc<Inbox>>>,
    sent: Arc<AtomicU64>,
}

struct Inbox {
    trust: Arc<dyn Trust>,
    alpns: Vec<Vec<u8>>,
    tx: mpsc::Sender<Conn>,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }

    /// Bytes written to streams and datagrams by every node so far
    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::SeqCst)
    }

    pub fn node(
        self: &Arc<Hub>,
        key: NodeKey,
        trust: Arc<dyn Trust>,
        alpns: Vec<Vec<u8>>,
    ) -> Arc<MemTransport> {
        let (tx, rx) = mpsc::channel(64);
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).insert(
            key,
            Arc::new(Inbox {
                trust: trust.clone(),
                alpns,
                tx,
            }),
        );
        Arc::new(MemTransport {
            hub: self.clone(),
            key,
            trust,
            incoming: Mutex::new(rx),
        })
    }
}

pub struct MemTransport {
    hub: Arc<Hub>,
    key: NodeKey,
    trust: Arc<dyn Trust>,
    incoming: Mutex<mpsc::Receiver<Conn>>,
}

impl Transport for MemTransport {
    fn key(&self) -> NodeKey {
        self.key
    }

    fn addr(&self) -> NodeAddr {
        NodeAddr::new(self.key)
    }

    fn dial<'a>(&'a self, to: &'a NodeAddr, alpn: &'a [u8]) -> BoxFuture<'a, Result<Conn, Error>> {
        Box::pin(async move {
            let Some(them) = self.trust.check(&to.key).await else {
                return Err(Error::Refused(format!("{} is in no signed record", to.key)));
            };
            let inbox = self
                .hub
                .nodes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&to.key)
                .cloned()
                .ok_or_else(|| Error::Unreachable(to.key.to_string()))?;
            if !inbox.alpns.iter().any(|a| a == alpn) {
                return Err(Error::Refused("no such protocol".into()));
            }
            let Some(us) = inbox.trust.check(&self.key).await else {
                return Err(Error::Refused("the peer's records do not name us".into()));
            };
            let (ours, theirs) = pair(self.key, them, to.key, us, alpn, &self.hub.sent);
            inbox
                .tx
                .send(theirs)
                .await
                .map_err(|_| Error::Unreachable("closed".into()))?;
            Ok(ours)
        })
    }

    fn accept(&self) -> BoxFuture<'_, Option<Conn>> {
        Box::pin(async move { self.incoming.lock().await.recv().await })
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.hub
                .nodes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.key);
            self.incoming.lock().await.close();
        })
    }
}

struct Side {
    key: NodeKey,
    peer: Peer,
    alpn: Vec<u8>,
    // streams the other side opened, datagrams it sent
    streams_in: Mutex<mpsc::Receiver<Stream>>,
    streams_out: mpsc::Sender<Stream>,
    grams_in: Mutex<mpsc::Receiver<Bytes>>,
    grams_out: mpsc::Sender<Bytes>,
    closed: watch::Sender<bool>,
    // the switchboard's count of bytes written
    sent: Arc<AtomicU64>,
}

fn pair(a: NodeKey, a_sees: Peer, b: NodeKey, b_sees: Peer, alpn: &[u8], sent: &Arc<AtomicU64>) -> (Conn, Conn) {
    let (s_ab, s_ab_rx) = mpsc::channel(64);
    let (s_ba, s_ba_rx) = mpsc::channel(64);
    let (g_ab, g_ab_rx) = mpsc::channel(256);
    let (g_ba, g_ba_rx) = mpsc::channel(256);
    let (closed, _) = watch::channel(false);
    let ours = Side {
        key: b,
        peer: a_sees,
        alpn: alpn.to_vec(),
        streams_in: Mutex::new(s_ba_rx),
        streams_out: s_ab,
        grams_in: Mutex::new(g_ba_rx),
        grams_out: g_ab,
        closed: closed.clone(),
        sent: sent.clone(),
    };
    let theirs = Side {
        key: a,
        peer: b_sees,
        alpn: alpn.to_vec(),
        streams_in: Mutex::new(s_ab_rx),
        streams_out: s_ba,
        grams_in: Mutex::new(g_ab_rx),
        grams_out: g_ba,
        closed,
        sent: sent.clone(),
    };
    (Arc::new(ours), Arc::new(theirs))
}

// One half of a stream: it ends with its connection, as a QUIC stream does
struct Tied<T> {
    half: T,
    // resolves when either side closes; None once it has
    closing: Option<BoxFuture<'static, ()>>,
    sent: Option<Arc<AtomicU64>>,
}

impl<T> Tied<T> {
    fn new(half: T, closed: &watch::Sender<bool>) -> Tied<T> {
        let mut closed = closed.subscribe();
        let closing = Box::pin(async move {
            // both sides let go without closing: the stream goes on
            if closed.wait_for(|c| *c).await.is_err() {
                std::future::pending::<()>().await;
            }
        });
        Tied { half, closing: Some(closing), sent: None }
    }

    fn counted(half: T, closed: &watch::Sender<bool>, sent: &Arc<AtomicU64>) -> Tied<T> {
        Tied { sent: Some(sent.clone()), ..Tied::new(half, closed) }
    }

    // wakes the caller when the connection closes
    fn check(&mut self, cx: &mut Context<'_>) -> std::io::Result<()> {
        if self.closing.as_mut().is_some_and(|c| c.as_mut().poll(cx).is_pending()) {
            return Ok(());
        }
        self.closing = None;
        Err(std::io::ErrorKind::ConnectionReset.into())
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Tied<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.half).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Tied<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<std::io::Result<usize>> {
        self.check(cx)?;
        let wrote = Pin::new(&mut self.half).poll_write(cx, data);
        if let (Poll::Ready(Ok(n)), Some(sent)) = (&wrote, &self.sent) {
            sent.fetch_add(*n as u64, Ordering::SeqCst);
        }
        wrote
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.half).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.check(cx)?;
        Pin::new(&mut self.half).poll_shutdown(cx)
    }
}

fn ended() -> Error {
    Error::Closed("connection closed".into())
}

impl Connection for Side {
    fn key(&self) -> NodeKey {
        self.key
    }

    fn peer(&self) -> &Peer {
        &self.peer
    }

    fn alpn(&self) -> &[u8] {
        &self.alpn
    }

    fn open(&self) -> BoxFuture<'_, Result<Stream, Error>> {
        Box::pin(async move {
            if *self.closed.borrow() {
                return Err(ended());
            }
            let (a, b) = tokio::io::duplex(PIPE);
            let (ar, aw) = tokio::io::split(a);
            let (br, bw) = tokio::io::split(b);
            let (ar, br) = (Tied::new(ar, &self.closed), Tied::new(br, &self.closed));
            let (aw, bw) = (Tied::counted(aw, &self.closed, &self.sent), Tied::counted(bw, &self.closed, &self.sent));
            self.streams_out
                .send(Stream {
                    send: Box::new(bw) as SendHalf,
                    recv: Box::new(br) as RecvHalf,
                })
                .await
                .map_err(|_| ended())?;
            Ok(Stream {
                send: Box::new(aw),
                recv: Box::new(ar),
            })
        })
    }

    fn accept(&self) -> BoxFuture<'_, Result<Stream, Error>> {
        Box::pin(async move {
            let mut closed = self.closed.subscribe();
            let mut rx = self.streams_in.lock().await;
            tokio::select! {
                s = rx.recv() => s.ok_or_else(ended),
                _ = closed.wait_for(|c| *c) => Err(ended()),
            }
        })
    }

    fn send_datagram(&self, data: Bytes) -> Result<(), Error> {
        if *self.closed.borrow() {
            return Err(ended());
        }
        if data.len() > MOST_DATAGRAM {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "datagram too large",
            )));
        }
        // a full queue drops it, as a network would
        self.sent.fetch_add(data.len() as u64, Ordering::SeqCst);
        let _ = self.grams_out.try_send(data);
        Ok(())
    }

    fn recv_datagram(&self) -> BoxFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move {
            let mut closed = self.closed.subscribe();
            let mut rx = self.grams_in.lock().await;
            tokio::select! {
                d = rx.recv() => d.ok_or_else(ended),
                _ = closed.wait_for(|c| *c) => Err(ended()),
            }
        })
    }

    fn max_datagram(&self) -> Option<usize> {
        Some(MOST_DATAGRAM)
    }

    // a pipe in memory loses nothing: the peer is always there
    fn heard(&self) -> u64 {
        static HEARD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        HEARD.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    fn path(&self) -> Path {
        Path::Other
    }

    fn close(&self, _reason: &str) {
        self.closed.send_replace(true);
    }

    fn closed(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut closed = self.closed.subscribe();
            let _ = closed.wait_for(|c| *c).await;
        })
    }
}
