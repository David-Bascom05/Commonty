// Converting a video for its owner (docs/design/movies.md, Playing): a
// device of an owner this box serves dials it on the movies ALPN and sends a
// signed order naming this box, the owner, a fresh time and the stored
// file's chunks with their own keys. The box reads the sealed bytes from the
// owner's stripes as any repair does, opens them with those keys in memory,
// and hands them by range to the converter service on its unix socket
// (core/movies/convert daemon), which holds no key and runs ffmpeg under
// systemd's sandboxing; what it makes goes back on the stream. Nothing is
// written to disk. The device chooses only boxes whose owners can already
// see the library (placement::choose); the box takes orders only from
// devices of the owner whose file it is.
use crate::film::Film;
use crate::server::PieceServer;
use crate::wire::Key;
use commonty_storage_convert::{self as order, Kind, Order, Start};
use commonty_storage::boxes::PieceStore;
use commonty_storage::shared::{self, RefReader};
use commonty_transport::{Conn, Kind as PeerKind};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub use commonty_storage_convert::ALPN;

// conversions at once on this box, and for one owner
pub const MOST: usize = 3;
pub const MOST_PER_OWNER: usize = 2;
// orders being read at once on this box, and on one connection: an order
// is read whole before its signature is checked, so only these many at once
pub const READING: usize = 8;
pub const READING_PER_CONN: usize = 2;
// pieces held between the converter and a slow device
const QUEUE: usize = 8;

// the owner's places, each its store scoped to the owner's space
pub type Stores = Arc<dyn Fn(&Key) -> HashMap<u64, Arc<dyn PieceStore>> + Send + Sync>;

pub struct Convert {
    pub me: Key,
    pub socket: PathBuf,
    pub servers: Vec<Arc<PieceServer>>,
    pub stores: Stores,
    running: Mutex<BTreeMap<Key, usize>>,
    // nonces taken, with their order's time, for FRESH
    seen: Mutex<BTreeMap<[u8; 16], u64>>,
    reading: Arc<tokio::sync::Semaphore>,
}

impl Convert {
    pub fn new(me: Key, socket: PathBuf, servers: Vec<Arc<PieceServer>>, stores: Stores) -> Arc<Convert> {
        Arc::new(Convert { me, socket, servers, stores, running: Mutex::new(BTreeMap::new()), seen: Mutex::new(BTreeMap::new()), reading: Arc::new(tokio::sync::Semaphore::new(READING)) })
    }

    // What an order's head names, checked before the rest is read: this
    // box, a device of the owner it names, and the device the connection
    // proved (None: no connection, as in tests)
    pub fn check_head(&self, head: &[u8], peer: Option<&Key>) -> Result<(), String> {
        let (to, owner, device) = order::head(head)?;
        if to != self.me {
            return Err("meant for another box".into());
        }
        if peer.is_some_and(|p| *p != device) {
            return Err("an order for another device".into());
        }
        if !self.servers.iter().any(|s| s.may_read(&owner, &device)) {
            return Err("not a device of that owner".into());
        }
        Ok(())
    }

    // An order this box takes now, or why not: meant for it, fresh, never
    // seen, signed by the device it names, a device of the owner it names,
    // and room for one more.
    pub fn check(&self, bytes: &[u8], now: u64) -> Result<Order, String> {
        self.check_head(bytes.get(..order::HEAD).ok_or("an order cut short")?, None)?;
        let (o, sig) = Order::decode(bytes)?;
        if o.at.abs_diff(now) > order::FRESH {
            return Err("an order not of now".into());
        }
        let vk = ed25519_dalek::VerifyingKey::from_bytes(&o.device).map_err(|_| "not a device key")?;
        vk.verify_strict(&o.signed_bytes(), &ed25519_dalek::Signature::from_bytes(&sig))
            .map_err(|_| "an order its device did not sign")?;
        commonty_storage_convert::demuxer(&o.container).ok_or("not a video container")?;
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.retain(|_, at| at.abs_diff(now) <= order::FRESH);
        if seen.insert(o.nonce, o.at).is_some() {
            return Err("an order already taken".into());
        }
        Ok(o)
    }

    // a place for the owner's conversion, held until the guard goes
    fn admit(self: &Arc<Self>, owner: Key) -> Result<Admitted, String> {
        let mut r = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if r.values().sum::<usize>() >= MOST || r.get(&owner).copied().unwrap_or(0) >= MOST_PER_OWNER {
            return Err("this box is converting all it can".into());
        }
        *r.entry(owner).or_default() += 1;
        Ok(Admitted { c: self.clone(), owner })
    }

