//! What a device says of its way out while it has none, one that is a relay's,
//! or one that fell silent (docs/design/network-way-out.md). What leaves the
//! device meanwhile is tests/network/way-out-device.py's to see.
#![cfg(target_os = "linux")]

use bytes::Bytes;
use commonty_network::out::device::{carry, Is};
use commonty_transport::{Conn, Connection, Error, Kind, Line, NodeAddr, NodeKey, Path, Peer, Stream, Transport};
use futures_util::future::BoxFuture;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixDatagram;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, Notify};

const BOX: NodeKey = NodeKey([7; 32]);

struct Fake {
    peer: Peer,
    relayed: AtomicBool,
    answers: AtomicBool,
    heard: AtomicU64,
    sent: AtomicU64,
    over: AtomicBool,
    ended: Notify,
}

impl Connection for Fake {
    fn key(&self) -> NodeKey {
        BOX
    }
    fn peer(&self) -> &Peer {
        &self.peer
    }
    fn alpn(&self) -> &[u8] {
        commonty_transport::WAY_OUT
    }
    fn open(&self) -> BoxFuture<'_, Result<Stream, Error>> {
        Box::pin(std::future::pending())
    }
    fn accept(&self) -> BoxFuture<'_, Result<Stream, Error>> {
        Box::pin(std::future::pending())
    }
    fn send_datagram(&self, d: Bytes) -> Result<(), Error> {
        self.sent.fetch_add(d.len() as u64, SeqCst);
        if self.answers.load(SeqCst) {
            self.heard.fetch_add(1, SeqCst);
        }
        Ok(())
    }
    fn recv_datagram(&self) -> BoxFuture<'_, Result<Bytes, Error>> {
        Box::pin(std::future::pending())
    }
    fn max_datagram(&self) -> Option<usize> {
        Some(1400)
    }
    fn path(&self) -> Path {
        if self.relayed.load(SeqCst) { Path::Relayed("https://relay".into()) } else { Path::Direct("192.0.2.1:1".parse().unwrap()) }
    }
    fn heard(&self) -> Option<u64> {
        Some(self.heard.load(SeqCst))
    }
    fn line(&self) -> Option<Line> {
        Some(Line { answer: Duration::from_millis(1), sent: self.sent.load(SeqCst), lost: 0 })
    }
    fn close(&self, _: &str) {
        self.over.store(true, SeqCst);
        self.ended.notify_waiters();
    }
    fn closed(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            let n = self.ended.notified();
            if !self.over.load(SeqCst) {
                n.await
            }
        })
    }
}

/// Gives this connection, or says that it does not speak this
struct Way(Option<Arc<Fake>>);

impl Transport for Way {
    fn key(&self) -> NodeKey {
        NodeKey([1; 32])
    }
    fn addr(&self) -> NodeAddr {
        NodeAddr::new(self.key())
    }
    fn dial<'a>(&'a self, _: &'a NodeAddr, _: &'a [u8]) -> BoxFuture<'a, Result<Conn, Error>> {
        Box::pin(async { self.0.clone().map(|c| c as Conn).ok_or(Error::NoProtocol) })
    }
    fn accept(&self) -> BoxFuture<'_, Option<Conn>> {
        Box::pin(std::future::pending())
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn fake(relayed: bool) -> Arc<Fake> {
    Arc::new(Fake {
        peer: Peer { kind: Kind::Box, name: "attic".into(), owner: String::new() },
        relayed: relayed.into(),
        answers: true.into(),
        heard: 0.into(),
        sent: 0.into(),
        over: false.into(),
        ended: Notify::new(),
    })
}

// the programs' end of the interface, and what is said
fn begin(way: Option<Arc<Fake>>) -> (UnixDatagram, watch::Receiver<Is>) {
    let (programs, iface) = UnixDatagram::pair().unwrap();
    iface.set_nonblocking(true).unwrap();
    let (tell, is) = watch::channel(Is::Trying);
    let to = watch::channel(NodeAddr::new(BOX)).1;
    tokio::spawn(async move { carry(Arc::new(Way(way)), to, OwnedFd::from(iface), tell).await });
    (programs, is)
}

async fn says(is: &mut watch::Receiver<Is>, what: Is) {
    tokio::time::timeout(Duration::from_secs(20), is.wait_for(|i| *i == what)).await.unwrap_or_else(|_| panic!("never {what:?}")).unwrap();
}

#[tokio::test]
async fn a_relay_carries_none_of_it_and_a_box_that_does_not_is_named() {
    let c = fake(true);
    let (programs, mut is) = begin(Some(c.clone()));
    programs.send(&[0x45; 60]).unwrap();
    says(&mut is, Is::NoDirect).await;
    assert_eq!(c.sent.load(SeqCst), 0, "nothing goes through a relay, also not at first");
    assert!(c.over.load(SeqCst));

    let (_programs, mut is) = begin(None);
    says(&mut is, Is::NotHere).await;
}

#[tokio::test]
async fn it_does_not_say_that_it_goes_while_nobody_answers() {
    let c = fake(false);
    let (programs, mut is) = begin(Some(c.clone()));
    says(&mut is, Is::Through).await;
    let asks = tokio::spawn(async move {
        loop {
            programs.send(&[0x45; 60]).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(*is.borrow(), Is::Through, "answered, it goes on");
    c.answers.store(false, SeqCst);
    says(&mut is, Is::Trying).await;
    assert!(!c.over.load(SeqCst), "kept, so that the device's own connections go on");
    c.answers.store(true, SeqCst);
    says(&mut is, Is::Through).await;
    asks.abort();
}
