//! A server's worlds, looked for and written beside a box that takes the call
//! and says nothing: done at once
use crate::games::{Live, Source};
use crate::games_worlds::index_path;
use commonty_app_device::testing::{let_go, until_whole, with_slow_box};
use std::time::Duration;

#[test]
fn a_servers_worlds_are_kept_beside_a_silent_box() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(tmp.path());
    let name = index_path("00000000000000a1");
    Live::new(&d).store_write(&name, b"{}").unwrap();
    until_whole(&d);
    assert!(let_go(&d.dir) > 0);
    slow.hold();
    let (tell, told) = std::sync::mpsc::channel();
    let (at, path) = (d.clone(), name.clone());
    std::thread::spawn(move || {
        let live = Live::new(&at);
        let before = live.store_here(&path);
        let wrote = live.store_write(&path, b"{ }");
        let _ = tell.send((before, wrote, live.store_here(&path), live.store_here("games/none")));
    });
    let done = told.recv_timeout(Duration::from_millis(500));
    slow.release();
    assert_eq!(done.expect("it waits for the box"), (false, Ok(()), true, true));
    assert_eq!(Live::new(&d).store_read(&name), Ok(Some(b"{ }".to_vec())));
}
