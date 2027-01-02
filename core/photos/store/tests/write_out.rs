//! A copy written out as a file of its own (photos.md, Saving an edit), where
//! another device, a cut-off or a second import comes between: no edit, file
//! or photo is lost, and nothing stays stored that no photo needs.
use commonty_photos_core::pack::Size;
use commonty_photos_core::{copies, recipe::{Recipe, Rect}};
use commonty_photos_pieces::Bare;
use commonty_photos_store::copies::{drawn, waiting, write_out, write_out_all};
use commonty_photos_store::library::{make, read_original, Upload};
use commonty_photos_store::{Added, Blobs, Photos, Shared};
use image::{Rgb, RgbImage};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[path = "common/mod.rs"]
mod common;

// storage; `left`: how many writes go through before the app ends; `refuse`: the
// boxes say once that what was sent is not stored
#[derive(Default)]
struct Mem { of: common::Mem, left: Mutex<Option<usize>>, refuse: Mutex<bool> }
impl Mem {
    fn step(&self) -> Result<(), String> {
        match &mut *self.left.lock().unwrap() { Some(0) => Err("ended".into()), Some(n) => { *n -= 1; Ok(()) } None => Ok(()) }
    }
    fn count(&self, prefix: &str) -> usize { self.list(prefix).unwrap().len() }
}
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.of.get(name) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.step()?; self.of.put(name, bytes) }
    fn delete(&self, name: &str) -> Result<(), String> { self.step()?; self.of.delete(name) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> { self.of.list(prefix) }
    fn sources_done(&self) -> Result<(), String> { if std::mem::take(&mut *self.refuse.lock().unwrap()) { Err("refused".into()) } else { Ok(()) } }
    fn age(&self) -> Option<i64> { Some(0) }
}

const T: i64 = 1_700_000_000;
const DAY: i64 = 86_400;
fn photo() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbImage::from_fn(400, 200, |x, _| if x >= 300 { Rgb([250, 10, 200]) } else { Rgb([120, 120, 120]) }).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
fn up() -> Upload { Upload { name: "a.png".into(), bytes: photo(), from: None, modified: T, given: Default::default() } }
fn open(b: &Mem, dir: &Path) -> Photos { let mut p = Photos::open(dir, [1; 32], [2; 32], b.of.world.facts(dir)).unwrap(); p.refresh(b).unwrap(); p }
// another device that has heard of everything
fn fresh(b: &Mem) -> Photos { let dir = b.of.world.dir(); b.of.world.home(&dir); b.of.world.sync_all(); open(b, &dir) }
fn crop(w: f32) -> Recipe { Recipe { crop: Some(Rect { x: 0.0, y: 0.0, w, h: 1.0 }), ..Recipe::default() } }
fn size(j: &[u8]) -> (u32, u32) { let i = image::load_from_memory(j).unwrap(); (i.width(), i.height()) }
// what a person sees of it, at full size
fn shown(b: &Mem, p: &Photos, id: &[u8; 32]) -> (u32, u32) {
    match drawn(p, b, &Bare, p.get(id, true).unwrap()).unwrap() { Some(d) => size(&d.file), None => size(&p.original(b, id, true).unwrap()) }
}
// a device's passes over the days from `day`, and what it has then
fn freed(b: &Mem, day: i64) -> Photos {
    let dir = b.of.world.dir();
    b.of.world.home(&dir);
    for d in day..day + 40 { open(b, &dir).letting().run(&b.of, T + d * DAY).unwrap(); }
    open(b, &dir)
}

// a library with a copy, cropped to half, whose original is not there any more
struct Left { p: Photos, dir: PathBuf, id: [u8; 32] }
fn orphan(b: &Mem) -> Left {
    b.of.now.store(T, std::sync::atomic::Ordering::SeqCst);
    let dir = b.of.world.dir();
    let mut p = open(b, &dir);
    let Added::Entry { id: of, .. } = p.add(b, vec![up()], T).unwrap()[0] else { panic!() };
    let pics = p.copied(b, &of, true).unwrap();
    let id = p.copy(b, &of, &crop(0.5), pics, T + 5).unwrap();
    p.change(b, &of, T + 6, |l| l.trash(&of, T + 6)).unwrap();
    p.purge(b, T + 6, true, true).unwrap();
    Left { p, dir, id }
}

