use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct Mem { files: Mutex<BTreeMap<String, Vec<u8>>>, n: Mutex<u64> }
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.files.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { *self.n.lock().unwrap() += 1; self.files.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.files.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.files.lock().unwrap().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), hex::encode(blake3_like(v)))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}
fn blake3_like(v: &[u8]) -> [u8; 8] { let mut h = [0u8; 8]; for (i, b) in v.iter().enumerate() { h[i % 8] = h[i % 8].wrapping_mul(31).wrapping_add(*b); } h }

fn jpeg(seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([(x + seed) as u8, (y * 3) as u8, (seed * 7) as u8]));
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(img.as_raw(), 640, 480, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}
fn up(name: &str, bytes: Vec<u8>, modified: i64) -> Upload { Upload { name: name.into(), bytes, from: Some("test".into()), modified, given: Given::default() } }
fn device(dir: &Path) -> Photos { Photos::open(dir, [3; 32], [9; 32]).unwrap() }
fn ids(a: &[Added]) -> Vec<[u8; 32]> { a.iter().map(|x| match x { Added::Entry { id, .. } => *id, Added::Failed(e) => panic!("{e}") }).collect() }
const T: i64 = 1_700_000_000;

#[test]
fn photos_added_on_one_device_show_on_another_from_its_own_disk() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let added = one.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T + 100), up("note.txt", b"hello".to_vec(), T + 200)], T).unwrap();
    let id = ids(&added)[0];
    let months = one.summary(View::Timeline, false);
    assert_eq!(months.iter().map(|m| m.count).sum::<u32>(), 3);
    for size in [Size::Grid, Size::Grid2x, Size::Screen, Size::Half] { assert!(one.image(&b, size, &id, false).unwrap().starts_with(&[0xff, 0xd8])); }
    assert_eq!(one.original(&b, &id, false).unwrap(), jpeg(1));
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    assert_eq!(two.month(View::Timeline, months[0].month, false).len(), one.month(View::Timeline, months[0].month, false).len());
    // what two looked at, it keeps (within its cap): read again from its
    // disk with storage gone, after a restart
    two.image(&b, Size::Grid, &id, false).unwrap();
    two.flush_kept();
    let three = device(d2.path());
    assert!(three.image(&Mem::default(), Size::Grid, &id, false).is_ok(), "the grid comes from this device's disk");
}

#[test]
fn a_change_writes_that_entry_alone_and_a_stale_device_never_overwrites_others() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    // two adds a photo and favourites one; one, not yet refreshed, captions the other
    let c = ids(&two.add(&b, vec![up("c.jpg", jpeg(3), T)], T + 5).unwrap())[0];
    two.change(&b, &a[0], T + 6, |l| l.favourite(&a[0], true)).unwrap();
    one.change(&b, &a[1], T + 7, |l| l.caption(&a[1], Some("hello".into()))).unwrap();
    let d3 = tempfile::tempdir().unwrap();
    let mut three = device(d3.path());
    three.refresh(&b).unwrap();
    assert!(three.library().get(&c).is_some(), "two's photo was not overwritten");
    assert!(three.library().get(&a[0]).unwrap().favourite);
    assert_eq!(three.library().get(&a[1]).unwrap().caption.as_deref(), Some("hello"));
}

#[test]
fn a_photo_added_while_another_device_empties_trash_survives() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let x = ids(&one.add(&b, vec![up("x.jpg", jpeg(1), T)], T).unwrap())[0];
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    one.change(&b, &x, T + 1, |l| l.trash(&x, T + 1)).unwrap();
    assert_eq!(one.purge(&b, T + 2, true, false).unwrap(), 1);
    // two has not seen the purge: the same bytes again are a new copy,
    // never the marked original
    let y = two.add(&b, vec![up("x again.jpg", jpeg(1), T + 3)], T + 3).unwrap();
    assert!(matches!(y[0], Added::Entry { shared: false, .. }));
    let y = ids(&y)[0];
    // freeing waits GRACE, re-reads storage, and keeps everything referred to
    assert_eq!(one.gc(&b, T + 10).unwrap(), 0);
    assert_eq!(one.gc(&b, T + 2 + GRACE).unwrap(), 1);
    assert_eq!(two.original(&b, &y, false).unwrap(), jpeg(1));
    two.refresh(&b).unwrap();
    assert!(two.library().get(&x).is_none());
}

#[test]
fn shared_bytes_are_never_marked_while_an_entry_refers_to_them() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(1), T), up("c.jpg", jpeg(3), T)], T).unwrap());
    p.change(&b, &a[0], T, |l| l.trash(&a[0], T)).unwrap();
    p.change(&b, &a[2], T, |l| l.trash(&a[2], T)).unwrap();
    assert_eq!(p.purge(&b, T, true, false).unwrap(), 2);
    assert_eq!(b.list("photos/gone/").unwrap().len(), 1, "only c's original is marked");
    assert_eq!(p.gc(&b, T + GRACE).unwrap(), 1);
    assert_eq!(p.original(&b, &a[1], false).unwrap(), jpeg(1));
}

#[test]
fn a_restore_racing_a_purge_is_refused_not_left_without_its_original() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let x = ids(&one.add(&b, vec![up("x.jpg", jpeg(1), T)], T).unwrap())[0];
    one.change(&b, &x, T, |l| l.trash(&x, T)).unwrap();
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    one.purge(&b, T + 1, true, false).unwrap();
    assert!(two.change(&b, &x, T + 2, |l| l.restore(&x)).is_err());
    assert!(two.library().get(&x).unwrap().trashed.is_some(), "the restore did not stick");
}

#[test]
fn purged_tiles_leave_their_packs() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    p.change(&b, &a[0], T, |l| l.trash(&a[0], T)).unwrap();
    p.purge(&b, T, true, false).unwrap();
    for (name, _) in b.list("photos/p/").unwrap() {
        let pack = b.get(&name).unwrap();
        let t = pack::table(&pack).unwrap();
        assert!(t.iter().all(|(id, _)| *id != a[0]), "{name} still holds the purged tile");
        assert!(t.iter().any(|(id, _)| *id == a[1]));
    }
    assert!(p.image(&b, Size::Grid, &a[0], false).is_err());
    assert!(p.image(&b, Size::Grid, &a[1], false).is_ok());
}

#[test]
fn a_device_behind_on_storage_writes_nothing() {
    struct Behind(Mem);
    impl Blobs for Behind {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
        fn age(&self) -> Option<i64> { Some(LAG + 1) }
    }
    let b = Behind(Mem::default());
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    assert!(p.add(&b, vec![up("a.jpg", jpeg(1), T)], T).is_err());
    assert!(b.0.files.lock().unwrap().is_empty());
}

#[test]
fn a_grid_tile_in_memory_is_served_in_well_under_a_millisecond() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, (0..40).map(|i| up(&format!("{i}.jpg"), jpeg(i), T + i64::from(i))).collect(), T).unwrap());
    let month = p.summary(View::Timeline, false)[0].month;
    p.prefetch(&b, Size::Grid, month);
    let t = std::time::Instant::now();
    for _ in 0..1000 { p.image(&b, Size::Grid, &a[7], false).unwrap(); }
    assert!(t.elapsed() < std::time::Duration::from_millis(200), "{:?} for 1000 tiles", t.elapsed());
}

#[test]
fn hidden_photos_show_nowhere_until_hidden_is_open() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, vec![up("a.jpg", jpeg(1), T), up("secret.jpg", jpeg(2), T + 1)], T).unwrap());
    p.change(&b, &a[1], T, |l| l.hide(&a[1], true)).unwrap();
    p.album(&b, "aa", |l| { l.album_new("aa", "Mixed", T)?; l.album_add("aa", &a) }).unwrap();
    p.change(&b, &a[1], T, |l| l.trash(&a[1], T)).unwrap();
    for view in [View::Timeline, View::Favourites, View::Hidden, View::HiddenTrash, View::Trash] {
        assert!(p.summary(view, false).iter().all(|m| m.count == 0 || view == View::Timeline));
        for m in p.summary(View::Timeline, true) { assert!(p.month(view, m.month, false).iter().all(|e| e.id != a[1])); }
    }
    assert_eq!(p.summary(View::Trash, false).len(), 0, "a hidden photo in Trash is not counted");
    assert!(p.albums_shown(false).iter().all(|(_, _, items)| items == &vec![a[0]]));
    assert!(p.get(&a[1], false).is_none() && p.check(&[a[0], a[1]], false).is_err());
    assert!(p.image(&b, Size::Grid, &a[1], false).is_err() && p.original(&b, &a[1], false).is_err());
    assert!(!p.cacheable(&a[1]) && p.cacheable(&a[0]));
    // Empty Trash with Hidden closed leaves the hidden photo, as another
    // device trashed it unseen too
    assert_eq!(p.purge(&b, T, true, false).unwrap(), 0);
    assert!(p.get(&a[1], true).is_some());
    // open: all of it
    for bin in [View::Trash, View::HiddenTrash] { assert_eq!(p.summary(bin, true).iter().map(|m| m.count).sum::<u32>(), 1); }
    assert!(p.image(&b, Size::Grid, &a[1], true).is_ok());
    assert_eq!(p.purge(&b, T, true, true).unwrap(), 1);
}

