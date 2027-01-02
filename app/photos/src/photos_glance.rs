//! A glance of every photo (photos.md, Browsing): its tile in 16 colours, so
//! that a place on the grid is never empty, however fast it is passed. Made
//! once from each pack of tiles, behind the window; kept sealed on this
//! device, never in storage; given to the page a whole view at a time, so
//! that it draws them in the frame the place comes on screen.
use crate::photos::Store;
use base64::Engine;
use commonty_app_device::device::Device;
use commonty_photos_core::{library::View, pack};
use commonty_photos_render::Glance;
use commonty_photos_store::{Blobs, Photos, Shared};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const RECORD: &str = "glances";
// what a photo's takes in the kept record: its id, then its colours
const EACH: usize = 32 + std::mem::size_of::<Glance>();
// kept after this many packs, and at the end
const KEEP_EACH: usize = 16;
// nothing is made while the window asked for a picture this lately
const QUIET: Duration = Duration::from_millis(300);
// a pack this device never held is read for its glances by a computer. A
// phone makes them of what it looked at: no data is spent on them
const READS: bool = !cfg!(any(target_os = "android", target_os = "ios"));

#[derive(Default)]
struct Pack { stamp: String, of: BTreeMap<[u8; 32], Glance> }
#[derive(Serialize, Deserialize)]
struct Kept { stamp: String, of: String }

/// The open library's glances; gone with it at a lock.
#[derive(Default)]
pub struct Glances { packs: Mutex<Option<BTreeMap<String, Pack>>>, making: AtomicBool, asked: Mutex<Option<Instant>> }

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(PoisonError::into_inner) }

fn read(lib: &Photos) -> BTreeMap<String, Pack> {
    let Ok(Some(b)) = lib.local(RECORD) else { return BTreeMap::new() };
    // one that does not read is made again
    let kept: BTreeMap<String, Kept> = serde_json::from_slice(&b).unwrap_or_default();
    kept.into_iter().filter_map(|(name, k)| {
        let all = base64::engine::general_purpose::STANDARD.decode(k.of).ok()?;
        let of = all.as_chunks::<EACH>().0.iter().filter_map(|c| Some((c[..32].try_into().ok()?, c[32..].try_into().ok()?))).collect();
        Some((name, Pack { stamp: k.stamp, of }))
    }).collect()
}

fn keep(lib: &Photos, packs: &BTreeMap<String, Pack>) -> Result<(), String> {
    let kept: BTreeMap<&String, Kept> = packs.iter().map(|(name, p)| {
        let all: Vec<u8> = p.of.iter().flat_map(|(id, g)| id.iter().chain(g).copied()).collect();
        (name, Kept { stamp: p.stamp.clone(), of: base64::engine::general_purpose::STANDARD.encode(all) })
    }).collect();
    lib.put_local(RECORD, &serde_json::to_vec(&kept).map_err(|e| e.to_string())?)
}

impl Glances {
    /// The window asked for a picture: that goes first.
    pub fn asked(&self) { *held(&self.asked) = Some(Instant::now()); }

    /// Waits while it is asking.
    pub fn quiet(&self) { while held(&self.asked).is_some_and(|t| t.elapsed() < QUIET) { std::thread::sleep(QUIET / 3); } }

    /// Whether the window asked for no picture for so long
    pub fn quiet_for(&self, long: Duration) -> bool { held(&self.asked).is_none_or(|t| t.elapsed() >= long) }

    /// Those of photos hidden or gone are dropped, here and from the disk.
    pub fn tidy(&self, lib: &Photos) -> Result<(), String> {
        let now = lib.grid_packs();
        let mut packs = held(&self.packs);
        let packs = packs.get_or_insert_with(|| read(lib));
        let had: usize = packs.values().map(|p| 1 + p.of.len()).sum();
        packs.retain(|name, _| now.contains_key(name));
        for (name, p) in packs.iter_mut() { p.of.retain(|id, _| now[name].1.contains(id)); }
        if packs.values().map(|p| 1 + p.of.len()).sum::<usize>() == had { return Ok(()); }
        keep(lib, packs)
    }

    /// Makes those that are missing, one pack at a time while the window asks
    /// for nothing. One such pass at a time; `on` says whether to go on.
    pub fn make(&self, lib: &Shared, b: &dyn Blobs, reads: bool, on: impl Fn() -> bool) -> Result<(), String> {
        if self.making.swap(true, Ordering::SeqCst) { return Ok(()); }
        let done = self.missing(lib, b, reads, on);
        self.making.store(false, Ordering::SeqCst);
        done
    }