#[test]
fn an_edit_from_another_device_is_written_out_and_not_the_one_before_it() {
    for all in [true, false] {
        let b = Mem::default();
        let Left { p, id, .. } = orphan(&b);
        fresh(&b).edit(&b, &id, T + 50, Some(crop(0.9))).unwrap();
        b.of.world.sync_all();
        let p = Shared::new(p);
        // this device has not read its library again
        if all { assert_eq!(write_out_all(&p, &b, &Bare, T + 100), 1); } else { assert_eq!(write_out(&p, &b, &Bare, &id, T + 100), Ok(true)); }
        let q = fresh(&b);
        assert!(q.get(&id, true).unwrap().edits.is_none());
        assert_eq!(size(&q.original(&b, &id, true).unwrap()), (360, 200));
    }
}

// where the film lies is said of the file the copy was of, not of this one
#[test]
fn a_copy_of_a_motion_photo_has_no_film_once_it_is_a_file() {
    let b = Mem::default();
    let Left { mut p, id, .. } = orphan(&b);
    let film = commonty_photos_core::live::Moment { mark: Some("8D3F".into()), inside: Some((5, 7)) };
    p.change(&b, &id, T + 50, |l| { l.items.get_mut(&id).unwrap().set_moment(&film); Ok(()) }).unwrap();
    assert_eq!(write_out(&Shared::new(p), &b, &Bare, &id, T + 100), Ok(true));
    let q = fresh(&b);
    let i = q.get(&id, true).unwrap();
    assert!(i.edits.is_none() && i.inside().is_none() && i.mark().is_none() && i.looked());
    assert!(q.library().moving().is_empty());
}

#[test]
fn an_edit_is_drawn_once_whoever_wrote_the_copy_out() {
    for what in ["favourite", "trash", "edit"] {
        let b = Mem::default();
        let Left { p, id, dir } = orphan(&b);
        let mut q = fresh(&b);
        assert_eq!(write_out(&Shared::new(p), &b, &Bare, &id, T + 100), Ok(true));
        // neither has heard of the other
        match what {
            "favourite" => q.change(&b, &id, T + 50, |l| l.favourite(&id, true)).unwrap(),
            "trash" => q.change(&b, &id, T + 50, |l| l.trash(&id, T + 50)).unwrap(),
            _ => { q.edit(&b, &id, T + 50, Some(crop(0.25))).unwrap(); }
        }
        b.of.world.sync_all();
        let want = if what == "edit" { (100, 200) } else { (200, 200) };
        let p = open(&b, &dir);
        let q = fresh(&b);
        let i = q.get(&id, true).unwrap();
        assert_eq!(i, p.get(&id, true).unwrap());
        assert_eq!((shown(&b, &q, &id), i.favourite, i.trashed.is_some()), (want, what == "favourite", what == "trash"), "{what}");
        assert_eq!(waiting(&q), what == "edit");
        // the file it is an edit of is needed until then
        let q = Shared::new(if what == "edit" { freed(&b, 1) } else { q });
        write_out_all(&q, &b, &Bare, T + 50 * DAY);
        // and as a file of its own, with only that stored in the end
        let r = freed(&b, 51);
        let i = r.get(&id, true).unwrap();
        assert!(i.edits.is_none() && copies::original_of(i).is_none() && !waiting(&r), "{what}");
        assert_eq!(size(&r.original(&b, &id, true).unwrap()), want, "{what}");
        for s in [Size::Screen, Size::Half] { let (w, h) = size(&r.image(&b, s, &id, true).unwrap()); assert!((w * want.1).abs_diff(h * want.0) < 3 * want.1, "{what} {s:?}: {w}x{h}"); }
        assert_eq!(b.count("photos/o/"), 1, "{what}");
    }
}