#[test]
fn the_weekly_pass_empties_trash_past_its_time_then_frees_after_grace() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    p.change(&b, &a[0], T, |l| l.trash(&a[0], T)).unwrap();
    // first pass: Trash keeps it (30 days), nothing marked, nothing freed
    assert_eq!(p.weekly(&b, T + 1).unwrap(), Some(Freed { left_trash: 0, originals: 0 }));
    // not due again within the week
    assert_eq!(p.weekly(&b, T + WEEK - 1).unwrap(), None);
    // 30 days on, it leaves Trash and its original is marked, not freed
    let month = T + 31 * 86_400;
    assert_eq!(p.weekly(&b, month).unwrap(), Some(Freed { left_trash: 1, originals: 0 }));
    assert_eq!(b.list("photos/gone/").unwrap().len(), 1);
    // a week later it is freed; the other photo is untouched
    assert_eq!(p.weekly(&b, month + WEEK).unwrap(), Some(Freed { left_trash: 0, originals: 1 }));
    assert!(b.list("photos/gone/").unwrap().is_empty());
    assert_eq!(p.original(&b, &a[1], false).unwrap(), jpeg(2));
    // it remembers when it ran, across opening the library again
    assert_eq!(device(d.path()).weekly(&b, month + WEEK + 10).unwrap(), None);
}

#[test]
fn a_device_whose_clock_runs_ahead_frees_nothing_early() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let x = ids(&one.add(&b, vec![up("x.jpg", jpeg(1), T)], T).unwrap())[0];
    one.change(&b, &x, T, |l| l.trash(&x, T)).unwrap();
    one.purge(&b, T + 1, true, false).unwrap();
    // two's clock is eight days ahead: the mark looks old enough by its date,
    // but two has only just seen it
    let mut two = device(d2.path());
    let ahead = T + 1 + 8 * 86_400;
    assert_eq!(two.gc(&b, ahead).unwrap(), 0);
    assert_eq!(two.gc(&b, ahead + GRACE - 1).unwrap(), 0);
    assert_eq!(two.gc(&b, ahead + GRACE).unwrap(), 1);
}

#[test]
fn clocks_that_disagree_free_nothing() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    p.change(&b, &a[0], T, |l| l.trash(&a[0], T)).unwrap();
    p.purge(&b, T, true, false).unwrap();
    // another device marked b's original from a week in this one's future
    b.put(&format!("photos/gone/{}", "f".repeat(64)), (T + GRACE * 3).to_string().as_bytes()).unwrap();
    assert_eq!(p.gc(&b, T + GRACE + 10).unwrap(), 0, "a's mark is old enough, but the clocks disagree");
    assert_eq!(b.list("photos/gone/").unwrap().len(), 2);
}

#[test]
fn a_pass_that_fails_is_tried_again() {
    struct Late(Mem, std::sync::atomic::AtomicBool);
    impl Blobs for Late {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.0.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
        fn age(&self) -> Option<i64> { if self.1.load(std::sync::atomic::Ordering::SeqCst) { Some(LAG + 1) } else { Some(0) } }
    }
    let b = Late(Mem::default(), std::sync::atomic::AtomicBool::new(false));
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    ids(&p.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap());
    // behind on storage: it does nothing and stays due
    b.1.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(p.weekly(&b, T + 1).is_err());
    b.1.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(p.weekly(&b, T + 2).unwrap().is_some());
}

#[test]
fn a_photos_moving_half_shows_hides_and_goes_to_trash_with_it() {
    use commonty_photos_core::facts::{As, Facts, With};
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, vec![up("a.jpg", jpeg(1), T), up("a.mov", b"moves".to_vec(), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    p.change(&b, &a[1], T, |l| l.set_facts(&a[1], &Facts { with: Some(With { of: a[0], part: As::Motion }), ..Facts::default() })).unwrap();
    let in_view = |p: &Photos, v: View, open: bool| { let mut x: Vec<[u8; 32]> = p.listed(v, open).into_iter().map(|(_, i)| i).collect(); x.sort(); x };
    let sorted = |x: &[[u8; 32]]| { let mut x = x.to_vec(); x.sort(); x };
    assert_eq!(in_view(&p, View::Timeline, false), sorted(&[a[0], a[2]]));
    let kept = p.files_of(&Kept::Photo(a[0])).unwrap();
    assert!(kept.contains(&original(&p.library().get(&a[1]).unwrap().content)), "kept on a device with its picture");
    p.change_all(&b, &a[0], T + 1, |l, i| l.hide(i, true)).unwrap();
    assert!(p.get(&a[1], false).is_none() && in_view(&p, View::Timeline, false) == [a[2]] && in_view(&p, View::Hidden, true) == [a[0]]);
    p.change_all(&b, &a[0], T + 2, |l, i| l.hide(i, false)).unwrap();
    p.change_all(&b, &a[0], T + 3, |l, i| l.trash(i, T + 3)).unwrap();
    assert_eq!((in_view(&p, View::Timeline, false), in_view(&p, View::Trash, false)), (vec![a[2]], vec![a[0]]));
    // another device reads the same
    let other = tempfile::tempdir().unwrap();
    let mut q = device(other.path());
    q.refresh(&b).unwrap();
    assert!(q.library().get(&a[1]).unwrap().trashed.is_some());
    p.purge(&b, T + 4, true, false).unwrap();
    assert_eq!(p.library().items.len(), 1, "it is not left behind alone");
}

// Otherwise: a photo deleted or put in Trash elsewhere is back, as an import or
// a pass that had not heard of it wrote it once more
#[test]
fn a_change_that_is_no_persons_brings_nothing_back() {
    for purged in [true, false] {
        let b = Mem::default();
        let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut one, mut two) = (device(d1.path()), device(d2.path()));
        let x = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap())[0];
        two.refresh(&b).unwrap();
        one.change(&b, &x, T + 1, |l| l.trash(&x, T + 1)).unwrap();
        if purged { one.purge(&b, T + 2, true, false).unwrap(); }
        // two has not read that, and writes later
        let wrote = two.change_own(&b, &x, T + 9, |l| l.caption(&x, Some("from its details".into())));
        assert_eq!(wrote.is_err(), purged, "{wrote:?}");
        let d3 = tempfile::tempdir().unwrap();
        let mut new = device(d3.path());
        for d in [&mut one, &mut two, &mut new] {
            d.refresh(&b).unwrap();
            assert_eq!(d.library().get(&x).map(|i| i.trashed), (!purged).then_some(Some(T + 1)), "deleted for good: {purged}");
        }
    }
}

// Otherwise: a photo its person shows is hidden by an import, as if nobody had
// said anything of it
#[test]
fn a_photo_a_person_corrected_or_archived_is_no_longer_as_its_import_left_it() {
    use commonty_photos_core::facts::Facts;
    type By = fn(&mut Library, &[u8; 32]) -> Result<(), String>;
    let changes: [(&str, By); 4] = [
        ("date", |l, i| { let was = l.get(i).unwrap().clone(); l.set_details(i, &Item { taken: was.taken - 86_400, offset_minutes: 120, ..was }) }),
        ("place", |l, i| { let was = l.get(i).unwrap().clone(); l.set_details(i, &Item { place: Some(commonty_photos_core::library::Place { lat: 1.0, lon: 2.0 }), ..was }) }),
        ("archive", |l, i| { let f = l.get(i).unwrap().facts(); l.set_facts(i, &Facts { archived: true, ..f }) }),
        ("out of the archive", |l, i| { let f = l.get(i).unwrap().facts(); l.set_facts(i, &Facts { archived: false, ..f }) }),
    ];
    // what an import fills in later, nobody's word
    for (what, by) in changes {
        for first in ["the person", "the import", "one device"] {
            let b = Mem::default();
            let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let (mut one, mut two) = (device(d1.path()), device(d2.path()));
            let given = Given { facts: Facts { import: Some("one".into()), archived: what.starts_with("out"), ..Facts::default() }, ..Given::default() };
            let x = ids(&one.add(&b, vec![Upload { given, ..up("a.jpg", jpeg(1), T) }], T).unwrap())[0];
            one.change_own(&b, &x, T + 1, |l| l.caption(&x, Some("from its details".into()))).unwrap();
            assert!(one.library().get(&x).unwrap().untouched(), "an import's own");
            two.refresh(&b).unwrap();
            assert!(two.library().get(&x).unwrap().untouched());
            match first {
                "one device" => { one.change(&b, &x, T + 2, |l| by(l, &x)).unwrap(); one.change_own(&b, &x, T + 3, |l| l.caption(&x, None)).unwrap(); }
                // at the same time, neither having seen the other's
                "the person" => { one.change(&b, &x, T + 2, |l| by(l, &x)).unwrap(); two.change_own(&b, &x, T + 9, |l| l.caption(&x, None)).unwrap(); }
                _ => { two.change_own(&b, &x, T + 2, |l| l.caption(&x, None)).unwrap(); one.change(&b, &x, T + 9, |l| by(l, &x)).unwrap(); }
            }
            for d in [&mut one, &mut two] {
                d.refresh(&b).unwrap();
                assert!(!d.library().get(&x).unwrap().untouched(), "{what}, {first} first");
            }
        }
    }
}

#[test]
fn an_imports_own_record_comes_first_and_its_albums_join_by_name() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let given = Given { taken: Some(T - 5000), place: Some((1.5, 2.5)), caption: Some("a day".into()), favourite: true, ..Given::default() };
    let a = ids(&p.add(&b, vec![Upload { given, ..up("a.jpg", jpeg(1), T) }, up("b.jpg", jpeg(2), T)], T).unwrap());
    let one = p.library().get(&a[0]).unwrap();
    assert_eq!((one.taken, one.caption.as_deref(), one.favourite), (T - 5000, Some("a day"), true));
    assert_eq!(one.place.as_ref().map(|pl| (pl.lat, pl.lon)), Some((1.5, 2.5)));
    let two = p.library().get(&a[1]).unwrap();
    assert_eq!((two.taken, two.caption.as_deref(), two.favourite, two.place.is_none()), (T, None, false, true));
    let trip = p.album_named(&b, "Trip", T).unwrap();
    assert_eq!(p.album_named(&b, "Trip", T + 1).unwrap(), trip, "the same name is the same album");
    p.album(&b, &trip, |l| l.album_add(&trip, &a)).unwrap();
    assert_eq!(p.library().albums[&trip].items.len(), 2);
}

