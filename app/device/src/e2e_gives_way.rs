//! The calls a client makes several at once give way as one alone does
//! (net.rs `Giving`): the questions of how much room each box has are made on
//! other threads, and take the pass with them

use crate::net::Giving;
use crate::testing::*;
use std::sync::Arc;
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
