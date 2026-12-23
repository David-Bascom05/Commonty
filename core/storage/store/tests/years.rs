//! What a box keeps of an account's recovery commits once their ninety days
//! are over: a real retention authority, the time and its signed evidence
//! simulated. Red on the code they were written against (2026-12-23): one
//! commit leaves a round however many are due, and certificates never do.
#![cfg(target_os = "linux")]
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::retention_rpc::{serve_listener, Disk};
use commonty_storage::time_evidence::fake;
use commonty_storage::{retention_lifecycle, Client};
use std::path::Path;
use std::sync::Arc;

const DAY: u64 = 86_400;
const START: u64 = 1_800_000_000;

struct World {
    client: Client,
    // the authority itself, and the box as the client asks it
    authority: Arc<DirStore>,
    seen: Arc<DirStore>,
    _dir: tempfile::TempDir,
}

fn serve(path: &Path) -> (Arc<DirStore>, Arc<DirStore>) {
    let authority = Arc::new(DirStore::create_local(path).unwrap().with_retention_policy(fake::policy(7)).unwrap());
    while !authority.reconcile_accounting().unwrap() {}
    let socket = path.with_extension("sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let served = authority.clone();
    std::thread::spawn(move || serve_listener(listener, vec![Some(Arc::new(Disk::new(served, 0)))]));
    (authority, Arc::new(DirStore::remote(path, &socket, 0)))
}

impl World {
    fn new() -> World {
        let dir = tempfile::TempDir::new().unwrap();
        let (authority, seen) = serve(&dir.path().join("box"));
        let (mut client, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
        client.set_recovery_time_policy(&fake::policy(7)).unwrap();
        client.attach(100, "eu", "home", "box", seen.clone());
        World { client, authority, seen, _dir: dir }
    }
    fn save(&mut self, n: usize) {
        self.client.put("diary", format!("page {n}").as_bytes()).unwrap();
        let r = self.client.sync().unwrap();
        assert!(r.flush.is_none(), "{r:?}");
        self.client.commit_recovery().unwrap();
    }
    // a round over every waiting task, the operators answering `now`
    fn round(&self, now: u64) -> usize {
        retention_lifecycle::poll_with(&self.authority, |_, nonce| Ok(fake::evidence(7, nonce, now))).unwrap().reclaimed
    }
    fn count(&self, prefix: &str) -> usize {
        self.seen.list(prefix).unwrap().len()
    }
}

// twelve saves of one day, all but the newest past their ninety days: a few
// rounds take them all, in whatever order the box lists them
#[test]
fn commits_past_their_ninety_days_leave_together() {
    let mut w = World::new();
    w.client.clock = Some(START);
    for i in 0..12 {
        w.save(i);
    }
    assert_eq!(w.count("recovery/commits/"), 12);
    w.round(START);
    for i in 0..3 {
        w.round(START + 100 * DAY + i * 3600);
    }
    assert_eq!(w.count("recovery/commits/"), 1, "commits left after three rounds, all but the newest due");
}

// a certificate says that its commit was admitted: it goes with it
#[test]
fn a_commits_certificates_leave_with_it() {
    let mut w = World::new();
    w.client.clock = Some(START);
    for i in 0..4 {
        w.save(i);
    }
    let each = w.count("recovery/certificates/") / 4;
    w.round(START);
    // enough rounds for one commit a round
    for i in 0..8 {
        w.round(START + 100 * DAY + i * 3600);
    }
    assert_eq!(w.count("recovery/commits/"), 1);
    assert_eq!(w.count("recovery/certificates/"), each, "certificates of commits that are gone");
}

// a year of an account in use, for whoever changes the format: what the box
// holds, printed. YEARS_SAVES a day, YEARS_DAYS of them
#[test]
#[ignore = "long: cargo test -p commonty-storage --test years -- --ignored --nocapture"]
fn a_year_of_saves() {
    let env = |n: &str, d: u64| std::env::var(n).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
    let (days, saves) = (env("YEARS_DAYS", 365), env("YEARS_SAVES", 1));
    let mut w = World::new();
    let mut n = 0;
    for day in 0..days {
        let now = START + day * DAY;
        w.client.clock = Some(now);
        for _ in 0..saves {
            w.save(n);
            n += 1;
        }
        w.round(now + 3600);
        if day % 30 == 0 || day + 1 == days {
            println!("day {day}, {n} saves: {} commits, {} certificates, {} bytes charged", w.count("recovery/commits/"), w.count("recovery/certificates/"), w.seen.charged_usage("").unwrap());
        }
    }
}