#[test]
fn a_file_too_large_to_hold_is_read_in_parts_and_kept_whole() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let bytes = jpeg(5);
    let path = d.path().join("huge.jpg");
    std::fs::write(&path, &bytes).unwrap();
    let open = || -> std::io::Result<Box<dyn crate::library::ReadSeek>> { Ok(Box::new(std::fs::File::open(&path)?)) };
    let given = Given { taken: Some(T - 9), caption: Some("big".into()), ..Given::default() };
    let added = p.add_big(&b, &open, Upload { given, ..up("huge.jpg", Vec::new(), T) }, T).unwrap();
    let Added::Entry { id, shared } = added else { panic!("{added:?}") };
    assert!(!shared);
    assert_eq!(p.original(&b, &id, false).unwrap(), bytes, "kept byte for byte");
    let e = p.library().get(&id).unwrap().clone();
    assert_eq!((e.taken, e.caption.as_deref(), e.bytes), (T - 9, Some("big"), bytes.len() as u64));
    // the same bytes again, the ordinary way: compared byte for byte, they
    // share the big file's copy; two entries, both whole
    let again = p.add(&b, vec![up("again.jpg", bytes.clone(), T)], T).unwrap();
    assert!(matches!(again[0], Added::Entry { shared: true, .. }));
    let again = ids(&again)[0];
    assert_eq!(p.original(&b, &again, false).unwrap(), bytes);
    // a file that cannot be read adds nothing
    let gone = || -> std::io::Result<Box<dyn crate::library::ReadSeek>> { Err(std::io::Error::other("unplugged")) };
    assert!(p.add_big(&b, &gone, up("gone.mp4", Vec::new(), T), T).is_err());
    assert_eq!(p.summary(View::Timeline, false).iter().map(|m| m.count).sum::<u32>(), 2);
}

// a phone's video: ftyp, its media, then the index (moov) with its length
// (10 s) and one chunk offset
fn video(media: usize) -> Vec<u8> {
    let bx = |kind: &[u8; 4], body: &[u8]| [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat();
    let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    let mut s = 7u64;
    let bytes: Vec<u8> = (0..media).map(|_| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; s as u8 }).collect();
    let mdat = bx(b"mdat", &bytes);
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&10_000u32.to_be_bytes());
    let stco = bx(b"stco", &[&[0u8; 4][..], &1u32.to_be_bytes(), &((ftyp.len() + 8) as u32).to_be_bytes()].concat());
    let moov = bx(b"moov", &[bx(b"mvhd", &mvhd), bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &stco))))].concat());
    [ftyp, mdat, moov].concat()
}

#[test]
fn a_video_starts_from_this_device_and_streams_the_rest() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let original = video(30 << 20);
    let id = ids(&one.add(&b, vec![up("clip.mp4", original.clone(), T)], T).unwrap())[0];
    let item = one.library().get(&id).unwrap().clone();
    assert_eq!((item.media, item.duration_ms), (1, 10_000));
    // the playable file: the index first, as the kept form holds it
    let read_all = |p: &Photos, b: &dyn Blobs| {
        let mut all = Vec::new();
        while (all.len() as u64) < item.bytes {
            let (part, total) = p.video_range(b, &id, false, all.len() as u64, u64::MAX).unwrap();
            assert!(total == item.bytes && !part.is_empty() && part.len() as u64 <= MOST_READ);
            all.extend(part);
        }
        all
    };
    let played = read_all(&one, &b);
    assert!(mp4::streamable(&played) && played.len() == original.len());
    assert_eq!(&played[..], &kept::Codec::shrink(&mp4::Faststart, &original).unwrap()[8..]);
    // its opening seconds, once played, are on this device: they play
    // again with storage gone
    let head = head_len(item.bytes, u64::from(item.duration_ms));
    assert!((12 << 20..14 << 20).contains(&head), "about four of ten seconds: {head}");
    let (first, _) = one.video_range(&Mem::default(), &id, false, 0, 1 << 20).unwrap();
    assert_eq!(&first[..], &played[..1 << 20]);
    assert!(one.video_range(&Mem::default(), &id, false, head + 10, 100).is_err(), "past the opening seconds is storage's");
    // another device reads its opening seconds once, then from its disk
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    assert_eq!(read_all(&two, &b), played);
    // kept behind the read by the cache's own writer: on the disk first
    two.recent.flush();
    let three = device(d2.path());
    assert_eq!(three.video_range(&Mem::default(), &id, false, 5, 100).unwrap().0, played[5..105]);
    // a seek past the end, a photo, a hidden video while Hidden is closed
    assert!(one.video_range(&b, &id, false, item.bytes, 1).is_err());
    let photo = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap())[0];
    assert!(one.video_range(&b, &photo, false, 0, 10).is_err());
    one.change(&b, &id, T + 1, |l| l.hide(&id, true)).unwrap();
    assert!(one.video_range(&b, &id, false, 0, 10).is_err());
    assert!(one.video_range(&b, &id, true, 0, 10).is_ok());
}

#[test]
fn the_map_shows_the_timeline_s_photos_with_places_and_never_hidden_or_trashed_ones() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut one = device(d.path());
    let a = ids(&one.add(&b, (0..5).map(|i| up(&format!("{i}.jpg"), jpeg(i), T + i as i64)).collect(), T).unwrap());
    for (n, (lat, lon)) in [(51.5, -0.12), (31.2, 121.5), (f64::NAN, 0.0), (40.0, 200.0), (-33.9, 151.2)].into_iter().enumerate() {
        let id = a[n];
        one.change(&b, &id, T + 10, |l| {
            let i = l.items.values_mut().find(|i| i.id == id).ok_or("no such photo")?;
            i.place = Some(commonty_photos_core::library::Place { lat, lon });
            Ok(())
        }).unwrap();
    }
    one.change(&b, &a[1], T + 11, |l| l.hide(&a[1], true)).unwrap();
    one.change(&b, &a[4], T + 12, |l| l.trash(&a[4], T + 12)).unwrap();
    // each entry reads again, on this device and another
    let d2 = tempfile::tempdir().unwrap();
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    assert_eq!((two.unread(), two.library().items.len()), (0, 5));
    // a place out of range or not a number is left off; hidden and trashed never show
    assert_eq!(one.places().iter().map(|p| (p.0, p.1, p.2)).collect::<Vec<_>>(), vec![(a[0], 51.5, -0.12)]);
}

// files in a device's folder: what it keeps on its disk
fn on_disk(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

// A device keeps no copy of the library (photos.md, Browsing): an import
// leaves only its records and the packs it wrote within the recent cap; a
// refresh reads packs' tables, not their pictures; what is looked at is
// fetched then, and kept only within the cap (none with a cap of 0)
#[test]
fn a_device_keeps_records_and_recently_viewed_pictures_only() {
    #[derive(Default)]
    struct Counted(Mem, Mutex<Vec<String>>);
    impl Blobs for Counted {
        fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.1.lock().unwrap().push(name.to_string()); self.0.get(name) }
        fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.put(name, bytes) }
        fn delete(&self, name: &str) -> Result<(), String> { self.0.delete(name) }
        fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { self.0.list(prefix) }
        fn age(&self) -> Option<i64> { self.0.age() }
        fn get_range(&self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.0.get_range(name, offset, len) }
    }
    let b = Counted::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = Photos::open_with(d1.path(), [3; 32], [9; 32], 0).unwrap();
    let a = ids(&one.add(&b, (0..6).map(|i| up(&format!("{i}.jpg"), jpeg(i), T + i64::from(i))).collect(), T).unwrap());
    assert_eq!(on_disk(d1.path()), vec!["photos_state".to_string()], "nothing but the library's record");
    // another device, a picture cap of 0: the grid's tiles and a screen
    // picture come from storage when looked at, and are not kept
    let mut two = Photos::open_with(d2.path(), [3; 32], [9; 32], 0).unwrap();
    two.refresh(&b).unwrap();
    assert!(b.1.lock().unwrap().iter().all(|n| !n.starts_with("photos/p/")), "a refresh reads no pack whole");
    assert!(!two.held(Size::Grid, &a[0]));
    assert!(!two.image(&b, Size::Grid, &a[0], false).unwrap().is_empty());
    assert!(two.held(Size::Grid, &a[0]), "held in memory near the screen");
    assert!(!two.image(&b, Size::Screen, &a[1], false).unwrap().is_empty());
    assert_eq!(on_disk(d2.path()), vec!["photos_state".to_string()]);
    // with room: kept, within the cap, and gone when the cap goes to 0
    let three = Photos::open_with(d2.path(), [3; 32], [9; 32], 10 << 20).unwrap();
    three.image(&b, Size::Screen, &a[1], false).unwrap();
    three.image(&b, Size::Grid2x, &a[2], false).unwrap();
    three.flush_kept();
    assert!(three.recent_bytes() > 0 && three.recent_bytes() <= 10 << 20);
    let n = b.1.lock().unwrap().len();
    three.image(&b, Size::Screen, &a[1], false).unwrap();
    assert_eq!(b.1.lock().unwrap().len(), n, "read from the recent cache");
    three.settle();
    three.set_recent(0);
    assert_eq!(on_disk(d2.path()), vec!["photos_state".to_string()]);
}

#[test]
fn a_big_tiff_has_its_pictures() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let v = include_bytes!("../../../types/tests/files/lzw.tif").to_vec();
    let open = || Ok(Box::new(std::io::Cursor::new(v.clone())) as Box<dyn ReadSeek>);
    let Added::Entry { id, .. } = p.add_big(&b, &open, up("scan.tif", Vec::new(), T), T).unwrap() else { panic!() };
    let item = p.library().get(&id).unwrap();
    // its orientation tag turns it
    assert_eq!((item.kind.as_str(), item.width, item.height), ("tiff", 32, 48));
    assert!(p.has_tile(&id));
}

