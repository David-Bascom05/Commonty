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
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{mpsc, watch, Mutex};

const PIPE: usize = 256 << 10;
const MOST_DATAGRAM: usize = 1200;

// the switchboard: which key answers where
#[derive(Default)]
pub struct Hub {
    nodes: StdMutex<HashMap<NodeKey, Arc<Inbox>>>,
}

struct Inbox {
    trust: Arc<dyn Trust>,
    alpns: Vec<Vec<u8>>,
    tx: mpsc::Sender<Conn>,
    open: Arc<crate::Open>,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }

    pub fn node(
        self: &Arc<Hub>,
        key: NodeKey,
        trust: Arc<dyn Trust>,
        alpns: Vec<Vec<u8>>,
    ) -> Arc<MemTransport> {
        let (tx, rx) = mpsc::channel(64);
        let open = Arc::new(crate::Open::default());
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).insert(
            key,
            Arc::new(Inbox {
                trust: trust.clone(),
                alpns,
                tx,
                open: open.clone(),
            }),
        );
        Arc::new(MemTransport {
            hub: self.clone(),
            key,
            trust,
            incoming: Mutex::new(rx),
            open,
        })
    }
}

pub struct MemTransport {
    hub: Arc<Hub>,
    key: NodeKey,
    trust: Arc<dyn Trust>,
    incoming: Mutex<mpsc::Receiver<Conn>>,
    open: Arc<crate::Open>,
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
            let (ours, theirs) = pair(self.key, them.clone(), to.key, us.clone(), alpn);
            self.open.add(&ours);
            inbox.open.add(&theirs);
            // the same peers as before, not merely some (iroh.rs, wrap)
            if self.trust.check(&to.key).await.as_ref() != Some(&them) || inbox.trust.check(&self.key).await.as_ref() != Some(&us) {
                ours.close("not in the signed records");
                return Err(Error::Refused("dropped from the signed records".into()));
            }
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

    fn drop_key(&self, key: &NodeKey) -> usize {
        self.open.close(key)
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
}

fn pair(a: NodeKey, a_sees: Peer, b: NodeKey, b_sees: Peer, alpn: &[u8]) -> (Conn, Conn) {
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
    };
    (Arc::new(ours), Arc::new(theirs))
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
