//! Clean up on this device (docs/design/photos-similar.md): what there is of
//! each kind, and what a photo that is kept gets from those that go. Nothing
//! here puts a photo in Trash: that is the approval's (photos_compare.rs).
use crate::photos::Store;
use crate::photos_albums::PhotosAlbumsExt;
use crate::photos_similar::Looks;
use commonty_app_device::device::Device;
use commonty_photos_core::clean::{self, Kind, Lacks, Set, Spared};
use commonty_photos_core::library::Place;
use commonty_photos_core::fingerprint;
use commonty_photos_store::Photos;
use serde_json::{json, Value};
use std::collections::HashSet;

type Id = [u8; 32];
// the page gets as much of a kind as a person goes through at a time
const SETS: usize = 1000;
const PHOTOS: usize = 5000;

/// Photos that are in an album with others, by what this device last read of
/// those; none when it never read them.
pub(crate) fn shared(device: &Device) -> Option<HashSet<Id>> {
    let albums = device.shared_cache_get("albums")?;
    let name = |a: &Value| a["album"].as_str().map(|n| format!("a/{n}"));
    let all = albums.as_array()?.iter().filter_map(name).filter_map(|n| device.shared_cache_get(&n));
    Some(all.flat_map(|v| v["entries"].as_array().into_iter().flatten().filter_map(|e| fingerprint::parse(e["id"].as_str()?)).collect::<Vec<_>>()).collect())
}

// Groups a person went through, by the photos they kept of each: not offered
// again while they are the same photos. Kept sealed on this device; `seen`
// and `see` alone know where
const SEEN: &str = "clean-seen";
type Mark = [u8; 16];
fn mark(ids: &[Id]) -> Mark {
    let mut all: Vec<&Id> = ids.iter().collect();
    all.sort_unstable();
    let mut h = blake3::Hasher::new();
    for i in all { h.update(i); }
    let mut out = [0; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    out
}
fn seen(lib: &Photos) -> HashSet<Mark> { lib.locals().get(SEEN).ok().flatten().unwrap_or_default().as_chunks::<16>().0.iter().copied().collect() }
fn see(lib: &Photos, groups: &[Vec<Id>], on: bool) -> Result<(), String> {
    let mut all = seen(lib);
    for g in groups { if on { all.insert(mark(g)); } else { all.remove(&mark(g)); } }
    lib.locals().put(SEEN, &all.into_iter().flatten().collect::<Vec<u8>>())
}

/// The window's requests for Clean up.
pub fn asked(device: &Device, lib: &Photos, looks: &Looks, what: &str, action: &Value) -> Result<Value, String> {
    if what == "cleanSeen" {
        let of = |g: &Value| g.as_array()?.iter().map(|i| fingerprint::parse(i.as_str()?)).collect::<Option<Vec<Id>>>();
        let groups = action["groups"].as_array().and_then(|a| a.iter().map(of).collect::<Option<Vec<_>>>()).ok_or("say which groups")?;
        see(lib, &groups, action["on"] != false)?;
        return Ok(json!({ "ok": true }));
    }
    let offer = Offer::now(device, lib, looks);
    let sets = |kind| offer.sets(kind);
    match what {
        "clean" => {
            let proposed = offer.proposed();
            let kinds = (!proposed.is_empty()).then(|| said(lib, PROPOSED, &proposed)).into_iter().chain(Kind::ALL.iter().map(|(kind, key)| said(lib, key, &sets(*kind))));
            Ok(json!({ "kinds": kinds.collect::<Vec<_>>(), "left": looks.found_left(lib) }))
        }
        "cleanSets" if action["kind"] == PROPOSED => Ok(json!({ "more": 0, "sets": offer.proposed().iter().map(set).collect::<Vec<_>>() })),
        "cleanSets" => {
            let kind = action["kind"].as_str().and_then(Kind::named).ok_or("no such kind")?;
            let all = match action["album"].as_str() {
                None => sets(kind),
                Some(a) => {
                    if kind != Kind::Edited { return Err("no such kind in an album".into()); }
                    let of: HashSet<Id> = lib.library().albums.get(a).ok_or("no such album")?.items.iter().copied().collect();
                    clean::edited(lib.library(), |i| of.contains(i)) // (what was said of the library is another thing)
                }
            };
            let mut photos = 0;
            let some = all.iter().take(SETS).take_while(|s| { photos += s.ids.len(); photos <= PHOTOS || photos == s.ids.len() }).map(set).collect::<Vec<_>>();
            Ok(json!({ "more": all.len() - some.len(), "sets": some }))
        }
        _ => Err("no such request".into()),
    }
}

const PROPOSED: &str = "proposed";

/// What Clean up offers of a library now, to the page and to programs alike.
pub(crate) struct Offer<'a> { lib: &'a Photos, looks: &'a Looks, seen: HashSet<Mark>, spared: Spared, known: bool }
impl<'a> Offer<'a> {
    pub(crate) fn now(device: &Device, lib: &'a Photos, looks: &'a Looks) -> Offer<'a> {
        let known = shared(device).or_else(|| { device.shared_refresh().ok()?; shared(device) });
        Offer { lib, looks, seen: seen(lib), spared: Spared::of(lib.library(), known.iter().flatten().copied()), known: known.is_some() }
    }
    pub(crate) fn sets(&self, kind: Kind) -> Vec<Set> {
        let mut all = self.looks.known(self.lib, |seen, closer| clean::sets(self.lib.library(), kind, seen, closer, &self.spared));
        if kind.together() { all.retain(|s| !self.seen.contains(&mark(&s.ids))); }
        // not known who has which: then nothing is marked beforehand
        if !self.known { for s in &mut all { s.go.clear(); } }
        all
    }
    // what programs proposed: never sure, so that a person looks
    // at each, and never marking what only a person marks
    fn proposed(&self) -> Vec<Set> {
        crate::photos_proposed::waiting(self.lib).into_iter().filter(|(keep, go)| !self.seen.contains(&mark(&[keep.as_slice(), go].concat()))).map(|(keep, go)| {
            let marked = go.iter().filter(|i| self.known && !self.spared.has(i)).copied().collect();
            Set { best: keep.first().copied(), ids: [keep, go].concat(), go: marked, sure: false }
        }).collect()
    }
}