// A video too large to hold is kept streamable from its file read in
// parts, as one held whole is, and plays; a file that changes between its
// two reads is refused, with nothing stored
#[test]
fn a_big_video_is_kept_streamable_and_a_changing_one_is_refused() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let v = video(2 << 20);
    let path = d.path().join("clip.mp4");
    std::fs::write(&path, &v).unwrap();
    let open = || -> std::io::Result<Box<dyn crate::library::ReadSeek>> { Ok(Box::new(std::fs::File::open(&path)?)) };
    let Added::Entry { id, .. } = p.add_big(&b, &open, up("clip.mp4", Vec::new(), T), T).unwrap() else { panic!() };
    let item = p.library().get(&id).unwrap().clone();
    assert_eq!((item.media, item.duration_ms, item.bytes), (1, 10_000, v.len() as u64));
    assert_eq!(b.get(&original(&item.content)).unwrap(), kept::keep_streamable(&v, &mp4::Faststart), "as a whole one is kept");
    assert_eq!(p.original(&b, &id, false).unwrap(), v);
    let (first, total) = p.video_range(&b, &id, false, 0, 1 << 20).unwrap();
    assert_eq!((total, &first[..]), (v.len() as u64, &kept::Codec::shrink(&mp4::Faststart, &v).unwrap()[8..(1 << 20) + 8]));
    // the second read finds other bytes
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let other = video(2 << 20).into_iter().map(|x| x ^ 1).collect::<Vec<u8>>();
    let path2 = d.path().join("moving.mp4");
    let changing = || -> std::io::Result<Box<dyn crate::library::ReadSeek>> {
        let n = reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n == 5 { std::fs::write(&path2, &other)?; }
        Ok(Box::new(std::fs::File::open(&path2)?))
    };
    let mut w = v.clone();
    w[100] ^= 0xff;
    std::fs::write(&path2, &w).unwrap();
    let before = b.list("photos/o/").unwrap().len();
    assert!(matches!(p.add_big(&b, &changing, up("moving.mp4", Vec::new(), T), T).unwrap(), Added::Failed(_)));
    assert_eq!(b.list("photos/o/").unwrap().len(), before, "nothing half stored");
}

// An import's sends to the boxes go in sessions; one given up part way
// (a send failed) leaves what was sent in it unstored. Nothing stored
// before it is committed, even once a later session's files are
#[test]
fn an_upload_sent_in_a_session_given_up_is_never_committed() {
    struct Sessions { mem: Mem, open: Mutex<Vec<(String, Vec<u8>)>>, fail: std::sync::atomic::AtomicBool, aborts: Aborts }
    impl Blobs for Sessions {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.mem.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.mem.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.mem.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
        fn age(&self) -> Option<i64> { Some(0) }
        fn put_source(&self, name: &str, r: &mut dyn std::io::Read, _len: u64) -> Result<(), String> {
            let mut all = Vec::new();
            r.read_to_end(&mut all).map_err(|e| e.to_string())?;
            if self.fail.swap(false, std::sync::atomic::Ordering::SeqCst) {
                self.open.lock().unwrap().clear();
                self.aborts.aborted();
                return Err("the send failed".into());
            }
            self.open.lock().unwrap().push((name.into(), all));
            Ok(())
        }
        fn sources_done(&self) -> Result<(), String> {
            let open = std::mem::take(&mut *self.open.lock().unwrap());
            if !self.aborts.clean() { return Err("a send to the boxes stopped part way".into()); }
            for (n, b) in open { self.mem.put(&n, &b)?; }
            Ok(())
        }
    }
    let b = Sessions { mem: Mem::default(), open: Mutex::default(), fail: Default::default(), aborts: Aborts::default() };
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let fp = p.fp_key();
    let send = |p: &Photos, u: Upload| { let mut m = make(&fp, u); let placed = p.place(&b, &mut m)?; store(&b, m, placed) };
    let a = send(&p, up("a.jpg", jpeg(1), T)).unwrap();
    b.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(send(&p, up("b.jpg", jpeg(2), T)).is_err());
    let c = send(&p, up("c.jpg", jpeg(3), T)).unwrap();
    let added = p.finish(&b, vec![a, c], T).unwrap();
    assert_eq!(added.len(), 2);
    assert!(added.iter().all(|x| matches!(x, Added::Failed(_))), "{added:?}");
    assert_eq!(p.summary(View::Timeline, false).iter().map(|m| m.count).sum::<u32>(), 0);
    assert!(b.mem.list("photos/o/").unwrap().is_empty(), "no original stored");
    // the import tried again: stored and committed
    let again = vec![send(&p, up("a.jpg", jpeg(1), T)).unwrap(), send(&p, up("c.jpg", jpeg(3), T)).unwrap()];
    assert_eq!(ids(&p.finish(&b, again, T).unwrap()).len(), 2);
}

// Going back to an older version works: the record this version writes
// reads as #221's (its fields, the new ones left aside), and a refresh of
// an older version's record keeps its packs' copies when they are current
// rather than forgetting them all
#[test]
fn an_older_version_reads_this_ones_record_and_its_copies_are_kept() {
    #[derive(serde::Deserialize)]
    struct OldPacks { names: BTreeMap<String, Vec<String>>, at: BTreeMap<String, String> }
    #[derive(serde::Deserialize)]
    struct OldLocal { lib: Library, packs: OldPacks, stamps: BTreeMap<String, String>, #[serde(default)] seen_marks: BTreeMap<String, i64>, #[serde(default)] last_weekly: i64 }
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, (0..4).map(|i| up(&format!("{i}.jpg"), jpeg(i), T + i64::from(i))).collect(), T).unwrap());
    p.refresh(&b).unwrap();
    let disk = Disk::new(d.path(), [3; 32]).unwrap();
    let old: OldLocal = serde_json::from_slice(&disk.get(STATE).unwrap()).expect("#221 reads the record");
    assert_eq!(old.lib.items.len(), 4);
    assert!(!old.packs.names.is_empty() && old.packs.at.len() >= 4 && !old.stamps.is_empty());
    let _ = (old.seen_marks, old.last_weekly);
    // an older version's record: no pack stamps
    drop(p);
    let mut rec: serde_json::Value = serde_json::from_slice(&disk.get(STATE).unwrap()).unwrap();
    rec["packs"].as_object_mut().unwrap().remove("stamps");
    disk.put(STATE, &serde_json::to_vec(&rec).unwrap()).unwrap();
    let packs: Vec<String> = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("photos_p_")).collect();
    assert!(!packs.is_empty());
    let mut p = device(d.path());
    p.refresh(&b).unwrap();
    for n in &packs { assert!(d.path().join(n).exists(), "{n} was forgotten at the first refresh"); }
    assert!(!p.image(&b, Size::Grid, &a[0], false).unwrap().is_empty());
}

// 0.14 opened the library once: it wrote the whole record down anew in its own
// form, without the tools it does not know and with every stamp as it was
#[test]
fn a_look_an_older_version_left_out_of_the_record_is_read_from_storage_again() {
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let a = ids(&p.add(&b, (0..3).map(|i| up(&format!("{i}.jpg"), jpeg(i), T + i64::from(i))).collect(), T).unwrap());
    let mono = || Some(commonty_photos_core::recipe::Recipe { tools: [(commonty_photos_core::looks::LOOK.to_string(), commonty_photos_core::looks::given("Mono").unwrap().tool())].into(), ..Default::default() });
    p.edit(&b, &a[0], T + 10, mono()).unwrap();
    p.refresh(&b).unwrap();
    p.save().unwrap();
    // one more, written down alone
    p.edit(&b, &a[1], T + 20, mono()).unwrap();
    drop(p);
    let disk = Disk::new(d.path(), [3; 32]).unwrap();
    let older = |taken_in: bool| {
        let since: Vec<Item> = serde_json::from_slice(&disk.get(SINCE).unwrap()).unwrap();
        let mut rec: serde_json::Value = serde_json::from_slice(&disk.get(STATE).unwrap()).unwrap();
        rec.as_object_mut().unwrap().retain(|k, _| ["lib", "packs", "stamps", "seen_marks", "last_weekly"].contains(&k.as_str()));
        for i in since.iter().filter(|_| taken_in) {
            rec["lib"]["items"][hex::encode(i.id)] = serde_json::to_value(i).unwrap();
            rec["stamps"][entry_name(&i.id)] = b.list(&entry_name(&i.id)).unwrap()[0].1.clone().into();
        }
        for (_, i) in rec["lib"]["items"].as_object_mut().unwrap() {
            if let Some(r) = i["edits"].as_object_mut() { r.retain(|k, _| ["turns", "flip", "straighten", "crop", "brightness", "contrast", "warmth", "saturation", "trim", "markup"].contains(&k.as_str())); }
        }
        assert!(!rec.to_string().contains("Mono"));
        disk.put(STATE, &serde_json::to_vec(&rec).unwrap()).unwrap();
    };
    older(true);
    let known = |p: &Photos| p.stamps.keys().filter(|n| n.starts_with("photos/e/")).count();
    let look = |p: &Photos, i: usize| p.lib.get(&a[i]).unwrap().edits.as_ref().and_then(|e| e.tool("look").cloned());
    let mut p = device(d.path());
    assert!(look(&p, 1).is_some(), "what was written down alone is whole, and here at once");
    p.refresh(&b).unwrap();
    assert!(look(&p, 0).is_some() && look(&p, 1).is_some());
    drop(p);
    // once: a later start reads none of them again
    let mut p = device(d.path());
    assert!(look(&p, 0).is_some());
    assert_eq!(known(&p), 3);
    // and one changed before it was read again keeps it too
    p.save().unwrap();
    drop(p);
    disk.put(SINCE, b"[]").unwrap();
    older(false);
    let mut p = device(d.path());
    assert!(look(&p, 0).is_none() && known(&p) == 1, "only those with edits are doubted");
    p.change(&b, &a[0], T + 30, |l| l.favourite(&a[0], true)).unwrap();
    let there: Item = serde_json::from_slice(&b.get(&entry_name(&a[0])).unwrap()).unwrap();
    assert!(there.favourite && there.edits.unwrap().tool("look").is_some());
}

