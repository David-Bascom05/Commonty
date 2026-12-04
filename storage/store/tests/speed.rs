// The speed targets of docs/design/storage.md that one machine can measure,
// as checks: `nix build .#checks.x86_64-linux.storage-speed` runs them alone
// (they are ignored in the ordinary test run, which shares the machine with
// other tests). Machines differ, so each is checked against a yardstick
// measured on the same machine in the same run, with room for a busy machine:
// a check fails when the code got about twice as slow as it was, not when the
// machine is slow. Each measure is the best of several runs, taken three
// times; the spread is printed. BENCHMARKS.md has the numbers.
use commonty_storage::boxes::DirStore;
use commonty_storage::client::Client;
use commonty_storage::keys::{GenKeys, Keys};
use commonty_storage::{crypto, pipeline};
use rayon::prelude::*;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const MB: f64 = 1_000_000.0;

// what each speed was against its yardstick on the laptop BENCHMARKS.md
// names (2026-12-03); a check wants at least half of it
const SAVE_PER_SEAL: f64 = 0.10;
const READ_PER_RAW: f64 = 0.24;

fn size() -> usize {
    std::env::var("SPEED_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(256)
        * 1_000_000
}

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

fn best<T>(runs: usize, mut f: impl FnMut() -> T) -> Duration {
    (0..runs)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(f());
            t.elapsed()
        })
        .min()
        .unwrap_or_default()
}

fn mbps(bytes: usize, d: Duration) -> f64 {
    bytes as f64 / MB / d.as_secs_f64()
}

// three sittings of `f`, each its best of a few runs: the best and the worst
fn sittings(f: impl Fn() -> f64) -> (f64, f64) {
    let all: Vec<f64> = (0..3).map(|_| f()).collect();
    let hi = all.iter().cloned().fold(f64::MIN, f64::max);
    let lo = all.iter().cloned().fold(f64::MAX, f64::min);
    (hi, lo)
}

// the whole save path in memory: chunk, name, compress or not, seal, pad,
// pack into bundles, split 2+1, hash the pieces
fn whole_save(keys: &GenKeys, input: &[u8]) -> u64 {
    let none = |_: &[u8; 32]| false;
    let cuts = pipeline::cut(input);
    let ids = pipeline::name_chunks(&keys.naming, input, &cuts);
    let prepared = pipeline::prepare(&keys.data, input, &cuts, &ids, &none).unwrap();
    let mut packed: Vec<Vec<u8>> = vec![Vec::new()];
    for p in prepared {
        if packed
            .last()
            .is_some_and(|b| b.len() as u64 >= pipeline::BUNDLE_TARGET)
        {
            packed.push(Vec::new());
        }
        if let (Some(b), Some(s)) = (packed.last_mut(), p.sealed) {
            b.extend_from_slice(&s);
        }
    }
    packed
        .par_iter()
        .map(|b| pipeline::pieces(&[1u8; 32], b, 2, 1).unwrap().0)
        .sum::<u64>()
}

// the yardstick: the cipher alone over the same bytes, on every thread
fn seal_only(keys: &GenKeys, input: &[u8]) -> usize {
    input
        .par_chunks(1 << 20)
        .map(|c| crypto::seal(&keys.data, b"x", c).unwrap().len())
        .sum()
}

fn scratch() -> TempDir {
    TempDir::new().unwrap()
}

// "Encrypting and splitting: over 1 GB/s on a laptop: never the slow part",
// on data that does not compress
#[test]
#[ignore]
fn speed_encrypting_and_splitting() {
    let n = size();
    let keys = Keys::generate().unwrap().gen0();
    let input = data(n, 7);
    let (save, save_lo) = sittings(|| mbps(n, best(3, || whole_save(&keys, &input))));
    let (seal, _) = sittings(|| mbps(n, best(3, || seal_only(&keys, &input))));
    let want = SAVE_PER_SEAL / 2.0 * seal;
    println!(
        "encrypting and splitting: {save_lo:.0}-{save:.0} MB/s; the cipher alone {seal:.0} MB/s; \
         wanted {want:.0} MB/s (half of {SAVE_PER_SEAL} of the cipher); the 1 GB/s target {}",
        if save >= 1000.0 {
            "met"
        } else {
            "not met on this machine"
        }
    );
    assert!(
        save >= want,
        "encrypting and splitting {save:.0} MB/s is under {want:.0} MB/s"
    );
}

