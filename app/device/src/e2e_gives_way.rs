//! The calls a client makes several at once give way as one alone does
//! (net.rs `Giving`): the questions of how much room each box has are made on
//! other threads, and take the pass with them

use crate::net::{Giving, Reach, promptly};
use crate::testing::*;
use commonty_storage::boxes::{MemStore, PieceStore, carried, carry_on};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

#[test]
fn asking_every_box_for_room_waits_for_none_that_someone_is_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let (laptop, slow) = with_slow_box(tmp.path());
    // two boxes, so that they are asked on threads other than this one
    let reach = Arc::new(crate::net::Reach::new(slow.clone()));
    laptop
        .with_client_mut(|c| {
            c.attach(PLACE + 1, "r2", "h2", "box2", reach);
            Ok(())
        })
        .unwrap();
    until_whole(&laptop);
    slow.hold();
    let (laptop, slow) = (&laptop, &slow);
    std::thread::scope(|scope| {
        let (done, answered) = std::sync::mpsc::channel();
        scope.spawn(move || {
            drop(done.send(laptop.with_client_mut(|c| {
                // someone waits for the client already
                let asks = Arc::new(Giving::default());
                asks.wait_begins();
                Ok(asks.within(|| c.places()))
            })))
        });
        let places = answered.recv_timeout(Duration::from_secs(30));
        slow.release();
        let places = places.expect("waited for the box").unwrap();
        assert!(places.len() == 2 && places.iter().all(|p| !p.up), "a box that was not asked is counted up: {places:?}");
    });
}

// a box that takes longer to say how much room it has than a person is kept
// waiting
struct Late(MemStore);

impl PieceStore for Late {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> { self.0.put(name, bytes) }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.0.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.0.exists(name) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.0.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.0.list(prefix) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> { self.0.list_page(prefix, after, limit) }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        std::thread::sleep(Duration::from_secs(3));
        Ok((1, 2))
    }
    fn free(&self) -> std::io::Result<u64> { self.space().map(|s| s.0) }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { Ok(vec![]) }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

#[test]
fn work_from_a_thread_with_no_pass_takes_none_from_the_thread_that_runs_it() {
    let reach = Arc::new(Reach::new(Arc::new(Late(MemStore::default()))));
    // one worker, so that what waits in the pool can only be run by it
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
    let (inside, is_inside) = channel();
    let (queued, is_queued) = channel();
    let (said, answer) = channel();
    pool.spawn(move || {
        promptly(|| {
            inside.send(()).unwrap();
            is_queued.recv().unwrap();
            // as a worker waiting for its own work does: it takes what waits
            rayon::yield_now();
        })
    });
    is_inside.recv().unwrap();
    // queued by a thread nobody waits on, its way taken along
    let way = carried();
    pool.spawn(move || said.send(carry_on(&way, || reach.space()).map_err(|e| e.to_string())).unwrap());
    queued.send(()).unwrap();
    assert_eq!(answer.recv_timeout(Duration::from_secs(30)).unwrap(), Ok((1, 2)), "asked as the thread that ran it would");
}