    // every stream of a device's connection, one conversion each
    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != PeerKind::Device {
            conn.close("devices only");
            return;
        }
        let peer = conn.key().0;
        let mine = Arc::new(tokio::sync::Semaphore::new(READING_PER_CONN));
        while let Ok(s) = conn.accept().await {
            // a stream past the limits is dropped unread
            let Ok(here) = mine.clone().try_acquire_owned() else { continue };
            let Ok(all) = self.reading.clone().try_acquire_owned() else { continue };
            tokio::spawn(self.clone().one(s, peer, (here, all)));
        }
    }

    async fn one(self: Arc<Self>, mut s: commonty_transport::Stream, peer: Key, permits: (tokio::sync::OwnedSemaphorePermit, tokio::sync::OwnedSemaphorePermit)) {
        let mut bytes = vec![0u8; order::HEAD];
        let head = tokio::time::timeout(Duration::from_secs(10), s.recv.read_exact(&mut bytes)).await;
        if !matches!(head, Ok(Ok(_))) {
            return;
        }
        let me = self.clone();
        let b2 = bytes.clone();
        let ok = tokio::task::spawn_blocking(move || me.check_head(&b2, Some(&peer))).await;
        if !matches!(ok, Ok(Ok(()))) {
            return;
        }
        let read = tokio::time::timeout(
            Duration::from_secs(30),
            (&mut s.recv).take(order::MOST_ORDER as u64 + 4096).read_to_end(&mut bytes),
        )
        .await;
        drop(permits);
        if !matches!(read, Ok(Ok(_))) {
            return;
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(Kind, Vec<u8>)>(QUEUE);
        let me = self.clone();
        let work = tokio::task::spawn_blocking(move || {
            if let Err(e) = me.serve_order(&bytes, crate::wire::now(), &tx) {
                let _ = tx.blocking_send((Kind::Fail, e.into_bytes()));
            }
        });
        while let Some((k, b)) = rx.recv().await {
            let mut head = [0u8; 5];
            head[0] = k as u8;
            head[1..].copy_from_slice(&(b.len() as u32).to_be_bytes());
            if s.send.write_all(&head).await.is_err() || s.send.write_all(&b).await.is_err() {
                // the device went: the converter's socket closes with the work
                break;
            }
            if matches!(k, Kind::End | Kind::Fail) {
                break;
            }
        }
        drop(rx);
        let _ = s.send.shutdown().await;
        let _ = work.await;
    }

    // One order, checked, admitted and converted, on a plain thread: its
    // pieces, then End or Fail, sent on `tx`; an error before any is the
    // caller's to send.
    pub fn serve_order(self: &Arc<Self>, bytes: &[u8], now: u64, tx: &tokio::sync::mpsc::Sender<(Kind, Vec<u8>)>) -> Result<(), String> {
        let o = self.check(bytes, now)?;
        let _held = self.admit(o.owner)?;
        self.run(o, tx)
    }

    // the conversion itself, on a plain thread: ranges asked by the converter
    // read from the stripes, pieces passed on until End or Fail
    fn run(&self, o: Order, tx: &tokio::sync::mpsc::Sender<(Kind, Vec<u8>)>) -> Result<(), String> {
        let file = shared::decode(&o.file).map_err(|e| e.to_string())?;
        if file.signers.owner != o.owner {
            return Err("another owner's file".into());
        }
        let stored = shared::length(&file).map_err(|e| e.to_string())?;
        if o.total == 0 || o.skip.checked_add(o.total).is_none_or(|end| end > stored) {
            return Err("a video longer than its file".into());
        }
        let lens = file.chunks.iter().map(|c| c.len).collect();
        let reader = RefReader::new(o.owner, (self.stores)(&o.owner));
        let film = Film::new(lens, Arc::new(move |i| reader.chunk_keyed(&file, i).map_err(|e| e.to_string())));
        let sock = std::os::unix::net::UnixStream::connect(&self.socket).map_err(|e| format!("the converter: {e}"))?;
        let mut w = BufWriter::new(sock.try_clone().map_err(|e| e.to_string())?);
        let mut r = BufReader::new(sock);
        let (height, kbps) = commonty_storage_convert::asked(o.height, o.kbps);
        let start = Start { container: o.container.clone(), from_ms: o.from_ms, height, kbps, total: o.total, copy: o.copy, burn: o.burn };
        order::write_frame(&mut w, Kind::Start, &start.encode()).map_err(|e| e.to_string())?;
        loop {
            match order::read_frame(&mut r).map_err(|e| e.to_string())? {
                Some((Kind::Range, b)) => {
                    let (id, at, len) = order::parse_range(&b)?;
                    let len = len.min(order::MOST_RANGE).min(o.total.saturating_sub(at));
                    let answer = match film.range(o.skip + at, len) {
                        Ok(bytes) => order::write_frame(&mut w, Kind::Bytes, &order::with_id(id, &bytes)),
                        Err(e) => order::write_frame(&mut w, Kind::RangeFailed, &order::with_id(id, e.to_string().as_bytes())),
                    };
                    answer.map_err(|e| e.to_string())?;
                }
                Some((k @ (Kind::Piece | Kind::End | Kind::Fail), b)) => {
                    let last = k != Kind::Piece;
                    tx.blocking_send((k, b)).map_err(|_| "the device went".to_string())?;
                    if last {
                        let _ = w.flush();
                        return Ok(());
                    }
                }
                Some(_) => return Err("the converter said something else".into()),
                None => return Err("the converter stopped".into()),
            }
        }
    }
}

struct Admitted {
    c: Arc<Convert>,
    owner: Key,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        let mut r = self.c.running.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = r.get_mut(&self.owner) {
            *n -= 1;
            if *n == 0 {
                r.remove(&self.owner);
            }
        }
    }
}
