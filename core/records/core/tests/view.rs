//! The read copy answers as the cells do, through changes laid over it,
//! against the obvious way of answering; and its budgets.
use commonty_records::replica::set;
use commonty_records::view::{build, record, Declared, View};
use commonty_records::{Cells, Kind, LogId, OpRef, Seal};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Plain;
impl Seal for Plain {
    fn list_keys(&self) -> commonty_records::ListKeys {
        commonty_records::ListKeys { seal: [3; 32], cut: [4; 32] }
    }

    fn seal(&self, log: &LogId, n: u64, plain: &[u8]) -> Vec<u8> {
        // bound to its number, so a page read under the wrong one does not open
        let mut out = plain.to_vec();
        out.extend_from_slice(&log[..8]);
        out.extend_from_slice(&n.to_le_bytes());
        out
    }
    fn open(&self, _: &LogId, n: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        let (plain, tag) = sealed.split_at_checked(sealed.len().checked_sub(8)?)?;
        (tag == n.to_le_bytes()).then(|| plain[..plain.len() - 8].to_vec())
    }
    fn seal_local(&self, plain: &[u8]) -> Vec<u8> {
        plain.to_vec()
    }
    fn open_local(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        Some(sealed.to_vec())
    }
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n.max(1)
    }
}

const TITLES: [&str; 8] = ["Buy milk", "buy bread", "Call Ada", "北京大学", "大学生活", "東京タワー", "milkshake recipe", "한국어 공부"];
const FOLDERS: [&str; 4] = ["inbox", "work", "home", "old"];

fn id(i: u64) -> [u8; 16] {
    commonty_records::hash(&i.to_le_bytes())[..16].try_into().unwrap()
}
fn write(cells: &mut Cells, num: u64, rid: [u8; 16], field: &str, value: &[u8]) {
    let op = set("notes", rid, field, Kind::Latest, b"", Some(value));
    cells.apply(&op, num, OpRef { log: [1; 16], n: num, index: 0 });
}
fn declared() -> Declared {
    Declared { by_value: vec![("notes".into(), "folder".into())], words: vec![("notes".into(), "title".into())] }
}
fn filled(n: u64, r: &mut Rng) -> Cells {
    let mut cells = Cells::default();
    for i in 0..n {
        write(&mut cells, i + 1, id(i), "title", TITLES[r.below(8) as usize].as_bytes());
        write(&mut cells, i + 1, id(i), "folder", FOLDERS[r.below(4) as usize].as_bytes());
        write(&mut cells, i + 1, id(i), "size", &r.below(1000).to_le_bytes());
    }
    cells
}

/// The answers, the obvious way
fn brute(cells: &Cells, n: u64, keep: impl Fn(&commonty_records::view::Record) -> bool) -> Vec<[u8; 16]> {
    let mut out: Vec<_> = (0..n).map(id).filter(|i| record(cells, "notes", i).is_some_and(|r| keep(&r))).collect();
    out.sort_unstable();
    out
}

fn same(view: &View<Plain>, cells: &Cells, n: u64) {
    assert_eq!(view.list("notes", usize::MAX), brute(cells, n, |_| true));
    for folder in FOLDERS.iter().chain(&["none"]) {
        assert_eq!(view.find("notes", "folder", folder.as_bytes()), brute(cells, n, |r| r.get("folder").is_some_and(|v| v == folder.as_bytes())), "{folder}");
    }
    assert_eq!(view.scan("notes", "title", |t| t.ends_with(b"Ada")), brute(cells, n, |r| r.get("title").is_some_and(|t| t.ends_with(b"Ada"))));
    for (query, hits) in [("milk", &[0, 6][..]), ("BUY br", &[1]), ("大学", &[3, 4]), ("学", &[3, 4]), ("タワ", &[5]), ("공부", &[7]), ("zz", &[])] {
        let want = brute(cells, n, |r| r.get("title").is_some_and(|t| hits.iter().any(|h| TITLES[*h].as_bytes() == &t[..])));
        assert_eq!(view.search("notes", query), want, "{query}");
    }
    for i in (0..n).step_by(97) {
        assert_eq!(view.get("notes", &id(i), "title"), record(cells, "notes", &id(i)).and_then(|r| r.get("title").cloned()));
    }
}

