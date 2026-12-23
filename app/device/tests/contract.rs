//! What the device promises the services built on it: it calls each
//! registered service once, in the order registered, and never the same
//! name twice; budgets leave out whom they are asked for; the app's ending
//! is one switch; the git site comes from the fleet
use commonty_app_device::hooks::{self, Service};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

static CALLS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
static BOXES: AtomicUsize = AtomicUsize::new(0);

struct One;
struct Two;

impl Service for One {
    fn forget(&self, _: &commonty_app_device::device::Device, _: u64) {}
    fn boxes_changed(&self) {
        CALLS.lock().unwrap().push("one");
        BOXES.fetch_add(1, Ordering::SeqCst);
    }
    fn update_ready(&self) -> Option<String> {
        None
    }
}

impl Service for Two {
    fn forget(&self, _: &commonty_app_device::device::Device, _: u64) {}
    fn boxes_changed(&self) {
        CALLS.lock().unwrap().push("two");
        BOXES.fetch_add(1, Ordering::SeqCst);
    }
    fn update_ready(&self) -> Option<String> {
        Some("9.9.9".into())
    }
}

// one test: the registry is the process's
#[test]
fn services_are_called_once_each_in_the_order_registered() {
    hooks::register("contract-one", &One);
    hooks::register("contract-two", &Two);
    hooks::register("contract-one", &Two);
    let names: Vec<&str> = hooks::services().into_iter().map(|(n, _)| n).filter(|n| n.starts_with("contract-")).collect();
    assert_eq!(names, ["contract-one", "contract-two"]);
    hooks::boxes_changed();
    assert_eq!(*CALLS.lock().unwrap(), ["one", "two"]);
    assert_eq!(BOXES.load(Ordering::SeqCst), 2);
    // the first service with a newer version says it
    assert_eq!(hooks::update_ready().as_deref(), Some("9.9.9"));

    assert!(!hooks::stopping());
    hooks::stop();
    assert!(hooks::stopping());
}

#[test]
fn the_git_site_is_the_fleets_without_a_trailing_slash() {
    let site = commonty_app_device::gitlocal::site();
    assert!(site.starts_with("https://"), "{site}");
    assert!(!site.ends_with('/'));
}

#[test]
fn a_part_of_a_video_says_where_it_starts_and_the_whole_length() {
    let p = commonty_app_device::played::Played { bytes: vec![1, 2, 3], start: 10, total: 100 };
    assert_eq!(p.start + p.bytes.len() as u64, 13);
    assert!(p.total >= p.start + p.bytes.len() as u64);
}
