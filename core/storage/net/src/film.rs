//! A stored film read by range (docs/design/movies.md, Playing): by a box that
//! converts it (convert.rs), and by a TV that plays it (tv_watch.rs).
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

// Opened chunks kept of one film, in bytes
const KEEP: usize = 24 << 20;
// read ahead of a run of reads, in bytes
const AHEAD: u64 = 8 << 20;
// chunks read at once from the boxes that hold them
const READERS: usize = 4;

/// A film read by range from its chunks: each chunk opened once and kept
/// while its reader may come back to it (a probe reads the head twice and
/// looks at the index at the end), and after a run of reads the chunks next
/// opened before they are asked, several at once. Before, each range opened
/// every chunk it touched again, one after another: from a resume point 15
/// chunk reads for 7 chunks before the first picture, 0.5 to 1.4 s on a box
/// (2026-12-19).
///
/// Several may read one film at once. Its reading threads are joined when it
/// goes, so whoever holds a place for them (convert.rs, Admitted) gives it
/// back only once no read of it is left.
pub struct Film {
    starts: Vec<u64>,
    total: u64,
    held: Arc<(Mutex<Held>, Condvar)>,
    readers: Vec<std::thread::JoinHandle<()>>,
}

/// Chunk `i` of the film, opened.
pub type ChunkRead = Arc<dyn Fn(usize) -> Result<Vec<u8>, String> + Send + Sync>;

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
    pub fn new(lens: Vec<u64>, read: ChunkRead) -> Film {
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

    /// `[at, at+len)` of the film, cut at its end.
    pub fn range(&self, at: u64, len: u64) -> Result<Vec<u8>, String> {
        let end = at.saturating_add(len).min(self.total);
        if at >= end {
            return Ok(Vec::new());
        }
        let (first, last) = (self.index(at), self.index(end - 1));
        let (lock, cv) = &*self.held;
        let mut h = lock.lock().unwrap_or_else(|e| e.into_inner());
        // being read since before they were needed: one of these that fails is
        // asked again, as the network may be back since it was begun
        let mut early: HashSet<usize> = (first..=last).filter(|i| h.asked.contains(i) && !h.queue.contains(i)).collect();
        for i in (first..=last).rev() {
            // one read ahead that failed is asked again now that it is needed
            h.failed.remove(&i);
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
                if let Some(e) = h.failed.remove(&i).filter(|_| !early.remove(&i)) {
                    // nothing more is read for a range that failed; another
                    // that waits for what was queued asks again
                    h.drop_queue();
                    cv.notify_all();
                    return Err(e);
                }
                if !h.asked.contains(&i) {
                    h.want(i, true);
                    cv.notify_all();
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
        // a read under way ends before its place is given back
        for r in self.readers.drain(..) {
            let _ = r.join();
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

    // what failed while it was read ahead is asked again when it is played: a
    // short loss of the network behind the picture stops no film
    #[test]
    fn a_read_ahead_that_failed_is_tried_again() {
        let down = Arc::new(AtomicUsize::new(1));
        let d = down.clone();
        let read: ChunkRead = Arc::new(move |i| if i >= 3 && d.load(Ordering::SeqCst) == 1 { Err("no network".into()) } else { Ok(vec![i as u8; 100]) });
        let film = Film::new(vec![100; 10], read);
        film.range(0, 200).unwrap();
        film.range(200, 100).unwrap();
        while film.held.0.lock().unwrap().failed.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        down.store(0, Ordering::SeqCst);
        assert_eq!(film.range(300, 100).unwrap(), vec![3; 100]);
    }

    // the same where the read ahead fails only once the player waits for it
    #[test]
    fn a_read_ahead_that_fails_while_it_is_waited_for_is_tried_again() {
        let (fail, failing) = std::sync::mpsc::channel::<()>();
        let failing = Mutex::new(Some(failing));
        let read: ChunkRead = Arc::new(move |i| {
            if i == 3 {
                if let Some(f) = failing.lock().unwrap().take() {
                    f.recv().unwrap();
                    return Err("no network".into());
                }
            }
            Ok(vec![i as u8; 100])
        });
        let film = Arc::new(Film::new(vec![100; 10], read));
        film.range(0, 200).unwrap();
        film.range(200, 100).unwrap();
        let until = |there: &dyn Fn(&Held) -> bool| while !there(&film.held.0.lock().unwrap()) { std::thread::yield_now() };
        until(&|h| h.asked.contains(&3) && !h.queue.contains(&3));
        let playing = { let film = film.clone(); std::thread::spawn(move || film.range(300, 100)) };
        until(&|h| h.last_end == 400);
        fail.send(()).unwrap();
        assert_eq!(playing.join().unwrap().unwrap(), vec![3; 100]);
    }

    // a TV's player asks for several ranges at once: one that fails takes the
    // others' chunks out of the queue, and they still get them
    #[test]
    fn a_failed_range_holds_up_no_other() {
        let read: ChunkRead = Arc::new(|i| {
            if i == 0 { return Err("unreadable".into()) }
            std::thread::sleep(std::time::Duration::from_millis(30));
            Ok(vec![i as u8; 100])
        });
        let film = Arc::new(Film::new(vec![100; 40], read));
        let (tx, rx) = std::sync::mpsc::channel();
        let good = film.clone();
        std::thread::spawn(move || tx.send(good.range(1000, 2000).map(|b| b.len())));
        // its first chunks are being read and the rest wait their turn
        while film.held.0.lock().unwrap().queue.is_empty() {
            std::thread::yield_now();
        }
        assert!(film.range(0, 100).is_err());
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).expect("it waits for ever"), Ok(2000));
    }
}
