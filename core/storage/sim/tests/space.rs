//! Space used returns to what the files need. The real client over three boxes:
//! files saved, saved over and deleted for a while, a keep-for rule, then
//! history thinned and space collected. A bundle is repacked only when under
//! half of it is wanted, so the boxes may hold up to twice what the live files
//! take, and no more; and every live file still reads back.
use commonty_sim::{gate_seeds, Rng};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::Client;
use commonty_storage_core::history::Policy;
use std::collections::BTreeMap;
use std::sync::Arc;

const DAY: u64 = 86_400;

fn run(seed: u64) {
    let mut r = Rng(seed);
    let shm = std::path::Path::new("/dev/shm");
    let t = if shm.is_dir() { tempfile::tempdir_in(shm) } else { tempfile::tempdir() }.unwrap();
    let dir = t.path().join("client");
    let (mut c, _) = Client::init(&dir, "sim").unwrap();
    let boxes: Vec<_> = (0..3)
        .map(|i| {
            let s = Arc::new(MemStore::new(1 << 40));
            c.attach(i + 1, "r", &format!("h{i}"), &format!("b{i}"), s.clone());
            s
        })
        .collect();
    c.set_keep("/", Policy::KeepFor { secs: 30 * DAY }).unwrap();
    let mut now = 1_800_000_000;
    c.clock = Some(now);
    let mut live: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let pieces = || -> u64 {
        boxes.iter().map(|b| b.list("pieces/").unwrap().iter().map(|n| b.get(n).unwrap().len() as u64).sum::<u64>()).sum()
    };
    for round in 0..3 + r.below(4) {
        for _ in 0..1 + r.below(12) {
            let name = r.below(12);
            if r.chance(25) && live.contains_key(&name) {
                c.delete(&format!("f{name}")).unwrap();
                live.remove(&name);
            } else {
                let len = 1 + r.below(300_000) as usize;
                let data: Vec<u8> = (0..len).map(|_| r.next_u64() as u8).collect();
                c.put(&format!("f{name}"), &data).unwrap();
                live.insert(name, data);
            }
        }
        c.sync().unwrap();
        now += DAY * (1 + round);
        c.clock = Some(now);
    }
    let before = pieces();
    for _ in 0..3 {
        now += 400 * DAY;
        c.clock = Some(now);
        c.thin_history().unwrap();
        c.gc().unwrap();
    }
    // two data pieces and a spare; each piece has a header
    let need: u64 = live.values().map(|d| d.len() as u64).sum::<u64>() * 3 / 2;
    let after = pieces();
    assert!(after <= need * 2 + 64 * 1024, "seed {seed}: {after} bytes on the boxes, {need} needed ({before} before)");
    for sub in ["cache", "keep"] {
        let _ = std::fs::remove_dir_all(dir.join(sub));
    }
    for (name, data) in &live {
        assert!(c.get(&format!("f{name}")).unwrap() == *data, "seed {seed}: f{name}");
    }
}

#[test]
fn space_comes_back_to_what_the_live_files_need() {
    for seeds in gate_seeds(20) {
        seeds.for_each(run);
    }
}