fn hex(ids: &[Id]) -> Vec<String> { ids.iter().map(hex::encode).collect() }
fn set(s: &Set) -> Value { json!({ "ids": hex(&s.ids), "best": s.best.map(hex::encode), "go": hex(&s.go), "sure": s.sure }) }

// How much there is of one kind: what would come free of those marked, and
// where none is, of all of them
fn said(lib: &Photos, key: &str, sets: &[Set]) -> Value {
    let all = |of: fn(&Set) -> &[Id]| -> HashSet<Id> { sets.iter().flat_map(of).copied().collect() };
    let (ids, go) = (all(|s| &s.ids), all(|s| &s.go));
    json!({ "key": key, "sets": sets.len(), "photos": ids.len(), "go": go.len(), "space": clean::space(lib.library(), if go.is_empty() { &ids } else { &go }) })
}

/// To `to`, which is kept, what it lacks and those that go have: a place, a
/// caption, their albums. What was given is added to `gave`.
pub(crate) fn give(lib: &mut Photos, b: &Store, to: &Id, go: &[Id], at: i64, gave: &mut Vec<Value>) -> Result<(), String> {
    let l = Lacks::of(lib.library(), to, go);
    if l.none() { return Ok(()); }
    let key = hex::encode(to);
    if l.place.is_some() || l.caption.is_some() {
        lib.change(b, to, at, |lib| {
            if let Some(i) = lib.items.get_mut(&key) { i.place = i.place.take().or(l.place.clone()); i.caption = i.caption.take().or(l.caption.clone()); }
            Ok(())
        })?;
        gave.push(json!({ "id": key, "place": l.place, "caption": l.caption }));
    }
    for a in &l.albums {
        lib.album(b, a, |lib| lib.album_add(a, &[*to]))?;
        gave.push(json!({ "id": key, "album": a }));
    }
    Ok(())
}

