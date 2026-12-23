//! Years of history on the real client: what grows, and that it grows no
//! faster than the saves do.
use commonty_sim::Rng;
use commonty_storage::Client;

#[test]
fn the_catalog_grows_by_a_steady_amount_for_each_save_and_never_levels_off() {
    let t = if std::path::Path::new("/dev/shm").is_dir() { tempfile::tempdir_in("/dev/shm") } else { tempfile::tempdir() }.unwrap();
    let dir = t.path().join("c");
    let (mut c, _) = Client::init(&dir, "d").unwrap();
    let mut rng = Rng(1);
    let mut saves = 0u64;
    let mut per_save = Vec::new();
    for day in 0..3 * 365u64 {
        for f in 0..3u64 {
            c.clock = Some(1_700_000_000 + day * 86_400 + f * 600);
            let data: Vec<u8> = (0..256).map(|_| rng.next_u64() as u8).collect();
            c.put(&format!("f{f}"), &data).unwrap();
            saves += 1;
        }
        if day % 365 == 364 {
            // the default rules keep every version of a small file
            assert_eq!(c.thin_history().unwrap(), 0);
            c.save().unwrap();
            let bytes = std::fs::metadata(dir.join("catalog")).unwrap().len();
            println!("year {}: {saves} saves, catalog {} KB, {} bytes a save", day / 365 + 1, bytes / 1024, bytes / saves);
            per_save.push(bytes / saves);
        }
    }
    assert!(per_save.iter().all(|b| (300..700).contains(b)), "{per_save:?}");
    assert!(per_save[2] <= per_save[0] + 20, "a save costs more the longer the history: {per_save:?}");
}

// Was in main, not in v0.46 or app-v0.12: each upload checked the signature of
// every earlier bundle's keep records again, so a flush at 400 versions took
// five times one at 30 (65 ms and 12.5 ms); it takes about twice that now. A
// ratio, so the machine does not matter
#[test]
fn a_flush_does_not_check_the_whole_history_over_again() {
    let t = if std::path::Path::new("/dev/shm").is_dir() { tempfile::tempdir_in("/dev/shm") } else { tempfile::tempdir() }.unwrap();
    let (mut c, _) = Client::init(&t.path().join("c"), "d").unwrap();
    for i in 0..3 {
        c.add_box(&t.path().join(format!("b{i}")), "r", &format!("h{i}"), &format!("b{i}")).unwrap();
    }
    let mut rng = Rng(1);
    let mut times = Vec::new();
    for i in 0..400u64 {
        let data: Vec<u8> = (0..1000).map(|_| rng.next_u64() as u8).collect();
        c.put(&format!("f{}", i % 5), &data).unwrap();
        let start = std::time::Instant::now();
        c.flush().unwrap();
        times.push(start.elapsed());
    }
    let median = |of: &[std::time::Duration]| {
        let mut v = of.to_vec();
        v.sort();
        v[v.len() / 2]
    };
    let (early, late) = (median(&times[20..40]), median(&times[380..]));
    println!("flush at 30 saves {early:?}, at 390 saves {late:?}");
    assert!(late < early * 7 / 2, "a flush grows with history too fast again: {early:?} then {late:?}");
}