// David's library (2026-12-14): videos and HEIC from old backups, with no
// date the device read, all fell in the month their files were copied and
// drew as empty space. A video is dated by its own movie header now, and
// the grid is told which entries it has no picture for
#[test]
fn a_video_is_dated_by_itself_and_the_grid_knows_what_it_cannot_draw() {
    let bx = |kind: &[u8; 4], body: &[u8]| [&((8 + body.len()) as u32).to_be_bytes()[..], kind, body].concat();
    let made: i64 = 1_560_000_000; // June 2019
    let mut mvhd = vec![0u8; 100];
    mvhd[4..8].copy_from_slice(&((made + 2_082_844_800) as u32).to_be_bytes());
    mvhd[12..16].copy_from_slice(&600u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&1200u32.to_be_bytes());
    let video = [bx(b"ftyp", b"isom\0\0\0\0isom"), bx(b"moov", &bx(b"mvhd", &mvhd)), bx(b"mdat", &[7; 64])].concat();
    let heic = [bx(b"ftyp", b"heic\0\0\0\0mif1heic"), bx(b"meta", &[0; 32])].concat();
    let copied: i64 = 1_727_200_800; // the backup's copy, September 2024
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let a = ids(&one.add(&b, vec![up("clip.mp4", video, copied), up("IMG_1.HEIC", heic, copied), up("a.jpg", jpeg(1), copied)], T).unwrap());
    let (clip, heic, photo) = (a[0], a[1], a[2]);
    assert_eq!(one.get(&clip, false).unwrap().taken, made);
    assert_eq!(one.get(&heic, false).unwrap().taken, copied);
    assert_eq!(one.summary(View::Timeline, false).iter().map(|m| (m.month, m.count)).collect::<Vec<_>>(), vec![(202409, 2), (201906, 1)]);
    assert!(!one.has_tile(&clip) && !one.has_tile(&heic) && one.has_tile(&photo));
    // another device reads the same from the packs' tables
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    assert!(!two.has_tile(&clip) && !two.has_tile(&heic) && two.has_tile(&photo));
}

// David's library as 0.13 left it (2026-12-14): videos and HEIC dated by
// when their files were copied, no grid picture. The dating pass reads each
// once from the file itself and moves only those a later copy dated; a
// frame of their own gives them tiles, through the same packs
#[test]
fn the_dating_pass_moves_copy_dated_videos_and_frames_give_them_tiles() {
    let bx = |kind: &[u8; 4], body: &[u8]| [&((8 + body.len()) as u32).to_be_bytes()[..], kind, body].concat();
    let video = |made: i64| {
        let mut mvhd = vec![0u8; 100];
        mvhd[4..8].copy_from_slice(&((made + 2_082_844_800) as u32).to_be_bytes());
        [bx(b"ftyp", b"isom\0\0\0\0isom"), bx(b"moov", &bx(b"mvhd", &mvhd)), bx(b"mdat", &[made as u8; 64])].concat()
    };
    let heic = [bx(b"ftyp", b"heic\0\0\0\0mif1heic"), bx(b"meta", &[0; 32])].concat();
    let (made, copied, ente): (i64, i64, i64) = (1_560_000_000, 1_727_200_800, 1_560_003_600);
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let a = ids(&one.add(&b, vec![up("old.mp4", video(made), copied), up("ente.mp4", video(made + 7), copied), up("IMG_2.HEIC", heic, copied), up("a.jpg", jpeg(1), copied)], T).unwrap());
    let (old, from_ente, heic, photo) = (a[0], a[1], a[2], a[3]);
    // as 0.13 wrote them: the copy's date, or an import record's (an hour
    // after the video's own, as Ente's can be), and never read again
    for i in one.lib.items.values_mut() {
        if i.id == old || i.id == heic { i.taken = copied; }
        if i.id == from_ente { i.taken = ente; }
        i.dated = false;
        b.put(&entry_name(&i.id), &serde_json::to_vec(i).unwrap()).unwrap();
    }
    assert_eq!(one.undated().len(), 3, "videos and HEIC only");
    for id in one.undated() {
        let own = one.own_date(&b, &id).unwrap();
        one.redate(&b, &id, own, T + 10).unwrap();
    }
    assert!(one.undated().is_empty(), "read once");
    let taken = |p: &Photos, id: &[u8; 32]| p.get(id, false).unwrap().taken;
    assert_eq!((taken(&one, &old), taken(&one, &from_ente), taken(&one, &heic), taken(&one, &photo)), (made, ente, copied, copied));
    // another device reads the moved date, and nothing left to do
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    assert_eq!(taken(&two, &old), made);
    assert!(two.undated().is_empty());

    // a frame of its own: tiles in the month it now shows under, a screen picture
    let mut want: Vec<[u8; 32]> = vec![old, from_ente, heic];
    want.sort();
    let mut got = one.pictureless();
    got.sort();
    assert_eq!(got, want);
    let (src, total) = one.frame_source(&b, &old).unwrap();
    assert_eq!((src.len() as u64, total), (total, video(made).len() as u64));
    one.add_frame(&b, &old, &jpeg(9)).unwrap();
    assert!(one.has_tile(&old) && !one.pictureless().contains(&old));
    for size in [Size::Grid, Size::Grid2x, Size::Screen] { assert!(one.image(&b, size, &old, false).unwrap().starts_with(&[0xff, 0xd8]), "{size:?}"); }
    two.refresh(&b).unwrap();
    assert!(two.has_tile(&old) && two.image(&b, Size::Grid, &old, false).is_ok());
    // a frame that is no picture is refused, nothing written
    assert!(one.add_frame(&b, &heic, b"not a jpeg").is_err() && !one.has_tile(&heic));
    // emptied from Trash, its tiles leave their pack
    one.change(&b, &old, T + 20, |l| l.trash(&old, T + 20)).unwrap();
    one.purge(&b, T + 30, true, false).unwrap();
    assert!(!one.has_tile(&old));
}

// Camera raw: an import's NEF gets its grid picture from the JPEG it
// carries, upright, dated by its own EXIF beside its JPEG twin. One an
// earlier version left without a picture (and called something else) gets
// one on the mending pass, its original read in two small parts, never
// whole, and moved to the date the camera wrote
#[test]
fn raw_files_get_pictures_from_their_own_preview() {
    #[derive(Default)]
    struct Reads { m: Mem, whole: Mutex<Vec<String>>, ranged: Mutex<u64> }
    impl Blobs for Reads {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.whole.lock().unwrap().push(n.to_string()); self.m.get(n) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.m.put(n, b) }
        fn delete(&self, n: &str) -> Result<(), String> { self.m.delete(n) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.m.list(p) }
        fn age(&self) -> Option<i64> { Some(0) }
        fn get_range(&self, n: &str, at: u64, len: u64) -> Result<Vec<u8>, String> {
            let all = self.m.get(n)?;
            let (a, e) = ((at as usize).min(all.len()), ((at + len) as usize).min(all.len()));
            *self.ranged.lock().unwrap() += (e - a) as u64;
            Ok(all[a..e].to_vec())
        }
    }
    let b = Reads::default();
    let d = tempfile::tempdir().unwrap();
    let mut one = device(d.path());
    // a landscape preview, turned a quarter by the raw's orientation
    let pic = image::RgbImage::from_fn(640, 480, |x, _| image::Rgb([(x / 3) as u8, 90, 200]));
    let mut preview = Vec::new();
    jpeg_encoder::Encoder::new(&mut preview, 85).encode(pic.as_raw(), 640, 480, jpeg_encoder::ColorType::Rgb).unwrap();
    let nef = |seed: u8| { let mut n = commonty_photos_core::raw::sample(&preview, 6, "2024:09:29 21:41:45"); n.push(seed); n };
    let when = exif::parse_local("2024:09:29 21:41:45").unwrap();
    let a = ids(&one.add(&b, vec![up("DSC_6052.NEF", nef(1), T), up("DSC_6052.JPG", jpeg(1), when)], T).unwrap());
    let raw = one.library().get(&a[0]).unwrap().clone();
    assert_eq!((raw.media, raw.kind.as_str(), raw.taken, raw.width, raw.height), (2, "rawtiff", when, 480, 640));
    assert_eq!(raw.camera.as_deref(), Some("NIKON Z 50"));
    assert!(one.has_tile(&a[0]) && one.rawless().is_empty());
    let screen = image::load_from_memory(&one.image(&b, Size::Screen, &a[0], false).unwrap()).unwrap();
    assert_eq!((screen.width(), screen.height()), (480, 640), "upright");

    // as an earlier version left one: no picture, dated by its copy, and
    // called by another kind
    let c = ids(&one.add(&b, vec![up("DSC_7000.NEF", nef(2), T)], T).unwrap())[0];
    let hex = hex::encode(c);
    one.packs.at.retain(|k, _| !k.ends_with(&hex));
    let item = one.lib.items.get_mut(&hex).unwrap();
    (item.media, item.kind, item.taken, item.width) = (0, "other".into(), when + 100 * 86_400, 0);
    assert_eq!(one.rawless(), vec![c]);
    b.whole.lock().unwrap().clear();
    *b.ranged.lock().unwrap() = 0;
    let p = one.raw_picture(&b, &c).unwrap().expect("its preview");
    assert_eq!(p.jpeg, preview);
    assert!(b.whole.lock().unwrap().is_empty(), "read whole: {:?}", b.whole.lock().unwrap());
    assert!(*b.ranged.lock().unwrap() < nef(2).len() as u64 + preview.len() as u64 + 64);
    let r = commonty_photos_render::picture(&p.jpeg, p.details.orientation.unwrap_or(1)).unwrap();
    one.add_raw(&b, &c, &p, &r, T + 10).unwrap();
    let item = one.library().get(&c).unwrap();
    assert_eq!((item.media, item.kind.as_str(), item.taken, item.width, item.height), (2, "rawtiff", when, 480, 640));
    assert!(one.has_tile(&c) && one.rawless().is_empty());
    assert!(one.image(&b, Size::Grid, &c, false).unwrap().starts_with(&[0xff, 0xd8]));
    // another device sees it too
    let d2 = tempfile::tempdir().unwrap();
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    assert!(two.has_tile(&c) && two.library().get(&c).unwrap().media == 2);

    // a raw with no preview it can draw (lossless data only) is none
    let mut bare = nef(3);
    bare[512 + 3] = 0xc3;
    let x = ids(&one.add(&b, vec![up("DSC_7001.NEF", bare, T)], T).unwrap())[0];
    assert!(!one.has_tile(&x));
    assert!(one.raw_picture(&b, &x).unwrap().is_none());
}

