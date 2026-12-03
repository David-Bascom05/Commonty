// The speed targets of docs/design/storage.md, measured. Plain timings, best of
// a few runs: `cargo bench -p commonty-storage`. Results go in BENCHMARKS.md.
use commonty_storage::boxes::DirStore;
use commonty_storage::client::Client;
use commonty_storage::keys::{GenKeys, Keys};
use commonty_storage::{crypto, erasure, pipeline};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const MB: f64 = 1_000_000.0;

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

// log-like text: compresses about fivefold
fn text(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    let mut out = Vec::with_capacity(len + 80);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(
            format!(
                "2026-12-03 12:{:02}:{:02} box{} served piece {:x} in {} ms\n",
                s % 60,
                (s >> 8) % 60,
                (s >> 16) % 9,
                s >> 40,
                (s >> 24) % 300
            )
            .as_bytes(),
        );
    }
    out.truncate(len);
    out
}

fn whole_save(keys: &GenKeys, input: &[u8]) -> (u64, u64) {
    use rayon::prelude::*;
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
    let stored = packed.iter().map(|b| b.len() as u64).sum();
    let pieces = packed
        .par_iter()
        .map(|b| pipeline::pieces(&[1u8; 32], b, 2, 1).unwrap().0)
        .sum::<u64>();
    (stored, pieces)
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

fn rate(bytes: usize, d: Duration) -> String {
    format!("{:>8.0} MB/s", bytes as f64 / MB / d.as_secs_f64())
}

fn scratch() -> TempDir {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/bench-scratch");
    std::fs::create_dir_all(&base).unwrap();
    TempDir::new_in(base).unwrap()
}

fn main() {
    let size: usize = std::env::var("BENCH_MB")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(512)
        * 1_000_000;
    let threads = rayon::current_num_threads();
    println!("data {} MB, {threads} threads", size / 1_000_000);
    let root = Keys::generate().unwrap();
    let keys = root.gen0();
    let input = data(size, 7);

    // the save path in memory: chunk, name, seal, pack, split 2+1, hash pieces
    let cuts = pipeline::cut(&input);
    let t_cut = best(3, || pipeline::cut(&input));
    let t_name = best(3, || pipeline::name_chunks(&keys.naming, &input, &cuts));
    let ids = pipeline::name_chunks(&keys.naming, &input, &cuts);
    let none = |_: &[u8; 32]| false;
    let t_seal = best(3, || {
        pipeline::prepare(&keys.data, &input, &cuts, &ids, &none).unwrap()
    });
    let sealed: Vec<u8> = pipeline::prepare(&keys.data, &input, &cuts, &ids, &none)
        .unwrap()
        .into_iter()
        .flat_map(|p| p.sealed.unwrap_or_default())
        .collect();
    let bundles: Vec<&[u8]> = sealed.chunks(pipeline::BUNDLE_TARGET as usize).collect();
    let t_split = best(3, || {
        use rayon::prelude::*;
        bundles
            .par_iter()
            .map(|b| pipeline::pieces(&[1u8; 32], b, 2, 1).unwrap().0)
            .sum::<u64>()
    });
    let t_whole = best(3, || whole_save(&keys, &input));
    let logs = text(size, 11);
    let t_text = best(3, || whole_save(&keys, &logs));
    let (text_stored, _) = whole_save(&keys, &logs);
    let one_rs = best(3, || erasure::split(&sealed[..16_000_000], 2, 1).unwrap().0);
    let one_seal = best(3, || {
        crypto::seal(&keys.data, b"x", &input[..16_000_000])
            .unwrap()
            .len()
    });
    println!("save path, in memory (encrypt and split target: > 1000 MB/s)");
    println!("  chunking (FastCDC)          {}", rate(size, t_cut));
    println!("  naming (keyed BLAKE3)       {}", rate(size, t_name));
    println!("  sealing (XChaCha20-Poly1305){}", rate(size, t_seal));
    println!("  splitting 2+1 + piece hashes{}", rate(size, t_split));
    println!("  all of it                   {}", rate(size, t_whole));
    println!(
        "  all of it, log text         {}  (stored {:.0}% of its size)",
        rate(size, t_text),
        text_stored as f64 * 100.0 / size as f64
    );
    println!(
        "  one thread: seal            {}",
        rate(16_000_000, one_seal)
    );
    println!("  one thread: Reed-Solomon 2+1{}", rate(16_000_000, one_rs));

    // the device and three boxes on this disk
    let dir = scratch();
    let (mut c, recovery) = Client::init(&dir.path().join("dev"), "bench").unwrap();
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
    let t = Instant::now();
    c.put("movie.mkv", &input).unwrap();
    let t_put = t.elapsed();
    let t = Instant::now();
    c.sync().unwrap();
    let t_upload = t.elapsed();
    let t_local = best(3, || c.get("movie.mkv").unwrap().len());
    let cache_file = std::fs::read_dir(dir.path().join("dev/cache"))
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    let t_raw = best(3, || std::fs::read(&cache_file).unwrap().len());
    let raw_len = std::fs::metadata(&cache_file).unwrap().len() as usize;
    println!("device and boxes on this laptop's disk (page cache warm)");
    println!("  save to the device          {}", rate(size, t_put));
    println!("  upload to 3 boxes (2+1)     {}", rate(size, t_upload));
    println!("  read a file on the device   {}", rate(size, t_local));
    println!(
        "  plain read of a cache file  {}  (the disk-speed yardstick)",
        rate(raw_len, t_raw)
    );

    // a device that has never seen the file: everything from the boxes
    let mut r = Client::recover(&dir.path().join("reader"), "reader", &recovery).unwrap();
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
    let t = Instant::now();
    let mut f = r.reader("movie.mkv").unwrap();
    f.seek(SeekFrom::Start(size as u64 / 2)).unwrap();
    let mut buf = vec![0u8; 65536];
    f.read_exact(&mut buf).unwrap();
    let ttfb = t.elapsed();
    let t_remote = best(2, || r.get("movie.mkv").unwrap().len());
    println!(
        "  first 64 KB from the middle {:>8.2} ms  (movie start target: < 1000 ms)",
        ttfb.as_secs_f64() * 1000.0
    );
    println!("  whole file from the boxes   {}", rate(size, t_remote));

    // listing from the local index
    let dir2 = scratch();
    let (mut l, _) = Client::init(&dir2.path().join("dev"), "list").unwrap();
    let t = Instant::now();
    for i in 0..10_000 {
        l.put(
            &format!("photos/{:02}/img{i:05}.jpg", i % 50),
            format!("{i}").as_bytes(),
        )
        .unwrap();
    }
    let t_fill = t.elapsed();
    let t_list = best(5, || l.list().len());
    let t_open = best(5, || {
        Client::open(&dir2.path().join("dev")).unwrap().list().len()
    });
    println!("listing (target: 10,000 files under 100 ms)");
    println!(
        "  list 10,000 files           {:>8.2} ms",
        t_list.as_secs_f64() * 1000.0
    );
    println!(
        "  open the index and list     {:>8.2} ms",
        t_open.as_secs_f64() * 1000.0
    );
    println!(
        "  10,000 small saves          {:>8.2} s",
        t_fill.as_secs_f64()
    );
}