// edited again once it is a file of its own: that edit is of the picture as it
// is now. Of it and one of the file before, saved apart, one shows, the same on
// every device and on its own picture, and taken off neither comes back
#[test]
fn an_edit_of_the_new_file_and_one_of_the_old() {
    for first in [true, false] {
        let b = Mem::default();
        let Left { p, id, dir } = orphan(&b);
        let mut q = fresh(&b);
        assert_eq!(write_out(&Shared::new(p), &b, &Bare, &id, T + 100), Ok(true));
        let mut p = open(&b, &dir);
        for new in [first, !first] {
            if new { p.edit(&b, &id, T + 110, Some(crop(0.5))).unwrap(); } else { q.edit(&b, &id, T + 120, Some(crop(0.9))).unwrap(); }
        }
        assert_eq!((shown(&b, &p, &id), shown(&b, &q, &id)), ((100, 200), (360, 200)));
        b.of.world.sync_all();
        let mut r = fresh(&b);
        assert!([((100, 200), false), ((360, 200), true)].contains(&(shown(&b, &r, &id), waiting(&r))));
        assert_eq!(shown(&b, &r, &id), shown(&b, &open(&b, &dir), &id));
        assert!(r.edits(&id).unwrap().apart.is_empty(), "one of another picture can't be chosen");
        r.edit(&b, &id, T + 130, Some(crop(0.25))).unwrap();
        r.edit(&b, &id, T + 140, None).unwrap();
        assert_eq!((shown(&b, &r, &id), waiting(&r)), ((200, 200), false));
    }
}

// two write it out at once with another edit each, so there are two files:
// what is saved on one of them next is drawn on that one
#[test]
fn an_edit_of_a_file_another_took_the_place_of() {
    for late in [false, true] {
        let b = Mem::default();
        let Left { p, id, dir } = orphan(&b);
        let there = b.of.world.dir();
        b.of.world.home(&there);
        b.of.world.sync_all();
        let mut q = open(&b, &there);
        q.edit(&b, &id, T + 20, Some(crop(0.9))).unwrap();
        let (p, q) = (Shared::new(p), Shared::new(q));
        for w in if late { [&p, &q] } else { [&q, &p] } { assert_eq!(write_out(w, &b, &Bare, &id, T + 100), Ok(true)); }
        // on the one whose file gives way, whichever that is
        let (mut p, mut q) = (open(&b, &dir), open(&b, &there));
        p.edit(&b, &id, T + 200, Some(crop(0.5))).unwrap();
        q.edit(&b, &id, T + 210, Some(crop(0.5))).unwrap();
        b.of.world.sync_all();
        let r = fresh(&b);
        assert!([(100, 200), (180, 200)].contains(&shown(&b, &r, &id)));
        let want = shown(&b, &r, &id);
        let r = Shared::new(freed(&b, 1));
        write_out_all(&r, &b, &Bare, T + 50 * DAY);
        let r = freed(&b, 51);
        assert_eq!((shown(&b, &r, &id), waiting(&r), b.count("photos/o/")), (want, false, 1));
    }
}

// the other device was away for so long that the old original was freed: it is
// put back from storage's history, or where that has it no more, the picture
// there is stays
#[test]
fn an_edit_of_a_file_that_is_freed() {
    for kept in [true, false] {
        let b = Mem::default();
        let Left { p, id, .. } = orphan(&b);
        let away = b.of.world.dir();
        b.of.world.home(&away);
        b.of.world.sync_all();
        b.of.world.stop(&away);
        write_out(&Shared::new(p), &b, &Bare, &id, T + 100).unwrap();
        freed(&b, 1);
        assert_eq!(b.count("photos/o/"), 1);
        if !kept { for f in b.of.of().values_mut() { f.old.clear(); } }
        open(&b, &away).edit(&b, &id, T + 200, Some(crop(0.25))).unwrap();
        b.of.world.sync_all();
        let q = Shared::new(fresh(&b));
        // not before it was looked for
        assert_eq!(write_out_all(&q, &b, &Bare, T + 41 * DAY), 0);
        assert!(waiting(&q.read()));
        let q = Shared::new(freed(&b, 42));
        write_out_all(&q, &b, &Bare, T + 90 * DAY);
        let r = freed(&b, 91);
        assert_eq!((size(&r.original(&b, &id, true).unwrap()), r.get(&id, true).unwrap().edits.is_none(), waiting(&r)), (if kept { (100, 200) } else { (200, 200) }, true, false));
        assert_eq!(b.count("photos/o/"), 1);
    }
}