#[test]
fn one_bad_entry_stops_nothing_else_and_nothing_is_freed_meanwhile() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut one = device(d1.path());
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    let name = entry_name(&a[0]);
    let good = b.get(&name).unwrap();
    b.put(&name, b"half an ent").unwrap();
    one.change(&b, &a[1], T + 1, |l| l.favourite(&a[1], true)).unwrap();
    two.refresh(&b).unwrap();
    assert_eq!(two.unread(), 1);
    assert!(two.library().get(&a[1]).unwrap().favourite, "the others are read");
    assert!(two.library().get(&a[0]).is_some(), "as it was last read");
    assert!(two.gc(&b, T + GRACE).is_err(), "it may refer to a marked original");
    b.put(&name, &good).unwrap();
    two.refresh(&b).unwrap();
    assert_eq!(two.unread(), 0);
    two.gc(&b, T + GRACE).unwrap();
}

// A store that takes `left` more writes and then no more, as a full disk
struct Fills<'a> { mem: &'a Mem, left: std::sync::atomic::AtomicUsize }
impl<'a> Fills<'a> {
    fn after(mem: &'a Mem, n: usize) -> Fills<'a> { Fills { mem, left: n.into() } }
    #[allow(deprecated)] // fetch_update supports the repository's Rust 1.85 MSRV.
    fn room(&self) -> Result<(), String> {
        self.left.fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |n| n.checked_sub(1)).map(drop).map_err(|_| "no storage space".into())
    }
}
impl Blobs for Fills<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.mem.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.room()?; self.mem.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.room()?; self.mem.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.mem.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

fn in_packs(b: &Mem, id: &[u8; 32]) -> usize {
    b.list("photos/p/").unwrap().iter().filter(|(n, _)| pack::table(&b.get(n).unwrap()).unwrap().iter().any(|(i, _)| i == id)).count()
}
fn has(b: &Mem, name: &str) -> bool { b.list(name).unwrap().iter().any(|(n, _)| n == name) }

// Whichever write finds no room, each file of a batch is told for itself: one
// said to be stored is there with its thumbnails, one said to have failed has
// no entry
#[test]
fn a_batch_says_which_were_stored_wherever_the_disk_fills() {
    for n in 0.. {
        let b = Mem::default();
        let d = tempfile::tempdir().unwrap();
        let mut p = device(d.path());
        let full = Fills::after(&b, n);
        let added = p.add(&full, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T), up("c.jpg", jpeg(3), T)], T).unwrap_or_else(|e| panic!("the whole batch failed at write {n}: {e}"));
        let stored: Vec<[u8; 32]> = added.iter().filter_map(|a| match a { Added::Entry { id, .. } => Some(*id), Added::Failed(_) => None }).collect();
        let entries = b.list("photos/e/").unwrap();
        assert_eq!(entries.len(), stored.len(), "write {n}: {added:?}");
        for id in &stored {
            assert!(has(&b, &entry_name(id)), "write {n}");
            assert_eq!(in_packs(&b, id), 2, "stored without its thumbnails, write {n}");
        }
        if stored.len() == 3 { break; }
    }
}

fn parts(p: &Packs) -> serde_json::Value { serde_json::to_value(p).unwrap() }

// every way the library changes here or elsewhere, in any order: what a
// restart opens is what was there before it, though a change of one photo
// writes that photo alone
#[test]
fn a_restart_opens_the_library_as_it_was_after_any_change() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (mut p, mut other) = (device(d1.path()), device(d2.path()));
    let same = |p: &Photos, dir: &Path, step: &str| {
        let again = device(dir);
        assert_eq!(*again.lib, *p.lib, "{step}");
        assert_eq!(*again.stamps, *p.stamps, "{step}");
        assert!(parts(&again.packs) == parts(&p.packs) && again.seen_marks == p.seen_marks && again.last_weekly == p.last_weekly, "{step}");
    };
    // enough of them for a change not to write them all
    p.add(&b, (0..80).map(|i| up(&format!("{i}.bin"), format!("no picture {i}").into_bytes(), T)).collect(), T).unwrap();
    let all = ids(&p.add(&b, (0..6).map(|i| up(&format!("{i}.jpg"), jpeg(i), T + i64::from(i) * 90 * core::DAY)).collect(), T).unwrap());
    other.refresh(&b).unwrap();
    let (mut x, mut whole, mut n) = (5u64, 0, 6);
    for i in 0..400i64 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let (what, id, now) = ((x >> 33) % 10, all[(x >> 40) as usize % all.len()], T + i);
        let record = p.disk.get(STATE).unwrap();
        let who = if (x >> 50).is_multiple_of(3) { &mut other } else { &mut p };
        let there = who.lib.get(&id).is_some();
        match what {
            // the original of an entry gone on the other device may be on its way out
            0..=2 if there => drop(who.change(&b, &id, now, |l| { let on = !l.get(&id).unwrap().favourite; l.favourite(&id, on) })),
            3 if there => drop(who.change(&b, &id, now, |l| l.caption(&id, Some(format!("step {i}"))))),
            4 => drop(who.album(&b, &format!("a{}", i % 3), |l| if l.albums.contains_key(&format!("a{}", i % 3)) { l.albums.remove(&format!("a{}", i % 3)); Ok(()) } else { l.album_new(&format!("a{}", i % 3), "an album", now) })),
            5 => who.set_trash_days(&b, 7 + (i as u32) % 20).unwrap(),
            6 if there && i % 4 == 0 => drop(who.change(&b, &id, now, |l| l.trash(&id, now))),
            7 if i % 5 == 0 => drop(who.purge(&b, now, true, true)),
            8 if i % 5 == 0 => { n += 1; drop(who.add(&b, vec![up("new.jpg", jpeg(n), T)], now).unwrap()) }
            9 if i % 9 == 0 => drop(who.weekly(&b, now + i * core::DAY).unwrap()),
            _ => p.refresh(&b).unwrap(),
        }
        whole += u32::from(p.disk.get(STATE).unwrap() != record);
        same(&p, d1.path(), &format!("step {i}, {what}"));
        same(&other, d2.path(), &format!("step {i}, {what}, the other"));
        // from here as an older version would: it knows of no file beside
        if i % 40 == 0 {
            let d = tempfile::tempdir().unwrap();
            let old = device(d.path());
            old.disk.put(STATE, &p.disk.get(STATE).unwrap()).unwrap();
            let mut old = device(d.path());
            old.refresh(&b).unwrap();
            p.refresh(&b).unwrap();
            assert!(*old.lib == *p.lib && *old.stamps == *p.stamps && parts(&old.packs) == parts(&p.packs), "step {i}: read again from an older record");
        }
    }
    assert!(whole < 150, "the whole record written {whole} times of 400");
}

// Reading the library again takes steps by the photos, not by their square
// (50,000 photos: 8 seconds of comparing names at every sync). Counted, not timed
#[test]
#[allow(clippy::mutable_key_type)] // the counter in a name has no part in its order
fn reading_again_grows_with_the_photos_not_their_square() {
    use std::cell::Cell;
    #[derive(Clone)]
    struct Name<'a>(u32, &'a Cell<u64>);
    impl Ord for Name<'_> {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering { self.1.set(self.1.get() + 1); self.0.cmp(&o.0) }
    }
    impl PartialOrd for Name<'_> { fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) } }
    impl PartialEq for Name<'_> { fn eq(&self, o: &Self) -> bool { self.cmp(o).is_eq() } }
    impl Eq for Name<'_> {}
    let steps = [1_000u32, 16_000].map(|n| {
        let compared = Cell::new(0);
        let listed: Vec<_> = (0..n).filter(|i| i % 10 != 3).map(|i| (Name(i, &compared), ())).collect();
        let mut noted: BTreeMap<_, _> = (0..n).map(|i| (Name(i, &compared), ())).collect();
        compared.set(0);
        only_listed(&mut noted, &listed);
        let steps = compared.get();
        assert!(noted.keys().map(|k| k.0).eq((0..n).filter(|i| i % 10 != 3)));
        steps
    });
    // 16 times the photos: 16 times the steps, and a little for the deeper tree
    assert!(steps[1] < steps[0] * 32, "{steps:?}");

    // and storage is asked as often for many photos as for few
    #[derive(Default)]
    struct Asked(Mem, Mutex<Vec<String>>);
    impl Blobs for Asked {
        fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.1.lock().unwrap().push(format!("get {name}")); self.0.get(name) }
        fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.put(name, bytes) }
        fn delete(&self, name: &str) -> Result<(), String> { self.0.delete(name) }
        fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { self.1.lock().unwrap().push(format!("list {prefix}")); self.0.list(prefix) }
        fn age(&self) -> Option<i64> { self.0.age() }
    }
    let asked = [2, 12].map(|n| {
        let b = Asked::default();
        let d = tempfile::tempdir().unwrap();
        let mut p = device(d.path());
        ids(&p.add(&b, (0..n).map(|i| up(&format!("{i}.txt"), vec![i as u8; 9], T + i64::from(i))).collect(), T).unwrap());
        p.refresh(&b).unwrap();
        b.1.lock().unwrap().clear();
        p.refresh(&b).unwrap();
        b.1.into_inner().unwrap()
    });
    assert_eq!(asked[0], asked[1]);
}

