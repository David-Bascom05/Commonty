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
