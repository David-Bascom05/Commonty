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
//
// A family library's film (movies.md, A family library on a box) is in a
// shared space: the order carries that film's chunk keys and the space's
// reader key (space_file.rs), and every piece is asked of the boxes with the
// reader key, of this one's own disks too, so each asks the users Worker's
// gate as it does for any reader.
use crate::server::PieceServer;
use crate::wire::{Answer, Key, Op, Request, Status};
use commonty_storage_convert::{self as order, Kind, Order, Start};
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::{FileDeviceKey, KeySigner};
use commonty_storage::shared::{self, RefReader};
use commonty_storage::space_file::{Ask, SpaceFile};
use commonty_transport::{Conn, Kind as PeerKind};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufReader, BufWriter, ErrorKind, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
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

// every other box, each asked with what this key signs
pub type Others = Arc<dyn Fn(Arc<dyn KeySigner>) -> Vec<(Key, Arc<dyn PieceStore>)> + Send + Sync>;

// This box's own disk as another reader finds it: through its gate
fn gated(server: Arc<PieceServer>, me: Key, reader: Key) -> Ask {
    Arc::new(move |name, most| {
        let gate = server.shared_gate().ok_or(ErrorKind::PermissionDenied)?;
        let now = crate::wire::now();
        let req = Request { op: Op::Range, disk: 0, name: name.into(), a: 0, b: most, to: me, from: reader, time: now, nonce: [0; 16], body: Vec::new() };
        let Answer { status, body } = gate.answer(&req, server.store.as_ref(), now);
        match status {
            Status::Ok => Ok(body),
            Status::NotFound => Err(ErrorKind::NotFound.into()),
            _ => Err(std::io::Error::new(ErrorKind::PermissionDenied, String::from_utf8_lossy(&body).into_owned())),
        }
    })
}

pub struct Convert {
    pub me: Key,
    pub socket: PathBuf,
    pub servers: Vec<Arc<PieceServer>>,
    pub stores: Stores,
    others: Others,
    running: Mutex<BTreeMap<Key, usize>>,
    // nonces taken, with their order's time, for FRESH
    seen: Mutex<BTreeMap<[u8; 16], u64>>,
    reading: Arc<tokio::sync::Semaphore>,
}