#[test]
fn answers_as_the_cells_do_through_changes() {
    for seed in 0..40 {
        let mut r = Rng(seed);
        // past one page now and then
        let n = if seed % 13 == 0 { 9000 } else { r.below(60) };
        let mut cells = filled(n, &mut r);
        let mut view = View::open(build(&cells, &declared(), &Plain), declared(), Plain).unwrap();
        same(&view, &cells, n);
        let total = n + 5;
        for step in 0..30 {
            let i = r.below(total);
            match r.below(3) {
                0 => write(&mut cells, 100_000 + step, id(i), "deleted", &[1]),
                1 => write(&mut cells, 100_000 + step, id(i), "folder", FOLDERS[r.below(4) as usize].as_bytes()),
                _ => write(&mut cells, 100_000 + step, id(i), "title", TITLES[r.below(8) as usize].as_bytes()),
            }
            view.changed(&cells, "notes", id(i));
        }
        same(&view, &cells, total);
    }
}

#[test]
fn a_damaged_page_is_said() {
    let image = build(&filled(50, &mut Rng(2)), &declared(), &Plain);
    let mut bad = image.clone();
    *bad.last_mut().unwrap() ^= 1;
    let view = View::open(bad, declared(), Plain).unwrap();
    assert!(!view.damaged());
    view.search("notes", "milk");
    assert!(view.damaged());
}

#[test]
fn hostile_images_open_to_nothing_or_something_harmless() {
    let mut r = Rng(5);
    let image = build(&filled(50, &mut r), &declared(), &Plain);
    for _ in 0..3000 {
        let mut bad = image.clone();
        let at = r.below(bad.len() as u64) as usize;
        match r.below(3) {
            0 => bad[at] ^= 1 << r.below(8),
            1 => bad.truncate(at),
            _ => drop(bad.splice(at..at, [0xff; 5])),
        }
        if let Some(view) = View::open(bad, declared(), Plain) {
            view.list("notes", 100);
            view.find("notes", "folder", b"work");
            view.search("notes", "milk 大学");
            view.scan("notes", "title", |_| true);
            view.get("notes", &id(1), "title");
        }
    }
}

fn within(what: &str, budget: Duration, took: Duration) {
    println!("{what}: {took:?} of {budget:?}");
    assert!(took <= budget, "{what} took {took:?}, over {budget:?}");
}

/// 100,000 records, at a quarter of the phone's budgets
#[test]
#[cfg_attr(debug_assertions, ignore = "release only")]
fn a_hundred_thousand_records() {
    let cells = filled(100_000, &mut Rng(1));
    let image = build(&cells, &declared(), &Plain);
    println!("image: {} bytes", image.len());
    let copy = image.clone();
    let start = Instant::now();
    let view = View::open(copy, declared(), Plain).unwrap();
    let first: Vec<_> = view.list("notes", 50).iter().map(|i| view.get("notes", i, "title")).collect();
    within("open and first list", Duration::from_micros(12_500), start.elapsed());
    assert_eq!(first.len(), 50);
    let start = Instant::now();
    let found = view.find("notes", "folder", b"work");
    // a quarter of the index: the list a screen shows, not one record
    println!("{} found through the index", found.len());
    within("query through an index", Duration::from_micros(1_250), start.elapsed());
    let fresh = View::open(image, declared(), Plain).unwrap();
    let start = Instant::now();
    let big = fresh.scan("notes", "size", |v| v.try_into().is_ok_and(|b| u64::from_le_bytes(b) < 10));
    within("query without an index", Duration::from_micros(12_500), start.elapsed());
    assert!(!big.is_empty());
}