#[test]
fn a_file_brought_in_again_gets_an_entry_of_its_own_beside_a_copy() {
    let b = Mem::default();
    let Left { p, id, .. } = orphan(&b);
    let mut m = make(&p.fp_key(), up());
    let placed = p.place(&b, &mut m).unwrap();
    assert!(p.already(&placed).is_none(), "the copy is not that photo");
    let p = Shared::new(p);
    let ready = commonty_photos_store::library::store(&b, m, placed).unwrap();
    let Added::Entry { id: new, .. } = p.finish(&b, vec![ready], T + 9).unwrap()[0] else { panic!() };
    assert_eq!(write_out(&p, &b, &Bare, &id, T + 10), Ok(true));
    let q = freed(&b, 1);
    assert_eq!((q.original(&b, &new, true).unwrap(), b.count("photos/o/")), (photo(), 2));
}

// the original's entry did not come yet, or is in Trash: the copy stays one
#[test]
fn an_original_that_is_not_surely_gone_is_not_taken_for_gone() {
    let b = Mem::default();
    let dir = b.of.world.dir();
    let mut p = open(&b, &dir);
    let Added::Entry { id: of, .. } = p.add(&b, vec![up()], T).unwrap()[0] else { panic!() };
    let pics = p.copied(&b, &of, true).unwrap();
    let id = p.copy(&b, &of, &crop(0.5), pics, T + 5).unwrap();
    // one that says it is of a photo nobody here knows
    p.change(&b, &id, T + 6, |l| { let mut i = l.get(&id).cloned().unwrap(); i.other.insert("copyOf".into(), hex::encode([9; 32]).into()); l.take(i); Ok(()) }).unwrap();
    assert_eq!(copies::original_of(p.get(&id, true).unwrap()), Some([9; 32]));
    let p = Shared::new(p);
    assert!(!waiting(&p.read()));
    assert_eq!((write_out(&p, &b, &Bare, &id, T + 10), write_out_all(&p, &b, &Bare, T + 10)), (Ok(false), 0));
    assert!(p.read().get(&id, true).unwrap().edits.is_some());
}

#[test]
fn a_write_out_cut_off_leaves_nothing_behind_and_shows_the_edit_once() {
    for steps in 0..60 {
        let b = Mem::default();
        let Left { p, id, .. } = orphan(&b);
        *b.left.lock().unwrap() = Some(steps);
        let first = write_out(&Shared::new(p), &b, &Bare, &id, T + 8);
        *b.left.lock().unwrap() = None;
        write_out_all(&Shared::new(fresh(&b)), &b, &Bare, T + 9);
        let r = freed(&b, 1);
        assert_eq!((shown(&b, &r, &id), size(&r.original(&b, &id, true).unwrap())), ((200, 200), (200, 200)), "{steps}");
        assert_eq!(b.count("photos/o/"), 1, "{steps}");
        if first == Ok(true) && steps > 4 { return; }
    }
    panic!("never done");
}

// the boxes refuse one and take the next: the pictures are put back
#[test]
fn a_write_out_that_is_refused_puts_the_pictures_back() {
    let b = Mem::default();
    let Left { p, id, .. } = orphan(&b);
    *b.refuse.lock().unwrap() = true;
    assert!(write_out(&Shared::new(p), &b, &Bare, &id, T + 8).is_err());
    let q = fresh(&b);
    assert!(q.get(&id, true).unwrap().edits.is_some());
    assert_eq!(size(&q.image(&b, Size::Screen, &id, true).unwrap()), (400, 200));
}

#[test]
fn two_devices_that_write_it_out_at_once_leave_one_file() {
    // the same file, and two: the other had another edit by then
    for other in [false, true] {
        let b = Mem::default();
        let Left { p, id, .. } = orphan(&b);
        let mut q = fresh(&b);
        if other { q.edit(&b, &id, T + 20, Some(crop(0.9))).unwrap(); }
        assert_eq!(write_out(&Shared::new(p), &b, &Bare, &id, T + 100), Ok(true));
        assert_eq!(write_out(&Shared::new(q), &b, &Bare, &id, T + 100), Ok(true));
        b.of.world.sync_all();
        let q = Shared::new(fresh(&b));
        write_out_all(&q, &b, &Bare, T + 101);
        let r = freed(&b, 1);
        let size = size(&r.original(&b, &id, true).unwrap());
        assert!(size == (200, 200) || (other && size == (360, 200)), "{size:?}");
        assert_eq!((b.count("photos/o/"), r.get(&id, true).unwrap().edits.is_none()), (1, true));
        assert!(b.list("photos/o/").unwrap().iter().all(|(n, _)| read_original(&b, n).is_ok()));
    }
}