    fn missing(&self, lib: &Shared, b: &dyn Blobs, reads: bool, on: impl Fn() -> bool) -> Result<(), String> {
        let lib = || lib.read();
        self.tidy(&lib())?;
        let now = lib().grid_packs();
        let mut made = 0;
        // the newest months first, as the grid shows them
        for (name, (stamp, ids)) in now.iter().rev() {
            let has = held(&self.packs).as_ref().and_then(|p| p.get(name)).is_some_and(|p| p.stamp == *stamp && ids.iter().all(|id| p.of.contains_key(id)));
            // a computer has the tiles themselves here too, while there is room
            let ahead = || { let l = lib(); reads && !l.pack_kept(name) && l.room_ahead() };
            if has && !ahead() { continue; }
            while held(&self.asked).is_some_and(|t| t.elapsed() < QUIET) {
                if !on() { return Ok(()); }
                std::thread::sleep(QUIET / 3);
            }
            if !on() { return Ok(()); }
            // a slow box holds up nobody: this is the library as it was, held by none
            let as_was = lib();
            let bytes = match as_was.pack_held(name) {
                Some(b) => b,
                None if reads => match as_was.pack_ahead(b, name) { Ok(b) => b, Err(_) => continue }, // asked again at the next pass
                None => continue,
            };
            if has { continue; }
            let Ok(table) = pack::table(&bytes) else { continue };
            // a tile that does not read is grey, and not tried at every pass
            let of = table.into_iter().filter(|(id, _)| ids.contains(id))
                .map(|(id, r)| (id, commonty_photos_render::glance(&bytes[r]).unwrap_or([226; std::mem::size_of::<Glance>()]))).collect();
            if !on() { return Ok(()); }
            if let Some(p) = held(&self.packs).as_mut() { p.insert(name.clone(), Pack { stamp: stamp.clone(), of }); }
            made += 1;
            if made % KEEP_EACH == 0 { self.tidy_and_keep(&lib())?; }
        }
        if made % KEEP_EACH != 0 { self.tidy_and_keep(&lib())?; }
        Ok(())
    }

    // a photo hidden while its pack was read is not among what is kept
    fn tidy_and_keep(&self, lib: &Photos) -> Result<(), String> {
        self.tidy(lib)?;
        held(&self.packs).as_ref().map_or(Ok(()), |p| keep(lib, p))
    }

    /// A view's glances for the page: how many months, then each month and its
    /// count (32 bits each, little-endian), then for every photo in the
    /// grid's order whether there is one, and its colours. Never Hidden's.
    pub fn view(&self, lib: &Photos, view: View) -> Result<Vec<u8>, String> {
        if matches!(view, View::Hidden | View::HiddenTrash) { return Err("no such picture".into()); }
        let all: Vec<_> = crate::photos_days::of(lib, view, false).0.iter().map(|e| (e.month(), e.id)).collect();
        let mut months: Vec<(u32, u32)> = Vec::new();
        for (m, _) in &all { match months.last_mut() { Some(l) if l.0 == *m => l.1 += 1, _ => months.push((*m, 1)) } }
        let mut packs = held(&self.packs);
        let packs = packs.get_or_insert_with(|| read(lib));
        let of: BTreeMap<&[u8; 32], &Glance> = packs.values().flat_map(|p| &p.of).collect();
        let mut out = Vec::with_capacity(4 + 8 * months.len() + (1 + std::mem::size_of::<Glance>()) * all.len());
        out.extend((months.len() as u32).to_le_bytes());
        for (m, n) in months { out.extend(m.to_le_bytes()); out.extend(n.to_le_bytes()); }
        for (_, id) in &all {
            // (one hidden since they were tidied has none)
            let g = of.get(id).filter(|_| lib.get(id, false).is_some_and(|i| !i.hidden));
            out.push(u8::from(g.is_some()));
            out.extend(g.map_or([0; std::mem::size_of::<Glance>()], |g| **g));
        }
        Ok(out)
    }
}

/// After photos were hidden or are gone: nothing small is kept of them. Where
/// that fails they are hidden all the same, and the next pass drops it.
pub(crate) fn after(a: &crate::photos_after::After) -> Result<(), String> {
    crate::photos::parts(a.device)?.of::<Glances>().tidy(&a.lib.read())
}

impl crate::photos_parts::Part for Glances {
    fn locked(&self) { *held(&self.packs) = None; }
    // (never Hidden's)
    fn hidden_closed(&self) {}
    #[cfg(test)]
    fn holds(&self, id: &[u8; 32]) -> bool { held(&self.packs).as_ref().is_some_and(|p| p.values().any(|p| p.of.contains_key(id))) }
}

