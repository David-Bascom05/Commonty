//! What home-loss protection costs, at any size: FILES (1,000 unless set) files
//! are saved, then one more at a time, and each device start reads again. The
//! table in docs/internal/storage-implementation.md is this test's output.
#![cfg(all(target_os = "linux", feature = "home-loss-protection"))]
#[path = "support/house.rs"]
mod house;
use commonty_storage::Client;
use house::{attach, boxes, House};
use std::time::Instant;
use tempfile::TempDir;

struct Cost {
    requests: u64,
    sent: u64,
    read: u64,
    grown: u64,
}

fn costs(all: &[House], f: impl FnOnce()) -> Cost {
    let held: u64 = all.iter().map(House::bytes).sum();
    all.iter().for_each(|b| drop(b.store.taken()));
    f();
    let mut cost = Cost { requests: 0, sent: 0, read: 0, grown: all.iter().map(House::bytes).sum::<u64>() - held };
    for (op, (n, bytes)) in all.iter().flat_map(|b| b.store.taken()) {
        cost.requests += n;
        *(if op == "put" { &mut cost.sent } else { &mut cost.read }) += bytes;
        if std::env::var_os("OPS").is_some() { eprintln!("   {op}: {n}, {bytes} bytes"); }
    }
    cost
}

fn at(homes: &[&str], files: usize) {
    let t = TempDir::new().unwrap();
    let all = boxes(t.path(), homes);
    let dir = t.path().join("laptop");
    let (mut c, _) = Client::init(&dir, "laptop").unwrap();
    attach(&mut c, &all);
    let began = Instant::now();
    for i in 0..files {
        c.put(&format!("folder{}/file{i}", i / 1000), format!("file {i}, no two alike").as_bytes()).unwrap();
    }
    // enough to tell reading the library from not reading it
    let mut big = vec![0; 8 << 20];
    blake3::Hasher::new().finalize_xof().fill(&mut big);
    c.put("big", &big).unwrap();
    eprintln!("{files} files put in {:?}", began.elapsed());
    let save = |c: &mut Client, what: &str| {
        let began = Instant::now();
        let cost = costs(&all, || {
            let r = c.sync().unwrap();
            assert_eq!(r.flush, None, "{what}");
        });
        eprintln!("{what}: {:?}, {} requests, {} bytes sent, {} read, {} more held", began.elapsed(), cost.requests, cost.sent, cost.read, cost.grown);
        cost
    };
    let first = save(&mut c, "the first save");
    // read back whole to be committed, checked and sampled, not once a file
    assert!(first.read < first.sent * 4, "{} read back of {} sent", first.read, first.sent);
    c.put("one more", b"one more").unwrap();
    save(&mut c, "one more");
    c.put("another", b"another").unwrap();
    let another = save(&mut c, "another");
    drop(c);
    let began = Instant::now();
    let mut c = Client::open(&dir).unwrap();
    attach(&mut c, &all);
    eprintln!("opened in {:?}", began.elapsed());
    c.put("after a restart", b"after a restart").unwrap();
    let after = save(&mut c, "after a restart");
    // a restart reads no more of the library again than a save without one
    assert!(after.read < another.read * 3 + (1 << 20), "{} read after a restart, {} before", after.read, another.read);
    // the recovery commit's own part is a few chunks; the rest is the catalog,
    // which is sent whole at each save with the protection or without it
    let catalog = std::fs::metadata(dir.join("catalog")).unwrap().len();
    assert!(another.sent / 3 < catalog * 3 / 2 + (1 << 20), "{} sent to each box, the catalog is {catalog}", another.sent / 3);
}

#[test]
fn a_save_costs_its_change_and_not_the_library() {
    let files = std::env::var("FILES").ok().and_then(|n| n.parse().ok()).unwrap_or(1_000);
    for homes in [["here"; 3], ["one", "two", "three"]] {
        eprintln!("homes: {homes:?}");
        at(&homes, files);
    }
}
