//! The two-devices test's world: the users, storage and mail services, three
//! boxes each in a network namespace of its own (a box's transport has one UDP
//! port, `commonty_storage_net::link::PORT`, and devices take no other), and
//! devices that are processes of their own (src/bin/two-devices-device.rs).
//!
//! Needs root (network namespaces), `ip`, node, openssl, ssh-keygen, and the
//! commands `commonty`, `commonty-storage-box`, `commonty-retention` and
//! `commonty-mail-box` built beside the test.
#![cfg(target_os = "linux")]

pub mod device;
pub mod fault;
pub mod world;

pub use device::Person;
pub use world::{World, WorldSpec};

use std::time::{Duration, Instant};

/// Ask until `check` answers, or fail saying what never happened. Every wait
/// in the stories is one of these: a reason and a bound
pub fn until<T>(what: &str, most: Duration, mut check: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + most;
    loop {
        if let Some(v) = check() {
            return v;
        }
        assert!(Instant::now() < end, "not within {} s: {what}", most.as_secs());
        std::thread::sleep(Duration::from_millis(200));
    }
}