impl Convert {
    pub fn new(me: Key, socket: PathBuf, servers: Vec<Arc<PieceServer>>, stores: Stores, others: Others) -> Arc<Convert> {
        Arc::new(Convert { me, socket, servers, stores, others, running: Mutex::new(BTreeMap::new()), seen: Mutex::new(BTreeMap::new()), reading: Arc::new(tokio::sync::Semaphore::new(READING)) })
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

    // the owner's own file: its chunks' lengths, and how one is read
    fn own_film(&self, o: &Order) -> Result<(Vec<u64>, ChunkRead), String> {
        let file = shared::decode(&o.file).map_err(|e| e.to_string())?;
        if file.signers.owner != o.owner {
            return Err("another owner's file".into());
        }
        shared::length(&file).map_err(|e| e.to_string())?;
        let lens = file.chunks.iter().map(|c| c.len).collect();
        let reader = RefReader::new(o.owner, (self.stores)(&o.owner));
        Ok((lens, Arc::new(move |i| reader.chunk_keyed(&file, i).map_err(|e| e.to_string()))))
    }

    // a shared space's file, read as any member reads it
    fn space_film(&self, o: &Order) -> Result<(Vec<u64>, ChunkRead), String> {
        let file = SpaceFile::decode(&o.file).map_err(|e| e.to_string())?;
        let signer = Arc::new(FileDeviceKey::from_secret(*file.reader));
        let mut boxes: Vec<(Key, Ask)> = Vec::new();
        // shared pieces go to a box's first disk
        if let Some(s) = self.servers.first() {
            boxes.push((self.me, gated(s.clone(), self.me, signer.public())));
        }
        boxes.extend((self.others)(signer).into_iter().map(|(k, s)| (k, Arc::new(move |name: &str, most| s.get_range(name, 0, most)) as Ask)));
        let lens = file.chunks.iter().map(|c| u64::from(c.size)).collect();
        Ok((lens, Arc::new(move |i| file.read(i, &boxes))))
    }

    // the conversion itself, on a plain thread: ranges asked by the converter
    // read from the stripes, pieces passed on until End or Fail
    fn run(&self, o: Order, tx: &tokio::sync::mpsc::Sender<(Kind, Vec<u8>)>) -> Result<(), String> {
        let (lens, read): (Vec<u64>, ChunkRead) = if o.space { self.space_film(&o)? } else { self.own_film(&o)? };
        let stored = lens.iter().try_fold(0u64, |a, b| a.checked_add(*b)).ok_or("a file too long")?;
        if o.total == 0 || o.skip.checked_add(o.total).is_none_or(|end| end > stored) {
            return Err("a video longer than its file".into());
        }
        let film = Film::new(lens, read);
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

// Opened chunks kept for one conversion, in bytes
const KEEP: usize = 24 << 20;
// read ahead of a run of reads, in bytes
const AHEAD: u64 = 8 << 20;
// chunks read at once from the boxes that hold them
const READERS: usize = 4;

// A conversion's film read by range from its chunks: each chunk opened
// once and kept while ffmpeg may come back to it (its probe reads the head
// twice and looks at the index at the end), and after a run of reads the
// chunks next opened before they are asked, several at once. Before, each
// range opened every chunk it touched again, one after another: from a
// resume point 15 chunk reads for 7 chunks before the first picture, 0.5
// to 1.4 s on a box (2026-12-19).
// The film's readers are joined when it goes, so the conversion's place
// (Admitted, dropped after run) is held until no read of it is left
struct Film {
    starts: Vec<u64>,
    total: u64,
    held: Arc<(Mutex<Held>, Condvar)>,
    readers: Vec<std::thread::JoinHandle<()>>,
}

// chunk i of the film, opened
type ChunkRead = Arc<dyn Fn(usize) -> Result<Vec<u8>, String> + Send + Sync>;

#[derive(Default)]
struct Held {
    got: HashMap<usize, Arc<Vec<u8>>>,
    // the kept chunks, the least lately read first
    used: VecDeque<usize>,
    bytes: usize,
    // queued or being read
    asked: HashSet<usize>,
    queue: VecDeque<usize>,
    failed: HashMap<usize, String>,
    last_end: u64,
    // bytes read in the run that ended at last_end
    run: u64,
    closed: bool,
}

impl Held {
    fn want(&mut self, i: usize, first: bool) {
        if self.got.contains_key(&i) || self.asked.contains(&i) {
            return;
        }
        self.asked.insert(i);
        if first { self.queue.push_front(i) } else { self.queue.push_back(i) }
    }
    fn drop_queue(&mut self) {
        for i in std::mem::take(&mut self.queue) {
            self.asked.remove(&i);
        }
    }
    fn touch(&mut self, i: usize) {
        if let Some(p) = self.used.iter().position(|x| *x == i) {
            self.used.remove(p);
        }
        self.used.push_back(i);
    }
}

impl Film {
    fn new(lens: Vec<u64>, read: ChunkRead) -> Film {
        let mut starts = Vec::with_capacity(lens.len());
        let mut total = 0u64;
        for len in &lens {
            starts.push(total);
            total += len;
        }
        let held: Arc<(Mutex<Held>, Condvar)> = Arc::default();
        let mut readers = Vec::new();
        for _ in 0..READERS.min(lens.len()) {
            let (held, read) = (held.clone(), read.clone());
            readers.push(std::thread::spawn(move || {
                let (lock, cv) = &*held;
                loop {
                    let mut h = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while h.queue.is_empty() && !h.closed {
                        h = cv.wait(h).unwrap_or_else(|e| e.into_inner());
                    }
                    let Some(i) = h.queue.pop_front().filter(|_| !h.closed) else { return };
                    drop(h);
                    let got = read(i);
                    let mut h = lock.lock().unwrap_or_else(|e| e.into_inner());
                    h.asked.remove(&i);
                    match got {
                        Ok(b) => {
                            h.bytes += b.len();
                            h.got.insert(i, Arc::new(b));
                            h.touch(i);
                        }
                        Err(e) => {
                            h.failed.insert(i, e);
                        }
                    }
                    cv.notify_all();
                }
            }));
        }
        Film { starts, total, held, readers }
    }

    fn index(&self, at: u64) -> usize {
        self.starts.partition_point(|s| *s <= at).saturating_sub(1)
    }

    // [at, at+len) of the film, cut at its end
    fn range(&self, at: u64, len: u64) -> Result<Vec<u8>, String> {
        let end = at.saturating_add(len).min(self.total);
        if at >= end {
            return Ok(Vec::new());
        }
        let (first, last) = (self.index(at), self.index(end - 1));
        let (lock, cv) = &*self.held;
        let mut h = lock.lock().unwrap_or_else(|e| e.into_inner());
        for i in (first..=last).rev() {
            h.want(i, true);
        }
        // a run of reads goes on where this one ends: read ahead of it as
        // far as it has come, up to AHEAD (a probe's jump reads no more)
        h.run = if h.last_end == at { h.run + (end - at) } else { end - at };
        if h.last_end == at {
            let mut i = last + 1;
            while i < self.starts.len() && self.starts[i] < end + h.run.min(AHEAD) {
                h.want(i, false);
                i += 1;
            }
        }
        h.last_end = end;
        cv.notify_all();
        let mut out = Vec::with_capacity((end - at) as usize);
        for (i, &start) in self.starts.iter().enumerate().take(last + 1).skip(first) {
            let chunk = loop {
                if let Some(b) = h.got.get(&i) {
                    break b.clone();
                }
                if let Some(e) = h.failed.remove(&i) {
                    // nothing more is read for a range that failed
                    h.drop_queue();
                    return Err(e);
                }
                h = cv.wait(h).unwrap_or_else(|e| e.into_inner());
            };
            h.touch(i);
            let from = (at.max(start) - start) as usize;
            let to = (end.min(start + chunk.len() as u64) - start) as usize;
            out.extend_from_slice(chunk.get(from..to).ok_or("a chunk shorter than named")?);
        }
        // the least lately read go past what is kept, never this range's
        while h.bytes > KEEP {
            let Some(p) = h.used.iter().position(|x| *x < first || *x > last) else { break };
            let Some(i) = h.used.remove(p) else { break };
            if let Some(b) = h.got.remove(&i) {
                h.bytes -= b.len();
            }
        }
        Ok(out)
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        let (lock, cv) = &*self.held;
        {
            let mut h = lock.lock().unwrap_or_else(|e| e.into_inner());
            h.closed = true;
            h.drop_queue();
        }
        cv.notify_all();
        // a read under way ends before the conversion's place is given back
        for r in self.readers.drain(..) {
            let _ = r.join();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // films opened and dropped one after another, each with reads queued
    // and under way: no read of a dropped film is left, so the reads at
    // once never pass one film's readers
    #[test]
    fn a_dropped_films_reads_are_over() {
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        for _ in 0..20 {
            let (n, m) = (now.clone(), most.clone());
            let read: ChunkRead = Arc::new(move |i| {
                let at = n.fetch_add(1, Ordering::SeqCst) + 1;
                m.fetch_max(at, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(20));
                n.fetch_sub(1, Ordering::SeqCst);
                Ok(vec![i as u8; 1 << 20])
            });
            let film = Film::new(vec![1 << 20; 64], read);
            // a run of reads: the chunks ahead are asked for too
            film.range(0, 1 << 20).unwrap();
            film.range(1 << 20, 4 << 20).unwrap();
            drop(film);
            assert_eq!(now.load(Ordering::SeqCst), 0, "a read of a dropped film was still under way");
        }
        assert!(most.load(Ordering::SeqCst) <= READERS, "{} reads at once", most.load(Ordering::SeqCst));
    }

    // a chunk that cannot be read fails its range, and nothing queued
    // behind it is read after
    #[test]
    fn a_failed_range_reads_no_more() {
        let reads = Arc::new(AtomicUsize::new(0));
        let r2 = reads.clone();
        let read: ChunkRead = Arc::new(move |i| {
            r2.fetch_add(1, Ordering::SeqCst);
            if i == 2 { Err("unreadable".into()) } else { std::thread::sleep(std::time::Duration::from_millis(5)); Ok(vec![0; 100]) }
        });
        let film = Film::new(vec![100; 40], read);
        film.range(0, 200).unwrap();
        assert!(film.range(200, 300).is_err());
        let h = film.held.0.lock().unwrap();
        assert!(h.queue.is_empty(), "reads left queued after a failure");
    }
}