#[test]
fn a_change_is_written_alone_and_is_there_after_a_sudden_stop() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut one = device(dir.path());
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    let whole = one.disk.get(STATE).unwrap();
    one.change(&b, &a[0], T + 1, |l| l.hide(&a[0], true)).unwrap();
    assert_eq!(one.disk.get(STATE).unwrap(), whole, "20,000 photos written again for one change");
    // stopped, opened, changed again, stopped: both are there, the hidden one hidden
    let mut two = device(dir.path());
    assert_eq!(two.month(View::Timeline, two.summary(View::Timeline, false)[0].month, false).len(), 1, "a hidden photo shows again");
    two.change(&b, &a[1], T + 2, |l| l.favourite(&a[1], true)).unwrap();
    let mut three = device(dir.path());
    assert!(three.lib.get(&a[0]).unwrap().hidden && three.lib.get(&a[1]).unwrap().favourite);
    // once the whole is written, nothing is noted beside it
    three.save().unwrap();
    assert_eq!(three.disk.get(SINCE).unwrap(), b"[]");
    let four = device(dir.path());
    assert!(four.lib.get(&a[0]).unwrap().hidden && four.lib.get(&a[1]).unwrap().favourite);
    // an older note says nothing over a newer record, and brings back nothing gone
    let mut old = four.lib.get(&a[0]).unwrap().clone();
    (old.hidden, old.changed) = (false, T);
    let mut gone = old.clone();
    (gone.id, gone.changed) = ([5; 32], T + 50);
    four.disk.put(SINCE, &serde_json::to_vec(&vec![old, gone]).unwrap()).unwrap();
    let five = device(dir.path());
    assert!(five.lib.get(&a[0]).unwrap().hidden && five.lib.get(&[5; 32]).is_none());
}

#[test]
fn a_note_written_late_takes_nothing_newer_away() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut one = device(dir.path());
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap())[0];
    let early = one.note();
    one.change(&b, &a, T + 1, |l| l.favourite(&a, true)).unwrap();
    early.keep().unwrap();
    assert!(device(dir.path()).lib.get(&a).unwrap().favourite, "changed after the note was taken");
    let early = one.note();
    one.change(&b, &a, T + 2, |l| l.hide(&a, true)).unwrap();
    one.save().unwrap();
    early.keep().unwrap();
    assert!(device(dir.path()).lib.get(&a).unwrap().hidden, "an older note written over a newer record");
}

#[test]
fn storage_is_read_with_the_library_let_go_and_nothing_new_writes_nothing() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (mut one, mut two) = (device(d1.path()), device(d2.path()));
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T)], T).unwrap());
    let look = two.look().read(&b).unwrap();
    assert_eq!(two.take(look), Some(true));
    assert_eq!(two.lib.items.len(), 2);
    let look = two.look().read(&b).unwrap();
    assert_eq!(two.take(look), Some(false), "nothing new");
    // changed here while storage was read: that look is not taken, the next is
    let look = two.look();
    two.change(&b, &a[0], T + 1, |l| l.favourite(&a[0], true)).unwrap();
    let look = look.read(&b).unwrap();
    assert_eq!(two.take(look), None);
    assert!(two.lib.get(&a[0]).unwrap().favourite);
    let look = two.look().read(&b).unwrap();
    assert!(two.take(look).is_some() && two.lib.get(&a[0]).unwrap().favourite);
}

// a read holds no lock, so its bytes can come after a change let them go
#[test]
fn a_read_begun_before_a_change_keeps_nothing_of_what_it_let_go() {
    let dir = tempfile::tempdir().unwrap();
    let before = Photos::open(dir.path(), [1; 32], [2; 32]).unwrap();
    let mut change = before.clone();
    change.turn += 1;
    change.let_go("photos/s/gone");
    let kept = |p: &Photos, name: &str| { let mut k = false; p.keeping(name, || k = true); k };
    assert!(!kept(&before, "photos/s/gone"), "kept after its photo was gone");
    assert!(kept(&before, "photos/s/other") && kept(&change, "photos/s/gone"));
}

// a change is made on a copy; one that broke off after it was written down
// leaves the library before it, whose next note must not count as older
#[test]
fn a_note_after_a_copy_that_was_let_go_is_still_written() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut one = device(dir.path());
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap())[0];
    let mut copy = one.clone();
    for _ in 0..3 { copy.save().unwrap(); }
    drop(copy);
    one.change(&b, &a, T + 1, |l| l.hide(&a, true)).unwrap();
    one.save().unwrap();
    assert!(one.disk.get(SINCE).is_none_or(|s| s == b"[]"), "noted alone still: the whole was taken for an older one");
    assert!(device(dir.path()).lib.get(&a).unwrap().hidden);
}

// Trash emptied moves other photos' tiles to other packs before the change is
// in place: a tile asked for then comes, and is not blank
#[test]
fn a_tile_that_moves_with_a_change_under_way_comes_all_the_same() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut one = device(dir.path());
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap())[0];
    let tile = one.image(&b, Size::Grid, &a, false).unwrap();
    let month = month_of(one.get(&a, false).unwrap());
    let lib = crate::Shared::new(one);
    let ((moved, has_moved), (go, let_go)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    std::thread::scope(|s| {
        let (lib, b, tile) = (&lib, &b, &tile);
        s.spawn(move || {
            let mut change = lib.write();
            change.write_packs(b, Size::Grid, month, Vec::new(), 7, vec![(a, tile.clone())]).unwrap();
            moved.send(()).unwrap();
            let _ = let_go.recv();
        });
        has_moved.recv().unwrap();
        assert!(lib.read().image(b, Size::Grid, &a, false).is_err(), "the tile never moved");
        let asked = s.spawn(move || lib.image(b, Size::Grid, &a, false));
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(go);
        assert_eq!(&asked.join().unwrap().unwrap(), tile);
        // one not there at all is said to be so, with nothing under way
        assert!(lib.image(b, Size::Grid, &[9; 32], false).is_err());
    });
}

// a video without a picture has no tile: asked for during a long change, it is
// said so at once, and takes no place from the tiles that are there
#[test]
fn a_photo_without_a_tile_waits_for_no_change() {
    let (b, dir) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut one = device(dir.path());
    let a = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap())[0];
    one.packs.at.remove(&at_key(Size::Grid, &a));
    let lib = crate::Shared::new(one);
    let (said, hears) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let change = lib.write();
        let (lib, b) = (&lib, &b);
        s.spawn(move || said.send(lib.image(b, Size::Grid, &a, false)));
        let answer = hears.recv_timeout(std::time::Duration::from_secs(10));
        drop(change);
        assert!(matches!(answer, Ok(Err(_))), "it waited for the change: {answer:?}");
    });
}

// What the released app 0.14 does with an album: it lists "photos/a/" and
// reads and writes a name, photos and a date, nothing else
#[test]
fn an_older_app_rewriting_an_album_leaves_its_details() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Old { name: String, items: Vec<String>, #[serde(default)] created: i64 }
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut new = device(d1.path());
    let photos = ids(&new.add(&b, vec![up("a.jpg", jpeg(1), T), up("b.jpg", jpeg(2), T + 100)], T).unwrap());
    let album = "a".repeat(32);
    new.album(&b, &album, |l| { l.album_new(&album, "Acadia", T)?; l.album_add(&album, &photos[..1]) }).unwrap();
    new.album_details(&b, &album, |d| { d.about = "Cabin".into(); d.by_hand = true; d.cover = Some(hex::encode(photos[0])); }).unwrap();
    let details = new.album_kept(&album).unwrap().1;
    // 0.14 sees the one album, renames it and adds a photo
    assert_eq!(b.list("photos/a/").unwrap().iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), [format!("photos/a/{album}")]);
    let mut old: Old = serde_json::from_slice(&b.get(&format!("photos/a/{album}")).unwrap()).unwrap();
    old.name = "Maine".into();
    old.items.push(hex::encode(photos[1]));
    b.put(&format!("photos/a/{album}"), &serde_json::to_vec(&old).unwrap()).unwrap();
    let mut two = device(d2.path());
    two.refresh(&b).unwrap();
    let (was, kept) = two.album_kept(&album).unwrap();
    assert_eq!((was.name.as_str(), was.items.len(), kept), ("Maine", 2, details));
    // and deletes it: only its own file, so the details are left and no album comes back
    b.delete(&format!("photos/a/{album}")).unwrap();
    two.refresh(&b).unwrap();
    assert!(two.albums_shown(false).is_empty() && two.unread() == 0);
}

#[test]
fn a_cover_set_here_keeps_the_description_another_device_wrote_and_this_one_has_not_read() {
    let b = Mem::default();
    let (d1, d2) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (mut one, mut two) = (device(d1.path()), device(d2.path()));
    let photos = ids(&one.add(&b, vec![up("a.jpg", jpeg(1), T)], T).unwrap());
    let album = "e".repeat(32);
    one.album(&b, &album, |l| { l.album_new(&album, "Acadia", T)?; l.album_add(&album, &photos) }).unwrap();
    two.refresh(&b).unwrap();
    one.album_details(&b, &album, |d| d.about = "Cabin".into()).unwrap();
    two.album_details(&b, &album, |d| d.cover = Some(hex::encode(photos[0]))).unwrap();
    let kept = two.album_kept(&album).unwrap().1;
    assert_eq!((kept.about.as_str(), kept.cover), ("Cabin", Some(hex::encode(photos[0]))));
}

