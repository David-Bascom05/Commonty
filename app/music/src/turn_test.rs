//! The made-up devices of Music's tests. The player, the open libraries and
//! the speaker played to are one for the process, and a lock or an unlock of
//! any device reaches them: whoever has a device is alone with them, from the
//! moment it is made until it is gone. So this is the only file that makes
//! one (the test below), and nobody has to think of the turn.
use commonty_app_device::device::Device;
use commonty_app_device::testing;
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;

pub(crate) use testing::*;

/// The test whose turn it is, by its thread, and how much of the turn is out:
/// a test's several devices share it
static NOW: Mutex<Option<(ThreadId, usize)>> = Mutex::new(None);
static OVER: Condvar = Condvar::new();

struct Turn;
impl Turn {
    fn take() -> Turn {
        let me = std::thread::current().id();
        let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &mut *now {
                Some((who, out)) if *who == me => { *out += 1; return Turn; }
                Some(_) => now = OVER.wait(now).unwrap_or_else(|e| e.into_inner()),
                None => break,
            }
        }
        *now = Some((me, 1));
        crate::music::tests::no_player();
        Turn
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, out)) = &mut *now {
            *out -= 1;
            if *out == 0 { *now = None; OVER.notify_one(); }
        }
    }
}

/// What makes devices or is one, and the turn, which goes last
pub(crate) struct Alone<T> { it: T, _turn: Turn }
impl<T> Deref for Alone<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.it }
}
impl<T> DerefMut for Alone<T> {
    fn deref_mut(&mut self) -> &mut T { &mut self.it }
}
impl<T> Alone<T> {
    /// What ends it, in the same turn
    pub(crate) fn end(self, how: impl FnOnce(T)) { how(self.it) }
}
fn with_turn<T>(make: impl FnOnce() -> T) -> Alone<T> {
    let turn = Turn::take();
    Alone { it: make(), _turn: turn }
}

/// A device signed in, in `dir`
pub(crate) fn alone(dir: &Path) -> Alone<Device> { with_turn(|| testing::alone(dir)) }
/// The device of `dir`, as after a restart
pub(crate) fn again(dir: &Path) -> Alone<Device> { with_turn(|| testing::again(dir)) }
/// A device signed in, in `dir`, with a box that can be slow or gone
#[cfg(target_os = "linux")]
pub(crate) fn with_slow_box(dir: &Path) -> (Alone<Device>, std::sync::Arc<Slow>) {
    let turn = Turn::take();
    let (it, slow) = testing::with_slow_box(dir);
    (Alone { it, _turn: turn }, slow)
}
/// A device of these parts, not signed in
pub(crate) fn with_parts(dir: &Path, keys: Box<commonty_app_keystore::FileStore>, config: commonty_app_device::signin::Config) -> Alone<Device> {
    with_turn(|| Device::with_parts(dir, keys, config, None, None))
}
/// The device's own two tests of an app's writes, which make their devices themselves
#[cfg(unix)]
pub(crate) fn ended_at_every_step(before: &dyn Fn(&Device), change: testing::Change, shows: &(dyn Fn(&Device) -> String + Sync)) {
    let _turn = Turn::take();
    testing::ended_at_every_step(before, change, shows);
}
#[cfg(unix)]
pub(crate) fn a_copy_stays_beside_a_write(name: &str, other: &str, put: testing::Put, get: testing::Get) {
    let _turn = Turn::take();
    testing::a_copy_stays_beside_a_write("music", name, other, put, get);
}
/// Several devices of one account
pub(crate) fn world(make: impl FnOnce() -> World) -> Alone<World> { with_turn(make) }
/// A member's two devices and the door that opens their links
pub(crate) fn world_of_links() -> Alone<links::LinkWorld> { with_turn(links::world) }

#[test]
fn only_this_file_makes_the_tests_devices() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut dirs = vec![src];
    while let Some(d) = dirs.pop() {
        for f in std::fs::read_dir(d).unwrap() {
            let f = f.unwrap().path();
            if f.is_dir() { dirs.push(f); continue; }
            if f.extension().is_none_or(|e| e != "rs") || f.file_name().is_some_and(|n| n == "turn_test.rs") { continue; }
            let text = std::fs::read_to_string(&f).unwrap();
            for made in ["commonty_app_device::testing", "Device::new(", "Device::open(", "Device::with_parts("] {
                assert!(!text.contains(made), "{} uses {made}: a test's device comes from turn_test.rs, with the turn", f.display());
            }
        }
    }
}

#[test]
fn a_device_has_the_turn_to_itself_until_it_is_gone() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (one, two) = (alone(a.path()), alone(b.path()));
    let (there, came) = std::sync::mpsc::channel();
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().to_path_buf();
    let other = std::thread::spawn(move || { let _d = alone(&at); there.send(()).unwrap(); });
    let soon = std::time::Duration::from_millis(100);
    assert!(came.recv_timeout(soon).is_err());
    drop(one);
    assert!(came.recv_timeout(soon).is_err(), "the second is there still");
    drop(two);
    came.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
    other.join().unwrap();
}
