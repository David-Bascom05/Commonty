//! The networks' records by a protocol of their own (docs/design/
//! network-locked.md): the live change feed refuses a network key, and while
//! Commonty is locked there is no other. A box sends whoever dials what makes
//! up the networks that key is on, then each newer record as it comes; and,
//! when the key is on none any more, its account's newest chain, by which a
//! removed device learns that it was. Nothing can be sent up it. A box that
//! answers here knows network keys, which is how a device tells.
//!
//! On a stream the box opens: each record as its length (4 bytes) and itself,
//! and a length of 0 once all there is now was sent.

use crate::kept::{Keeper, MOST};
use crate::records::Key;
use commonty_transport::{Conn, Kind, NodeKey};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/net-records/1";
/// connections open at once: of one key, and in all
pub const PER_KEY: usize = 2;
pub const IN_ALL: usize = 256;
const SEND: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(200);
// records run out without a change
const AGAIN: Duration = Duration::from_secs(60);

pub struct Records {
    keeper: Arc<Keeper>,
    open: Mutex<HashMap<NodeKey, usize>>,
}

struct Place<'a>(&'a Records, NodeKey);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut o = self.0.open.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = o.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                o.remove(&self.1);
            }
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Records {
    pub fn new(keeper: Arc<Keeper>) -> Arc<Records> {
        Arc::new(Records { keeper, open: Default::default() })
    }

    fn place(&self, key: NodeKey) -> Option<Place<'_>> {
        let mut o = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if o.values().sum::<usize>() >= IN_ALL || o.get(&key).is_some_and(|n| *n >= PER_KEY) {
            return None;
        }
        *o.entry(key).or_default() += 1;
        Some(Place(self, key))
    }

    /// Answers one connection until it ends
    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != Kind::Device {
            return conn.close("devices only");
        }
        let key = conn.key();
        let Some(_place) = self.place(key) else { return conn.close("too many at once") };
        tokio::select! {
            _ = conn.closed() => {}
            r = self.send(&conn, key.0) => conn.close(if r.is_ok() { "on none of these networks" } else { "not taken" }),
        }
    }

    async fn send(&self, conn: &Conn, key: Key) -> io::Result<()> {
        let k = self.keeper.clone();
        let whose = blocking(move || k.accounts_on_networks(&key, now())).await?;
        if whose.is_empty() {
            return Ok(());
        }
        let mut s = conn.open().await.map_err(io::Error::other)?.send;
        let mut sent: HashSet<[u8; 32]> = HashSet::new();
        loop {
            let seen = self.keeper.changes.load(SeqCst);
            let k = self.keeper.clone();
            let recs = blocking(move || k.for_networks(&key, now())).await?;
            let over = recs.is_empty();
            let recs = if over { whose.iter().filter_map(|a| self.keeper.chain_of(a)).collect() } else { recs };
            let hash = |r: &Vec<u8>| -> [u8; 32] { sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(r)).into() };
            // what is no longer among them and comes back is sent again
            let was = std::mem::take(&mut sent);
            let mut new = false;
            for r in &recs {
                let h = hash(r);
                if !was.contains(&h) {
                    new = true;
                    write(&mut s, r).await?;
                }
                sent.insert(h);
            }
            if new || was.is_empty() {
                write(&mut s, &[]).await?;
            }
            if over {
                // read to its end before the connection goes
                s.shutdown().await?;
                let _ = tokio::time::timeout(SEND, conn.closed()).await;
                return Ok(());
            }
            let began = tokio::time::Instant::now();
            while self.keeper.changes.load(SeqCst) == seen && began.elapsed() < AGAIN {
                tokio::time::sleep(LOOK).await;
            }
        }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(io::Error::other)
}

async fn write(s: &mut commonty_transport::SendHalf, r: &[u8]) -> io::Result<()> {
    tokio::time::timeout(SEND, async {
        s.write_all(&(r.len() as u32).to_be_bytes()).await?;
        s.write_all(r).await?;
        s.flush().await
    })
    .await?
}

/// The device's side: each lot of records as it comes, and whether that is
/// all the box has now. It believes none of them: its own keeper checks each.
/// Ends when the box does, which it does after the chain that says why
pub async fn follow(conn: &Conn, mut on: impl FnMut(Vec<Vec<u8>>, bool)) -> io::Result<()> {
    const LOT: usize = 64;
    let mut s = conn.accept().await.map_err(io::Error::other)?.recv;
    let mut lot = vec![];
    loop {
        let mut len = [0; 4];
        match s.read_exact(&mut len).await {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof && lot.is_empty() => return Ok(()),
            Err(e) => return Err(e),
        }
        let n = u32::from_be_bytes(len) as usize;
        if n > MOST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if n > 0 {
            let mut r = vec![0; n];
            s.read_exact(&mut r).await?;
            lot.push(r);
        }
        if n == 0 || lot.len() == LOT {
            on(std::mem::take(&mut lot), n == 0);
        }
    }
}