/// What was given is taken back, where it is still as it was given.
pub(crate) fn ungive(lib: &mut Photos, b: &Store, gave: &Value, at: i64) -> Result<(), String> {
    for g in gave.as_array().into_iter().flatten() {
        let Some(id) = g["id"].as_str().and_then(fingerprint::parse) else { continue };
        if lib.get(&id, false).is_none() { continue; }
        if let Some(a) = g["album"].as_str() {
            if lib.library().albums.contains_key(a) { lib.album(b, a, |lib| lib.album_remove(a, &[id]))?; }
            continue;
        }
        let place: Option<Place> = serde_json::from_value(g["place"].clone()).ok().flatten();
        lib.change(b, &id, at, |lib| {
            if let Some(i) = lib.items.get_mut(&hex::encode(id)) {
                if place.is_some() && i.place == place { i.place = None; }
                if g["caption"].is_string() && i.caption.as_deref() == g["caption"].as_str() { i.caption = None; }
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::photos::{library_of, PhotosExt};
    use commonty_app_device::testing::{alone, PIN};

    struct Here { d: Device, ids: Vec<Id>, _tmp: tempfile::TempDir }
    // a library with what `f` says of each photo; nothing of it is asked of a network
    fn here(n: u32, f: impl Fn(usize, &mut commonty_photos_core::library::Item)) -> Here {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let files = (0..n).map(|i| {
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([(x * 3 + i * 40) as u8, (y * 5) as u8, (x * y / 9 * (i + 1)) as u8]))).unwrap();
            (format!("{i}.jpg"), out, 1_700_000_000 + i64::from(i))
        }).collect();
        let ids: Vec<Id> = d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| fingerprint::parse(a["id"].as_str().unwrap()).unwrap()).collect();
        for (n, id) in ids.iter().enumerate() {
            library_of(&d).unwrap().write().change(&Store(&d), id, 1_800_000_000, |l| { f(n, l.items.get_mut(&hex::encode(id)).unwrap()); Ok(()) }).unwrap();
        }
        d.shared_cache_put("albums", &json!([])).unwrap();
        Here { d, ids, _tmp: tmp }
    }
    impl Here {
        fn ask(&self, a: Value) -> Value { self.d.photos(&a).unwrap() }
        fn hex(&self, of: &[usize]) -> Vec<String> { of.iter().map(|n| hex::encode(self.ids[*n])).collect() }
        fn sets(&self, kind: &str) -> Value { self.ask(json!({ "do": "cleanSets", "kind": kind }))["sets"].clone() }
        fn item(&self, n: usize) -> commonty_photos_core::library::Item { library_of(&self.d).unwrap().read().get(&self.ids[n], false).unwrap().clone() }
        // approved as the page does: what it was told of them now
        fn approve(&self, all: &[usize], go: &[usize], give: Option<usize>) -> Value {
            let f = self.ask(json!({ "do": "compare", "ids": self.hex(all) }));
            let all: Vec<Value> = f.as_array().unwrap().iter().map(|f| json!([f["id"], f["stamp"]])).collect();
            self.d.photos(&json!({ "do": "compareApprove", "groups": [{ "all": all, "go": self.hex(go), "give": give.map(|g| self.hex(&[g])[0].clone()) }] })).unwrap_or_else(|e| json!({ "refused": e }))
        }
    }

    #[test]
    fn a_kind_says_its_photos_and_the_space_of_those_marked_and_asking_moves_none() {
        let h = here(5, |n, i| { if n < 3 { i.screenshot = true; i.bytes = 100; } });
        // the last shows the original of the one before it
        let one = h.item(3).content;
        library_of(&h.d).unwrap().write().change(&Store(&h.d), &h.ids[4], 1_800_000_001, |l| { l.items.get_mut(&hex::encode(h.ids[4])).unwrap().content = one; Ok(()) }).unwrap();
        let c = h.ask(json!({ "do": "clean" }));
        let of = |key: &str| c["kinds"].as_array().unwrap().iter().find(|k| k["key"] == key).unwrap().clone();
        assert_eq!(of("clutter"), json!({ "key": "clutter", "sets": 1, "photos": 3, "go": 3, "space": 300 }));
        // one original shown twice: no space comes free with either
        assert_eq!(of("copies"), json!({ "key": "copies", "sets": 1, "photos": 2, "go": 1, "space": 0 }));
        for (_, k) in Kind::ALL { h.sets(k); }
        let p = library_of(&h.d).unwrap();
        assert!(p.read().library().items.values().all(|i| i.trashed.is_none() && !i.archived()));
        assert!(h.d.photos(&json!({ "do": "cleanSets", "kind": "all" })).is_err());
    }

    #[test]
    fn a_group_gone_through_is_not_offered_again_until_it_is_another() {
        let h = here(3, |_, _| ());
        let one = h.item(0).content;
        let same = |n: usize| { let (one, i) = (one.clone(), h.ids[n]); library_of(&h.d).unwrap().write().change(&Store(&h.d), &i, 1_800_000_001, |l| { l.items.get_mut(&hex::encode(i)).unwrap().content = one; Ok(()) }).unwrap(); };
        same(1);
        let n = || h.sets("copies").as_array().unwrap().len();
        assert_eq!(n(), 1);
        h.ask(json!({ "do": "cleanSeen", "groups": [h.hex(&[1, 0])] }));
        assert_eq!(n(), 0);
        h.ask(json!({ "do": "cleanSeen", "groups": [h.hex(&[0, 1])], "on": false }));
        assert_eq!(n(), 1);
        h.ask(json!({ "do": "cleanSeen", "groups": [h.hex(&[0, 1])] }));
        same(2);
        assert_eq!(n(), 1, "a third one came");
    }

    #[test]
    fn one_shared_is_never_marked_and_none_is_while_that_is_not_known() {
        let h = here(3, |_, i| i.screenshot = true);
        let marked = || h.sets("clutter")[0]["go"].as_array().unwrap().len();
        assert_eq!(marked(), 3);
        h.d.shared_cache_put("albums", &json!([{ "album": "x" }])).unwrap();
        h.d.shared_cache_put("a/x", &json!({ "entries": [{ "id": h.hex(&[1])[0] }] })).unwrap();
        assert_eq!(h.sets("clutter")[0]["go"], json!(h.hex(&[2, 0])));
        assert_eq!(h.ask(json!({ "do": "compare", "ids": h.hex(&[0, 1]) })).as_array().unwrap().iter().map(|f| f["shared"] == true).collect::<Vec<_>>(), [false, true]);
        h.d.shared_cache_put("albums", &Value::Null).unwrap();
        assert_eq!(marked(), 0);
    }

    #[test]
    fn the_kept_one_is_given_what_it_lacks_and_undo_takes_it_back() {
        let h = here(3, |n, i| if n == 1 { i.place = Some(Place { lat: 4.0, lon: 5.0 }); i.caption = Some("Tea".into()); });
        let album = "a".repeat(32);
        h.ask(json!({ "do": "albumNew", "album": album, "name": "Trip" }));
        h.ask(json!({ "do": "albumAdd", "album": album, "ids": h.hex(&[1]) }));
        let has = || { let i = h.item(0); let p = library_of(&h.d).unwrap(); let n = p.read().library().albums[&album].items.contains(&h.ids[0]); (i.place.is_some(), i.caption, n) };
        // one that goes is given nothing
        assert!(h.approve(&[0, 1], &[1], Some(1))["refused"].is_string());
        // nor the kept one, where it is not asked for
        let r = h.approve(&[0, 1], &[1], None);
        assert_eq!((has(), &r["gave"]), ((false, None, false), &json!([])));
        h.ask(json!({ "do": "compareUndo", "at": r["at"], "ids": r["went"], "gave": r["gave"] }));
        let r = h.approve(&[0, 1], &[1], Some(0));
        assert_eq!(has(), (true, Some("Tea".into()), true));
        assert!(library_of(&h.d).unwrap().read().library().get(&h.ids[1]).unwrap().trashed.is_some());
        h.ask(json!({ "do": "caption", "id": h.hex(&[0])[0], "text": "Mine" }));
        h.ask(json!({ "do": "compareUndo", "at": r["at"], "ids": r["went"], "gave": r["gave"] }));
        assert_eq!(has(), (false, Some("Mine".into()), false), "what the person wrote since stays");
        assert_eq!(h.item(1).trashed, None);
    }

    #[test]
    fn in_an_album_only_edited_copies_whose_original_is_in_it_too() {
        let h = here(3, |_, _| ());
        let p = library_of(&h.d).unwrap();
        let of = h.ids[0];
        p.write().change(&Store(&h.d), &h.ids[1], 1_800_000_001, |l| { let mut c = commonty_photos_core::copies::copy(l.get(&of).unwrap(), h.ids[1]); c.content = l.get(&h.ids[1]).unwrap().content.clone(); l.items.insert(hex::encode(h.ids[1]), c); Ok(()) }).unwrap();
        let album = "b".repeat(32);
        h.ask(json!({ "do": "albumNew", "album": album, "name": "Trip" }));
        h.ask(json!({ "do": "albumAdd", "album": album, "ids": h.hex(&[1, 2]) }));
        let there = || h.ask(json!({ "do": "cleanSets", "kind": "edited", "album": album }))["sets"].clone();
        assert_eq!(there(), json!([]));
        h.ask(json!({ "do": "albumAdd", "album": album, "ids": h.hex(&[0]) }));
        assert_eq!(there(), json!([{ "ids": h.hex(&[0, 1]), "best": null, "go": [], "sure": true }]));
        assert!(h.d.photos(&json!({ "do": "cleanSets", "kind": "copies", "album": album })).is_err());
    }
}
