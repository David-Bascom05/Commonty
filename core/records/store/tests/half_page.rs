//! A disk that fills up in the middle of a page. In a program of its own: it
//! starts a process, which holds every lock this one holds until it runs, and
//! another test that opens a folder again just then would find it in use
#![cfg(target_os = "linux")]
mod once;

use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use once::Once;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");

fn keys(who: u8) -> Keys {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal")
}

fn open(dir: &Path, who: u8) -> Db {
    Db::open(dir, keys(who), Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}

fn sync(db: &mut Db, boxes: &[&dyn PieceStore], now: u64) {
    db.syncer().unwrap().sync_at(boxes, now).unwrap();
    db.refresh().unwrap();
}

/// So many days from now: a checkpoint reads the device's own clock
fn days(n: u64) -> u64 {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    now + n * 24 * 3600 * 1000
}

/// The disk filled up in the middle of a page, and has room again while the app
/// is still open: the pages written after that half are there when it is
/// opened again. The write really fails: this test runs itself once more under
/// a limit on how long a file may get, and lifts it later
#[test]
fn pages_written_after_half_a_page_are_kept() {
    const INSIDE: &str = "HUNT_HALF_A_PAGE";
    if std::env::var_os(INSIDE).is_none() {
        // a write over the limit fails, where the signal is not heard
        let out = std::process::Command::new("sh")
            .args(["-c", "trap '' XFSZ; exec \"$0\" --exact pages_written_after_half_a_page_are_kept --nocapture"])
            .arg(std::env::current_exe().unwrap())
            .env(INSIDE, "1")
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&said));
        return;
    }
    let limit = |to: &str| {
        let done = std::process::Command::new("prlimit").args([format!("--pid={}", std::process::id()), format!("--fsize={to}:")]).status();
        assert!(done.unwrap().success(), "no limit set");
    };
    let d = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&d.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let home = d.path().join("a");
    let mut a = open(&home, 11);
    let mut taken = 0;
    let mut write = |a: &mut Db| {
        let done = a.edit(&T, |e| {
            let id = e.new_record();
            e.put(id, A, format!("note {taken} {}", "n".repeat(1500)));
        });
        taken += usize::from(done.is_ok());
    };
    for _ in 0..60 {
        write(&mut a);
    }
    a.checkpoint(&boxes).unwrap();
    sync(&mut a, &boxes, days(1));
    let long = || fs::metadata(home.join("pages")).unwrap().len();
    let full = long() + 1700;
    for _ in 0..20 {
        write(&mut a);
    }
    limit(&full.to_string());
    // pages are written for a checkpoint
    let _ = a.checkpoint(&boxes);
    assert!(long() <= full, "no limit");
    limit("unlimited");
    for _ in 0..60 {
        write(&mut a);
    }
    a.checkpoint(&boxes).unwrap();
    sync(&mut a, &boxes, days(1));
    assert!(long() > full, "no page came after it");
    drop(a);
    let again = Db::open(&home, keys(11), Box::new(|_| Standing::Now), Indexes::default());
    // the read copy shows them at once; the store itself is what counts
    let shown = again.and_then(|a| a.store().map(|_| a.list(&T, 900).len())).map_err(|e| e.to_string());
    if shown.is_err() {
        let (mut back, how) = Db::recover(&home, keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
        let first = back.list(&T, 900).len();
        sync(&mut back, &boxes, days(1));
        panic!("of {taken} notes: {shown:?}; recovered {first}, after a sync {}, {how:?}", back.list(&T, 900).len());
    }
    assert_eq!(shown, Ok(taken));
}