/// The pass behind the window, for this sitting.
pub fn pass(device: &Device, lib: &Shared, g: &Glances) {
    let Some(s) = device.this_sitting() else { return };
    if let Err(e) = g.make(lib, &Store(device), READS, || s.now()) { eprintln!("photos: glances not kept: {e}"); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_store::{library::Upload, Added};

    #[derive(Default)]
    struct Mem(Mutex<BTreeMap<String, Vec<u8>>>, std::sync::atomic::AtomicUsize);
    impl Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.1.fetch_add(1, Ordering::SeqCst); held(&self.0).get(n).cloned().ok_or(format!("no {n}")) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { held(&self.0).insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { held(&self.0).remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(held(&self.0).iter().filter(|(n, _)| n.starts_with(p)).map(|(n, b)| (n.clone(), b.len().to_string())).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    const T: i64 = 1_790_000_000;
    fn open(dir: &std::path::Path) -> Photos { Photos::open(dir, [1; 32], [2; 32]).unwrap() }
    // three photos over two months, in storage
    fn world(b: &Mem) -> (tempfile::TempDir, Shared, Vec<[u8; 32]>) {
        let dir = tempfile::tempdir().unwrap();
        let mut p = open(dir.path());
        let ups = [(40, T), (90, T + 60), (140, T - 40 * 86_400)].map(|(shade, at)| Upload { name: "a.jpg".into(), bytes: commonty_photos_render::sample(300, 200, shade), from: None, modified: at, given: Default::default() });
        let ids = p.add(b, ups.into(), T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, _ => panic!("not added") }).collect();
        (dir, Shared::new(p), ids)
    }
    // the answer taken apart: the months, and which photos have one
    fn apart(v: &[u8]) -> (Vec<(u32, u32)>, Vec<bool>) {
        let n = |i: usize| u32::from_le_bytes(v[4 * i..4 * i + 4].try_into().unwrap());
        let months: Vec<_> = (0..n(0) as usize).map(|i| (n(1 + 2 * i), n(2 + 2 * i))).collect();
        (months.clone(), v[4 + 8 * months.len()..].chunks(49).map(|c| c[0] == 1).collect())
    }

    #[test]
    fn a_view_is_in_the_grids_own_order_and_kept_over_a_restart() {
        let b = Mem::default();
        let (dir, p, _) = world(&b);
        let g = Glances::default();
        g.make(&p, &b, true, || true).unwrap();
        let lib = p.read();
        let v = g.view(&lib, View::Timeline).unwrap();
        let (months, has) = apart(&v);
        let grid = lib.summary(View::Timeline, false);
        assert_eq!(months, grid.iter().map(|m| (m.month, m.count)).collect::<Vec<_>>());
        assert_eq!(has, [true; 3]);
        // each place's colours are its own photo's
        let order: Vec<_> = grid.iter().flat_map(|m| crate::photos_days::month(&lib, View::Timeline, m.month, false)).map(|e| e.id).collect();
        assert_eq!(order, crate::photos_days::of(&lib, View::Timeline, false).0.iter().map(|e| e.id).collect::<Vec<_>>());
        for (i, id) in order.iter().enumerate() {
            let own = commonty_photos_render::glance(&lib.image(&b, commonty_photos_core::pack::Size::Grid, id, false).unwrap()).unwrap();
            assert_eq!(v[4 + 8 * months.len() + 49 * i + 1..][..48], own);
        }
        assert_eq!(Glances::default().view(&open(dir.path()), View::Timeline).unwrap(), v, "from the disk alone");
    }

    #[test]
    fn a_hidden_photo_has_none_and_nothing_of_it_stays() {
        let b = Mem::default();
        let (dir, p, ids) = world(&b);
        let g = Glances::default();
        g.make(&p, &b, true, || true).unwrap();
        p.write().change(&b, &ids[0], T + 1, |l| l.hide(&ids[0], true)).unwrap();
        // even before it is tidied, none is given
        assert_eq!(apart(&g.view(&p.read(), View::Timeline).unwrap()).1, [true; 2]);
        g.tidy(&p.read()).unwrap();
        assert!(!read(&open(dir.path())).values().any(|k| k.of.contains_key(&ids[0])), "on the disk");
        g.make(&p, &b, true, || true).unwrap();
        assert!(!read(&open(dir.path())).values().any(|k| k.of.contains_key(&ids[0])), "nor made again");
        for hidden in [View::Hidden, View::HiddenTrash] { assert!(g.view(&p.read(), hidden).is_err()); }
        // shown again, it has one again
        p.write().change(&b, &ids[0], T + 2, |l| l.hide(&ids[0], false)).unwrap();
        g.make(&p, &b, true, || true).unwrap();
        assert_eq!(apart(&g.view(&p.read(), View::Timeline).unwrap()).1, [true; 3]);
    }

    #[test]
    fn each_pack_is_read_once_and_a_phone_reads_none_for_it() {
        let b = Mem::default();
        let _made = world(&b);
        // another device, which holds no pack yet
        let dir = tempfile::tempdir().unwrap();
        let mut two = open(dir.path());
        two.refresh(&b).unwrap();
        let (two, g) = (Shared::new(two), Glances::default());
        let reads = || b.1.load(Ordering::SeqCst);
        let before = reads();
        g.make(&two, &b, false, || true).unwrap();
        assert_eq!((reads(), apart(&g.view(&two.read(), View::Timeline).unwrap()).1), (before, vec![false; 3]));
        // a lock ends the pass before it reads
        g.make(&two, &b, true, || false).unwrap();
        assert_eq!(reads(), before);
        g.make(&two, &b, true, || true).unwrap();
        let once = reads();
        assert!(once > before && apart(&g.view(&two.read(), View::Timeline).unwrap()).1 == [true; 3]);
        // written behind the pass: read again before that, it is fetched again
        two.read().flush_kept();
        g.make(&two, &b, true, || true).unwrap();
        assert_eq!(reads(), once);
    }

    #[test]
    fn the_tiles_a_computer_read_are_there_when_a_month_is_opened_and_push_nothing_out() {
        use commonty_photos_core::pack::Size;
        let b = Mem::default();
        let (_made, _, ids) = world(&b);
        let reads = || b.1.load(Ordering::SeqCst);
        // another device; `room`: its recent cache
        let device = |room: u64| {
            let dir = tempfile::tempdir().unwrap();
            let mut p = open(dir.path());
            p.set_recent(room);
            p.refresh(&b).unwrap();
            (dir, Shared::new(p))
        };
        let (dir, p) = device(1 << 20);
        // one that made its glances before tiles were kept has them now too
        let g = Glances::default();
        p.read().set_recent(0);
        g.make(&p, &b, true, || true).unwrap();
        p.read().set_recent(1 << 20);
        g.make(&p, &b, true, || true).unwrap();
        p.read().flush_kept(); // written behind the pass
        let before = reads();
        for id in &ids { p.read().image(&b, Size::Grid, id, false).unwrap(); }
        g.make(&p, &b, true, || true).unwrap();
        assert_eq!(reads(), before, "every tile was here");
        let again = open(dir.path());
        for id in &ids { again.image(&b, Size::Grid, id, false).unwrap(); }
        assert_eq!(reads(), before, "and after a restart");
        // half the cache taken: what was looked at stays, nothing is read ahead
        let all = p.read().recent_bytes();
        let (_dir, p) = device(1 << 20);
        p.read().image(&b, Size::Grid, &ids[0], false).unwrap();
        p.read().flush_kept();
        let looked = p.read().recent_bytes();
        assert!(looked > 0 && looked < all);
        p.read().set_recent(2 * looked);
        let g = Glances::default();
        g.make(&p, &b, true, || true).unwrap();
        p.read().flush_kept();
        assert_eq!((p.read().recent_bytes(), apart(&g.view(&p.read(), View::Timeline).unwrap()).1), (looked, vec![true; 3]));
        let before = reads();
        g.make(&p, &b, true, || true).unwrap();
        assert_eq!(reads(), before, "nor read again at every pass");
    }

    #[test]
    fn a_photo_hidden_while_its_pack_is_read_leaves_nothing() {
        let b = Mem::default();
        let (dir, p, ids) = world(&b);
        let g = Glances::default();
        // asked before each pack is read, and after: hidden after the first
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let on = || {
            if asked.fetch_add(1, Ordering::SeqCst) == 1 {
                for id in &ids { p.write().change(&b, id, T + 1, |l| l.hide(id, true)).unwrap(); }
                g.tidy(&p.read()).unwrap();
            }
            true
        };
        g.make(&p, &b, true, on).unwrap();
        assert!(asked.load(Ordering::SeqCst) > 1);
        assert!(read(&open(dir.path())).values().all(|k| k.of.is_empty()), "on the disk");
        assert!(held(&g.packs).as_ref().unwrap().values().all(|k| k.of.is_empty()), "in memory");
    }
}
