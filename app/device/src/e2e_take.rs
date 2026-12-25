//! A large file taken in while the app is used: a save, a sync and a lock
//! each wait for one step of it at most
use crate::device::Device;
use crate::testing::*;
use commonty_app_core::lock::Why;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// `len` bytes made up as they are read: one block over and over, so however
/// long the stream is, little of it is stored
struct Stream {
    block: Vec<u8>,
    at: u64,
    len: u64,
}

impl Stream {
    fn new(len: u64) -> Stream {
        let mut block = vec![0u8; 1 << 20];
        blake3::Hasher::new().finalize_xof().fill(&mut block);
        Stream { block, at: 0, len }
    }
}

impl Read for Stream {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let from = (self.at % self.block.len() as u64) as usize;
        let n = out.len().min(self.block.len() - from).min((self.len - self.at) as usize);
        out[..n].copy_from_slice(&self.block[from..from + n]);
        self.at += n as u64;
        Ok(n)
    }
}

/// What a call says when it is served: the sync does it holding the client
type Served = Arc<dyn Fn() + Send + Sync>;
type Call = Box<dyn FnOnce(&Device, Served) + Send>;

/// Takes `len` bytes in, and at each step named in `calls` makes that call
/// from another thread while the step has the client. For each call that
/// says when it is served: the steps that ran from its asking until then
fn taken_in(d: &Device, len: u64, calls: Vec<(usize, Call)>) -> (Result<(), String>, Vec<usize>) {
    let steps = Arc::new(AtomicUsize::new(0));
    let after: Arc<std::sync::Mutex<Vec<usize>>> = Arc::default();
    let threads: Arc<std::sync::Mutex<Vec<std::thread::JoinHandle<()>>>> = Arc::default();
    let mut calls = calls;
    let (s, a, t, device) = (steps.clone(), after.clone(), threads.clone(), d.clone());
    *d.in_step.lock().unwrap() = Some(Box::new(move |_| {
        let step = s.fetch_add(1, Ordering::SeqCst);
        let Some(i) = calls.iter().position(|c| c.0 == step) else { return };
        let (_, call) = calls.remove(i);
        let waiting = device.waiting_for_client();
        let (s, a, d) = (s.clone(), a.clone(), device.clone());
        let thread = std::thread::spawn(move || {
            // the step it asked in is the first of those it waited for
            let served: Served = Arc::new(move || a.lock().unwrap().push(s.load(Ordering::SeqCst) - step));
            call(&d, served);
        });
        // until it waits for the client, or needed no wait
        while device.waiting_for_client() <= waiting && !thread.is_finished() {
            std::thread::yield_now();
        }
        t.lock().unwrap().push(thread);
    }));
    let out = d.take_file("film.mkv", &mut Stream::new(len));
    *d.in_step.lock().unwrap() = None;
    for t in threads.lock().unwrap().drain(..) {
        t.join().unwrap();
    }
    let after = after.lock().unwrap().clone();
    (out, after)
}

/// A device signed in, with one box; the world it is in kept alive
fn signed_in() -> (World, Device) {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = commonty_accounts_worker::local::serve(commonty_accounts_worker::service::Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let box_dir = tmp.path().join("box");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(commonty_app_authn::Fake::new("securityKey", [9; 32])), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = w.device("laptop");
    d.sign_in(&commonty_app_core::commands::SignIn::Hold { invite, name: "david".into() }).unwrap();
    d.test_sign_up(pin()).unwrap();
    d.test_add_box(&box_dir).unwrap();
    (w, d)
}

#[test]
fn a_save_a_sync_and_a_lock_wait_for_one_step_of_a_large_file() {
    let (_w, d) = signed_in();

    let calls: Vec<(usize, Call)> = vec![
        // a person's change, which waits for the client
        (
            3,
            Box::new(|d: &Device, served: Served| {
                d.with_client_mut(|c| {
                    served();
                    c.put("during.txt", b"saved while the film comes in").map(|_| ()).map_err(|e| e.to_string())
                })
                .unwrap()
            }),
        ),
        (
            20,
            Box::new(|d: &Device, served: Served| {
                d.with_client_away(|c| {
                    served();
                    c.sync().map(|_| ())
                })
                .expect("the client")
                .unwrap()
            }),
        ),
        // a screen's small save, which waits for nothing
        (60, Box::new(|d: &Device, _| d.save_file("later.txt", b"and after the sync").unwrap())),
    ];
    let (out, waited) = taken_in(&d, 4 << 30, calls);
    out.unwrap();
    assert_eq!(waited.len(), 2);
    assert!(waited.iter().all(|n| *n <= 1), "steps waited for: {waited:?}");
    let size = |name: &str| d.read_copy().unwrap().list().into_iter().find(|f| f.name == name).map(|f| f.size);
    assert_eq!(size("film.mkv"), Some(4 << 30));
    assert!(size("during.txt").is_some() && size("later.txt").is_some());

    // a lock: the step under way ends, then no more, and no file
    d.delete_for_test("film.mkv");
    let lock: Call = Box::new(|d: &Device, served: Served| {
        d.lock(Why::Asked);
        served();
    });
    let (out, waited) = taken_in(&d, 1 << 30, vec![(5, lock)]);
    assert!(out.unwrap_err().contains("locked"));
    assert!(waited.iter().all(|n| *n <= 1), "steps waited for: {waited:?}");
    d.unlock(Some(PIN)).unwrap();
    assert!(d.read_copy().unwrap().list().into_iter().all(|f| f.name != "film.mkv"), "half a file");
}

// A change or a sync woken as a step ends has not the client yet: the next
// step leaves it for them
#[test]
fn an_upload_lets_who_waits_for_the_client_go_first() {
    let (_w, d) = signed_in();
    for sync in [false, true] {
        let count = |by: isize| {
            let mut inner = d.inner();
            let n = if sync { &mut inner.syncs } else { &mut inner.writers };
            *n = n.wrapping_add_signed(by);
        };
        let steps = Arc::new(AtomicUsize::new(0));
        let s = steps.clone();
        *d.in_step.lock().unwrap() = Some(Box::new(move |_| {
            s.fetch_add(1, Ordering::SeqCst);
        }));
        count(1);
        let held_back = d.held_back.load(Ordering::SeqCst);
        let device = d.clone();
        let upload = std::thread::spawn(move || device.take_file("short.bin", &mut Stream::new(1 << 20)));
        while d.held_back.load(Ordering::SeqCst) == held_back && !upload.is_finished() {
            std::thread::yield_now();
        }
        assert_eq!(steps.load(Ordering::SeqCst), 0, "a step went before who waits (sync: {sync})");
        count(-1);
        d.wake_for_test();
        upload.join().unwrap().unwrap();
        assert!(steps.load(Ordering::SeqCst) > 0);
        *d.in_step.lock().unwrap() = None;
        d.delete_for_test("short.bin");
    }
}
