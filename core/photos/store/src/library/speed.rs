//! What a person feels, at 10, 10,000 and 100,000 photos: the first list, a
//! favourite, and what is sent of it (docs/design/photos-records.md, Speed).
use super::*;
#[path = "../../tests/common/mod.rs"]
mod common;
use common::{Mem, World};
use commonty_photos_core::recipe::Recipe;
use commonty_storage::boxes::PieceStore;
use std::time::{Duration, Instant};

const T: i64 = 1_700_000_000;

// photos of some twenty years, each with what a phone's has: a place, a
// camera; some named, favourite, archived, edited, in Trash, deleted for good,
// some a live photo's video, and of some the date was put right
fn photo(n: u32) -> Item {
    let fp = *blake3::hash(&n.to_le_bytes()).as_bytes();
    let mut id = *blake3::hash(&fp).as_bytes();
    let taken = T - i64::from(n) * 6_000;
    id[..6].copy_from_slice(&((taken as u64) * 1000).to_be_bytes()[2..]);
    let mut other = serde_json::Map::new();
    if n % 40 == 9 { other.insert("archived".into(), true.into()); }
    Item { id, fp, content: hex::encode(fp), taken, offset_minutes: 60, bytes: 3_000_000 + u64::from(n), width: 4032, height: 3024, media: 0, duration_ms: 0,
        name: format!("IMG_{n}.JPG"), kind: "jpeg".into(), camera: Some("Pixel 9 Pro".into()), place: Some(core::Place { lat: f64::from(n % 180) - 90.0, lon: f64::from(n % 360) - 180.0 }),
        caption: (n % 20 == 0).then(|| format!("the lake, {n}")), screenshot: false, favourite: n % 15 == 0, hidden: false, trashed: None, edits: None, from: Some("phone".into()),
        changed: 0, dated: true, other }
}

fn filled(n: u32, world: &World, dir: &Path) -> Vec<Item> {
    let facts = world.facts(dir);
    let mut all: Vec<Item> = (0..n).map(photo).collect();
    for i in (11..all.len().saturating_sub(1)).step_by(30) {
        let of = hex::encode(all[i + 1].id);
        all[i].other.insert("with".into(), serde_json::json!({ "of": of, "as": "motion" }));
    }
    for part in all.chunks(2000) { facts.add(&part.iter().collect::<Vec<_>>()).unwrap(); }
    for (i, was) in all.iter().enumerate().filter(|(i, _)| i % 200 == 7) {
        facts.change(was, &Item { trashed: Some(T), ..was.clone() }).unwrap();
        if i % 400 == 7 { facts.delete(&[facts::Leaves { id: was.id, since: T, hidden: false, edits: None }], T).unwrap(); }
    }
    for was in all.iter().skip(13).step_by(50) {
        let mut right = was.clone();
        commonty_photos_core::dates::make(&mut right, &commonty_photos_core::dates::Change::Shift(3600), T).unwrap();
        facts.change(was, &right).unwrap();
    }
    for i in all.iter().skip(3).step_by(100) { facts.save_edit(&i.id, Some(&Recipe { turns: 1, ..Recipe::default() }), None, &[], &[]).unwrap(); }
    let some: Vec<[u8; 32]> = all.iter().skip(1).step_by(50).map(|i| i.id).collect();
    for a in 0..20u8 { facts.album(&hex::encode([a; 16]), None, Some(&core::Album { name: format!("Album {a}"), items: some.clone(), created: T, other: Default::default() })).unwrap(); }
    // every photo's two tiles, a few hundred to a pack
    let packs = ["g", "g2"].iter().flat_map(|s| all.chunks(300).enumerate().map(move |(k, c)| {
        (format!("photos/p/{s}/{}-{k}", month_of(&c[0])), crate::packs::Pack { stamp: format!("{k}.1"), ids: Arc::new(c.iter().map(|i| i.id).collect()) })
    }));
    Disk::new(dir, [3; 32]).unwrap().put(PACKS, &Packs::of(packs.collect()).encode()).unwrap();
    all
}

fn median(mut all: Vec<Duration>) -> Duration { all.sort(); all[all.len() / 2] }

#[test]
#[cfg_attr(debug_assertions, ignore = "a budget: release builds only")]
fn a_library_opens_and_changes_at_once_however_large() {
    for n in [10, 10_000, 100_000] {
        let b = Mem::default();
        let dir = b.world.dir();
        let all = filled(n, &b.world, &dir);
        b.world.sync(&dir);
        // one in five shows for the next one too
        let pairs: Vec<u8> = all.chunks_exact(5).flat_map(|i| [&i[0].id[..], &2u32.to_le_bytes(), &i[0].id, &i[1].id].concat()).collect();
        Photos::open(&dir, [3; 32], [9; 32], b.world.facts(&dir)).unwrap().close(commonty_photos_core::closed::Closed::read(&pairs).unwrap()).unwrap();
        let opened = median((0..5).map(|_| {
            b.world.stop(&dir);
            let t = Instant::now();
            let p = Photos::open(&dir, [3; 32], [9; 32], b.world.facts(&dir)).unwrap();
            // (as the app does: behind it, while the list is made)
            let packs = p.packs_ahead().map(std::thread::spawn);
            let facts::First { stand: shown, newest: first, under, .. } = p.first(View::Timeline, false).unwrap();
            // and which have a tile, as the window is told
            assert!(first.iter().all(|i| p.has_tile(&i.id)));
            let took = t.elapsed();
            if let Some(read) = packs { read.join().unwrap(); }
            assert!(first.len() == shown.iter().filter(|s| s.0.0 == shown[0].0.0).map(|s| s.1 as usize).sum::<usize>() && !first.is_empty() && !under.is_empty() && shown.iter().map(|s| s.1).chain(under.into_values()).sum::<u32>() >= n - n / 10 - 1);
            took
        }).collect());
        let p = crate::Shared::new(Photos::open(&dir, [3; 32], [9; 32], b.world.facts(&dir)).unwrap());
        // the store is whole, as it is a moment after Photos opens
        b.world.home(&dir).whole().unwrap();
        let id = all[1].id;
        let mut sent = Vec::new();
        let changed = median((0..21).map(|k| {
            let t = Instant::now();
            p.write().change(&b, &id, T, |l| l.favourite(&id, k % 2 == 0)).unwrap();
            assert_eq!(p.read().library().get(&id).unwrap().favourite, k % 2 == 0);
            let took = t.elapsed();
            let before: u64 = held(&b);
            b.world.sync(&dir);
            sent.push(held(&b) - before);
            took
        }).collect());
        sent.sort();
        let refreshed = { let t = Instant::now(); p.refresh(&b).unwrap(); t.elapsed() };
        eprintln!("{n}: first list {opened:?}, a favourite {changed:?}, sent {} bytes, all read again {refreshed:?}", sent[sent.len() / 2]);
        assert!(opened < Duration::from_millis(50), "{n}: {opened:?}");
        assert!(changed < Duration::from_millis(5), "{n}: {changed:?}");
        assert!(sent[sent.len() / 2] < 512, "{n}: {sent:?}");
    }
}

// what the box holds: a favourite sent is what it grew by
fn held(b: &Mem) -> u64 { b.world.records.list("").unwrap().iter().map(|n| b.world.records.get(n).unwrap().len() as u64).sum() }