fn there(b: &Mem, p: &Photos, id: &[u8; 32]) -> bool { b.count(&format!("photos/o/{}", p.get(id, true).unwrap().content)) > 0 }

// Random histories of one copy on three devices: edited, its edit taken off,
// written out and cut off anywhere, heard of late, with weeks between. However
// it goes, drawing a copy changes nothing a person sees, nobody is left with a
// picture that no device ever showed, and one file is stored in the end.
// `PHOTOS_SEEDS` runs more.
#[test]
fn whatever_three_devices_do_to_a_copy() {
    let (mut edits, mut wrote, mut cut, mut both) = (0u64, 0, 0, 0);
    let seeds = std::env::var("PHOTOS_SEEDS").ok().and_then(|n| n.parse().ok()).unwrap_or(20u64);
    for seed in 0..seeds {
        let mut n = 0u64;
        let mut below = |of: u64| { n += 1; u64::from_le_bytes(blake3::hash(&[seed, n].map(u64::to_le_bytes).concat()).as_bytes()[..8].try_into().unwrap()) % of };
        let b = Mem::default();
        let Left { p, dir, id } = orphan(&b);
        let mut all = vec![(dir, p)];
        for _ in 0..2 { let dir = b.of.world.dir(); b.of.world.home(&dir); all.push((dir, fresh(&b))); }
        b.of.world.sync_all();
        for (dir, p) in &mut all { *p = open(&b, dir); }
        let (mut seen, mut day) = (vec![(200, 200)], 0);
        for _ in 0..25 {
            let d = below(3) as usize;
            let (dir, p) = &mut all[d];
            let now = T + day * DAY + 100;
            b.of.now.store(now, std::sync::atomic::Ordering::SeqCst);
            match below(20) {
                0..=6 => {
                    let to = (below(5) > 0).then(|| crop(0.3 + 0.1 * below(7) as f32));
                    p.edit(&b, &id, now, to).unwrap();
                    edits += 1;
                    if there(&b, p, &id) { seen.push(shown(&b, p, &id)); }
                }
                7..=12 => { b.of.world.sync(dir); p.refresh(&b).unwrap(); }
                13..=18 => {
                    // where the file is away for now, nothing is drawn
                    p.refresh(&b).unwrap();
                    let before = there(&b, p, &id).then(|| shown(&b, p, &id));
                    both += usize::from(waiting(p) && copies::original_of(p.get(&id, true).unwrap()).is_none());
                    let left = (below(3) == 0).then(|| below(8) as usize);
                    *b.left.lock().unwrap() = left;
                    let s = Shared::new(open(&b, dir));
                    wrote += write_out_all(&s, &b, &Bare, now);
                    cut += usize::from(*b.left.lock().unwrap() == Some(0));
                    *b.left.lock().unwrap() = None;
                    *p = open(&b, dir);
                    if let Some(was) = before { assert_eq!(shown(&b, p, &id), was, "{seed}"); }
                }
                _ => for _ in 0..below(50) { day += 1; open(&b, dir).letting().run(&b.of, T + day * DAY).unwrap(); },
            }
        }
        // all hear of all, a pass brings back what is needed, and it is drawn
        for _ in 0..2 {
            b.of.world.sync_all();
            day += 1;
            open(&b, &all[0].0).letting().run(&b.of, T + day * DAY).unwrap();
            write_out_all(&Shared::new(open(&b, &all[0].0)), &b, &Bare, T + day * DAY);
        }
        b.of.world.sync_all();
        for _ in 0..80 { day += 1; open(&b, &all[0].0).letting().run(&b.of, T + day * DAY).unwrap(); }
        let of = |dir: &Path| { let p = open(&b, dir); (p.get(&id, true).unwrap().clone(), shown(&b, &p, &id), waiting(&p)) };
        let one = of(&all[0].0);
        for (dir, _) in &all { assert_eq!(of(dir), one, "{seed}"); }
        assert!(seen.contains(&one.1) && !one.2, "{seed}: {:?} of {seen:?}", one.1);
        assert_eq!(b.count("photos/o/"), 1, "{seed}");
    }
    eprintln!("{edits} edits, {wrote} written out, {cut} cut off, {both} with an edit of the file before");
    assert!(edits >= 5 * seeds && wrote as u64 > seeds && cut > 5 && both > 5, "{edits} {wrote} {cut} {both}");
}