// "A file already on the device: disk speed": reading a saved file back
// through the client against a plain read of its sealed cache file
#[test]
#[ignore]
fn speed_a_file_on_the_device() {
    let n = size();
    let dir = scratch();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "speed").unwrap();
    c.put("movie.mkv", &data(n, 9)).unwrap();
    let cache = std::fs::read_dir(dir.path().join("dev/cache"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect::<Vec<_>>();
    let raw_len: usize = cache
        .iter()
        .map(|p| std::fs::metadata(p).unwrap().len() as usize)
        .sum();
    let (read, read_lo) = sittings(|| mbps(n, best(3, || c.get("movie.mkv").unwrap().len())));
    let (raw, _) = sittings(|| {
        mbps(
            raw_len,
            best(3, || {
                cache
                    .iter()
                    .map(|p| std::fs::read(p).unwrap().len())
                    .sum::<usize>()
            }),
        )
    });
    let want = READ_PER_RAW / 2.0 * raw;
    println!(
        "a file on the device: {read_lo:.0}-{read:.0} MB/s; a plain read of its cache {raw:.0} MB/s; wanted {want:.0} MB/s"
    );
    assert!(
        read >= want,
        "reading {read:.0} MB/s is under {want:.0} MB/s"
    );
}

// "Listing 10,000 files: under 100 ms, from the local index", and opening
// the index first (its log replayed) under the same
#[test]
#[ignore]
fn speed_listing_ten_thousand_files() {
    let dir = scratch();
    let (mut l, _) = Client::init(&dir.path().join("dev"), "list").unwrap();
    for i in 0..10_000 {
        l.put(
            &format!("photos/{:02}/img{i:05}.jpg", i % 50),
            format!("{i}").as_bytes(),
        )
        .unwrap();
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    // three sittings, each the best of five: the fastest and the slowest
    let three = |f: &dyn Fn() -> f64| {
        let all: Vec<f64> = (0..3).map(|_| f()).collect();
        let lo = all.iter().cloned().fold(f64::MAX, f64::min);
        let hi = all.iter().cloned().fold(f64::MIN, f64::max);
        (lo, hi)
    };
    let (list_lo, list_hi) = three(&|| ms(best(5, || l.list().len())));
    let (open_lo, open_hi) = three(&|| {
        ms(best(5, || {
            Client::open(&dir.path().join("dev")).unwrap().list().len()
        }))
    });
    println!(
        "listing 10,000 files: {list_lo:.2}-{list_hi:.2} ms; opening the index and listing {open_lo:.2}-{open_hi:.2} ms (target 100 ms)"
    );
    assert_eq!(l.list().len(), 10_000);
    assert!(list_hi < 100.0 && open_hi < 100.0);
}

// "A movie starting: under a second": the first 64 KB from the middle of a
// file, on a device that never saw it, from boxes on this disk (the network
// version is the storage-boxes VM test)
#[test]
#[ignore]
fn speed_a_movie_starting() {
    let n = size();
    let dir = scratch();
    let (mut c, recovery) = Client::init(&dir.path().join("dev"), "speed").unwrap();
    let mut stores = vec![];
    for i in 0..3 {
        let s = Arc::new(DirStore::create(&dir.path().join(format!("box{i}"))).unwrap());
        c.attach(
            i + 1,
            &format!("r{i}"),
            &format!("h{i}"),
            &format!("b{i}"),
            s.clone(),
        );
        stores.push(s);
    }
    let movie = data(n, 11);
    c.put("movie.mkv", &movie).unwrap();
    c.sync().unwrap();
    let mut worst = Duration::ZERO;
    for round in 0..3 {
        let mut r = Client::recover(
            &dir.path().join(format!("reader{round}")),
            "reader",
            &recovery,
        )
        .unwrap();
        for (i, s) in stores.iter().enumerate() {
            r.attach(
                i as u64 + 1,
                &format!("r{i}"),
                &format!("h{i}"),
                &format!("b{i}"),
                s.clone(),
            );
        }
        r.sync().unwrap();
        let at = n as u64 / 2 + round * 1_000_003;
        let t = Instant::now();
        let mut f = r.reader("movie.mkv").unwrap();
        f.seek(SeekFrom::Start(at)).unwrap();
        let mut buf = vec![0u8; 65536];
        f.read_exact(&mut buf).unwrap();
        let took = t.elapsed();
        assert_eq!(&buf[..], &movie[at as usize..at as usize + 65536]);
        worst = worst.max(took);
    }
    println!(
        "a movie starting (first 64 KB from the middle, new device): worst of 3 {:.2} ms (target 1000 ms)",
        worst.as_secs_f64() * 1000.0
    );
    assert!(worst < Duration::from_secs(1));
}