#[test]
fn a_live_photos_two_files_are_one_photo_however_they_come_in() {
    use commonty_photos_core::live::samples::{film, picture};
    const MARK: &str = "8D3F2A10-9C4B-4E57-A6B1-0F2E3D4C5B6A";
    let (pic, mov) = (("IMG_1.JPG", picture(MARK)), ("IMG_1.MOV", film(MARK, true)));
    for (first, then) in [(&pic, &mov), (&mov, &pic)] {
        // one call after the other, as an iPhone hands them over; then both at once
        for at_once in [false, true] {
            let b = Mem::default();
            let (d, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let mut p = device(d.path());
            let files = vec![up(first.0, first.1.clone(), T), up(then.0, then.1.clone(), T)];
            let got: Vec<[u8; 32]> = if at_once { ids(&p.add(&b, files, T).unwrap()) } else { files.into_iter().flat_map(|f| ids(&p.add(&b, vec![f], T).unwrap())).collect() };
            let (still, moving) = if first.0 == "IMG_1.JPG" { (got[0], got[1]) } else { (got[1], got[0]) };
            for shown in [&p, &{ let mut q = device(other.path()); q.refresh(&b).unwrap(); q }] {
                assert_eq!((shown.listed(View::Timeline, false).len(), shown.library().parts(&still)), (1, vec![moving]), "{} first, at once: {at_once}", first.0);
            }
            // both files are there as they came
            assert_eq!((p.original(&b, &still, false).unwrap(), p.original(&b, &moving, false).unwrap()), (pic.1.clone(), mov.1.clone()));
        }
    }
    // a film of another day with the same mark, and one that is cut short, stay as they are
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    ids(&p.add(&b, vec![up(pic.0, pic.1.clone(), T), up(mov.0, mov.1.clone(), T + 3 * 86_400), up("b.MOV", mov.1[..mov.1.len() - 9].to_vec(), T)], T).unwrap());
    assert_eq!(p.listed(View::Timeline, false).len(), 3);
}

#[test]
fn live_photos_an_earlier_version_kept_as_two_are_joined() {
    use commonty_photos_core::live::samples::{film, picture};
    const MARK: &str = "8D3F2A10-9C4B-4E57-A6B1-0F2E3D4C5B6A";
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    // as an earlier version left them: nothing asked, nothing joined
    let got: Vec<[u8; 32]> = [("IMG_1.JPG", picture(MARK)), ("IMG_1.MOV", film(MARK, true)), ("other.jpg", jpeg(4))].into_iter().flat_map(|(n, f)| ids(&p.add(&b, vec![up(n, f, if n == "other.jpg" { T + 7000 } else { T })], T).unwrap())).collect();
    for id in &got { p.change(&b, id, T, |l| { let i = l.items.get_mut(&hex::encode(id)).unwrap(); for k in ["mark", "looked", "with"] { i.other.remove(k); } Ok(()) }).unwrap(); }
    assert_eq!(p.listed(View::Timeline, false).len(), 3);
    let mut asked = Vec::new();
    while let Some(id) = p.library().unasked().first().copied() {
        let m = p.own_moment(&b, &id).unwrap();
        p.asked(&b, &id, &m, T + 1).unwrap();
        asked.push(id);
    }
    assert_eq!(asked, [got[1], got[0]], "the film, then its picture, and no other");
    assert_eq!((p.listed(View::Timeline, false).len(), p.library().parts(&got[0])), (2, vec![got[1]]));
}

#[test]
fn a_pictures_film_is_read_beside_it_or_out_of_it_and_never_under_an_edit() {
    use commonty_photos_core::live::samples::{film, picture};
    const MARK: &str = "8D3F2A10-9C4B-4E57-A6B1-0F2E3D4C5B6A";
    let b = Mem::default();
    let d = tempfile::tempdir().unwrap();
    let mut p = device(d.path());
    let f = film(MARK, false);
    // one as an iPhone has it, and one with its film inside, as older Pixels do
    let said = format!("http://ns.adobe.com/xap/1.0/\0<rdf:Description GCamera:MicroVideoOffset=\"{}\"/>", f.len());
    let j = jpeg(6);
    let pixel = [&j[..2], &[0xff, 0xe1], &(said.len() as u16 + 2).to_be_bytes(), said.as_bytes(), &j[2..], &f].concat();
    let a = ids(&p.add(&b, vec![up("IMG_1.JPG", picture(MARK), T), up("IMG_1.MOV", f.clone(), T), up("MVIMG_2.jpg", pixel.clone(), T + 500), up("c.jpg", jpeg(7), T + 900)], T).unwrap());
    let whole = |p: &Photos, id: &[u8; 32]| p.film_range(&b, id, false, 0, 1 << 20).map(|(x, total)| { assert_eq!(x.len() as u64, total); x });
    // the same film, its index first or as it was
    let same = |x: Vec<u8>| { let (mut x, mut f) = (x, f.clone()); x.sort(); f.sort(); x == f };
    assert!(same(whole(&p, &a[0]).unwrap()) && same(whole(&p, &a[2]).unwrap()));
    assert_eq!(p.film_range(&b, &a[2], false, 5, 7).unwrap().0, whole(&p, &a[2]).unwrap()[5..12]);
    assert!(p.film_range(&b, &a[2], false, f.len() as u64, 7).is_err() && whole(&p, &a[3]).is_err());
    assert_eq!(p.library().moving().into_iter().collect::<BTreeSet<_>>(), [a[0], a[2]].into());
    assert_eq!(p.original(&b, &a[2], false).unwrap(), pixel);
    // covered or cut: the film shows what that hides, so it is not given
    for id in [&a[0], &a[2]] {
        p.change(&b, id, T + 1, |l| { l.items.get_mut(&hex::encode(id)).unwrap().edits = Some(Default::default()); Ok(()) }).unwrap();
        assert!(whole(&p, id).is_err());
    }
    // hidden with its picture, also where it was read before
    p.change(&b, &a[2], T + 2, |l| { l.items.get_mut(&hex::encode(a[2])).unwrap().edits = None; l.hide(&a[2], true) }).unwrap();
    assert!(whole(&p, &a[2]).is_err());
}

// a box that counts the entries asked of it
struct Counted<'a>(&'a Mem, Mutex<usize>);
impl Blobs for Counted<'_> {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { if n.starts_with("photos/e/") { *self.1.lock().unwrap() += 1; } self.0.get(n) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

struct OutOfReach<'a>(&'a Mem, Mutex<usize>);
impl Blobs for OutOfReach<'_> {
    fn get(&self, _: &str) -> Result<Vec<u8>, String> { *self.1.lock().unwrap() += 1; Err("the box is away".into()) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.0.put(n, b) }
    fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { self.0.list(p) }
    fn age(&self) -> Option<i64> { Some(0) }
}

// every photo listed, no box in reach: a few tries and an error the page asks
// again on, not one try a photo; then the whole library once they answer
#[test]
fn a_new_device_out_of_reach_gives_up_soon_and_reads_it_all_later() {
    let (b, d) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut first = device(&d.path().join("first"));
    first.add(&b, (0..60).map(|i| up(&format!("{i}.jpg"), jpeg(i + 1), 1_700_000_000 + i as i64)).collect(), 1_700_000_100).unwrap();
    first.refresh(&b).unwrap();
    first.keep_index(&b).unwrap();
    let away = OutOfReach(&b, Mutex::new(0));
    let mut new = device(&d.path().join("new"));
    assert!(new.refresh(&away).is_err());
    assert!(*away.1.lock().unwrap() <= 6, "{} tries", away.1.lock().unwrap());
    new.refresh(&b).unwrap();
    assert_eq!(new.library(), first.library());
}

#[test]
fn a_new_device_reads_the_library_from_one_file_and_then_only_what_changed() {
    let (b, d) = (Mem::default(), tempfile::tempdir().unwrap());
    let mut first = device(&d.path().join("first"));
    let all = ids(&first.add(&b, (0..60).map(|i| up(&format!("{i}.jpg"), jpeg(i + 1), 1_700_000_000 + i as i64)).collect(), 1_700_000_100).unwrap());
    first.refresh(&b).unwrap();
    first.keep_index(&b).unwrap();
    first.change(&b, &all[3], 1_700_000_200, |l| l.caption(&all[3], Some("beach".into()))).unwrap();

    let c = Counted(&b, Mutex::new(0));
    let mut new = device(&d.path().join("new"));
    new.refresh(&c).unwrap();
    assert_eq!(*c.1.lock().unwrap(), 1, "the one changed since");
    assert_eq!(new.library(), { first.refresh(&b).unwrap(); first.library() });
    assert!(new.has_tile(&all[0]));

    // a device that had read a part: the rest comes from the file too
    let c = Counted(&b, Mutex::new(0));
    let mut part = device(&d.path().join("part"));
    part.refresh(&b).unwrap();
    let held: Vec<String> = part.stamps.keys().skip(5).cloned().collect();
    for n in held { part.stamps.remove(&n); part.lib.items.remove(n.trim_start_matches("photos/e/")); }
    part.refresh(&c).unwrap();
    assert!(*c.1.lock().unwrap() <= 1, "the one changed since");
    assert_eq!(part.library(), first.library());

    // one file that does not read stops nothing
    let index = b.get(INDEX).unwrap();
    b.put(INDEX, b"{").unwrap();
    let mut other = device(&d.path().join("other"));
    other.refresh(&b).unwrap();
    assert_eq!(other.library(), first.library());
    b.put(INDEX, &index).unwrap();

    // gone for good: nothing of it stays in the file
    let name = hex::encode(all[5]);
    assert!(String::from_utf8_lossy(&b.get(INDEX).unwrap()).contains(&name));
    b.delete(&format!("photos/e/{name}")).unwrap();
    first.refresh(&b).unwrap();
    first.keep_index(&b).unwrap();
    assert!(!String::from_utf8_lossy(&b.get(INDEX).unwrap()).contains(&name));
}
