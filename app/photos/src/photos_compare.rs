//! Comparing photos (docs/design/photos.md, Similar photos and comparing):
//! what differs between them, the originals of several held at once, and the
//! approval that puts those not kept in Trash, which is the only way from
//! here to there. Hidden photos are in none of it, whether Hidden is open.
use crate::photos::{named, saved_edit, shown_as, with_edits, with_edits_id, Store};
use crate::photos_after::{after, Now};
use crate::photos_zoom::Zoomed;
use commonty_app_device::device::{now, Device};
use commonty_photos_core::alike::{moved, sharpness};
use commonty_photos_core::approval::{self, Group, Id};
use commonty_photos_core::pack::Size;
use commonty_photos_render::Deep;
use commonty_photos_store::Shared;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

// memory the decoded originals may take together: some sixteen of 12
// megapixels, and on a phone five
const MOST_DECODED: usize = if cfg!(target_os = "android") { 256 << 20 } else { 768 << 20 };
// photos one request names
const MOST: usize = 2000;

/// The originals of the photos being compared, decoded, as the page wants
/// them: the first in its list whatever it takes, the others while there is
/// room. What it wants no more is let go.
pub struct Several<T> { slots: Mutex<Vec<(Id, Arc<Zoomed<T>>)>>, most: usize, takes: fn(&T) -> usize }
pub type Compared = Several<Deep>;

impl Default for Several<Deep> {
    // render's Deep: three bytes a pixel, and a third more for its halves
    fn default() -> Self { Several::new(MOST_DECODED, |d| { let (w, h) = d.size(); w as usize * h as usize * 4 }) }
}

impl<T> Several<T> {
    fn new(most: usize, takes: fn(&T) -> usize) -> Self { Several { slots: Mutex::default(), most, takes } }
    fn slots(&self) -> MutexGuard<'_, Vec<(Id, Arc<Zoomed<T>>)>> { self.slots.lock().unwrap_or_else(|e| e.into_inner()) }

    /// These from now on, the first needed most
    fn want(&self, ids: &[Id]) {
        let mut slots = self.slots();
        let mut had = std::mem::take(&mut *slots);
        for id in ids {
            if slots.iter().any(|(i, _)| i == id) { continue; }
            let slot = had.iter().position(|(i, _)| i == id).map_or_else(|| (*id, Arc::default()), |n| had.swap_remove(n));
            slots.push(slot);
        }
        // one being made meanwhile finds itself left
        for (id, slot) in had { slot.leave(&id); }
        self.fit(&slots);
    }

    // those past what memory is for are let go, the last wanted first
    fn fit(&self, slots: &[(Id, Arc<Zoomed<T>>)]) {
        let mut all = 0;
        for (n, (id, slot)) in slots.iter().enumerate() {
            let Some(t) = slot.held(id) else { continue };
            all += (self.takes)(&t);
            if n > 0 && all > self.most { slot.leave(id); }
        }
    }

    /// One of those wanted, made if it is not here; none where there is no
    /// room for it beside those needed more
    fn of(&self, id: &Id, make: impl FnOnce() -> Result<T, String>, still: impl FnOnce() -> bool) -> Result<Option<Arc<T>>, String> {
        let slot = {
            let slots = self.slots();
            let n = slots.iter().position(|(i, _)| i == id).ok_or("no longer compared")?;
            let before: usize = slots[..n].iter().filter_map(|(i, s)| s.held(i)).map(|t| (self.takes)(&t)).sum();
            if before >= self.most { return Ok(None); }
            slots[n].1.clone()
        };
        slot.of(id, make, still)?;
        let slots = self.slots();
        self.fit(&slots);
        Ok(slots.iter().find(|(i, _)| i == id).and_then(|(i, s)| s.held(i)))
    }

    pub fn held(&self, id: &Id) -> Option<Arc<T>> { self.slots().iter().find(|(i, _)| i == id).and_then(|(i, s)| s.held(i)) }
    pub fn clear(&self) { self.want(&[]); }
}

fn id(v: &Value) -> Result<Id, String> { v.as_str().and_then(commonty_photos_core::fingerprint::parse).ok_or_else(|| "not a photo's id".into()) }
fn list<'a>(action: &'a Value, of: &str) -> Result<&'a Vec<Value>, String> {
    action[of].as_array().filter(|a| a.len() <= MOST).ok_or_else(|| "say which photos".into())
}
fn ids(action: &Value) -> Result<Vec<Id>, String> { list(action, "ids")?.iter().map(id).collect() }

/// The window's requests for the comparing page.
pub fn asked(device: &Device, p: &Shared, held: &Compared, what: &str, action: &Value) -> Result<Value, String> {
    match what {
        "compare" => facts(p, &ids(action)?, &crate::photos_clean::shared(device).unwrap_or_default()),
        "compareWant" => {
            let all = list(action, "ids")?.iter().map(|v| v.as_str().and_then(named).map(|(i, e)| e.map_or(i, |e| with_edits_id(&i, e)))).collect::<Option<Vec<_>>>();
            let all = all.ok_or("not a photo's id")?;
            held.want(&all);
            Ok(json!({ "held": list(action, "ids")?.iter().zip(&all).filter(|(_, i)| held.held(i).is_some()).map(|(n, _)| n).collect::<Vec<_>>() }))
        }
        "compareDeep" => deep(device, p, held, action),
        "compareMeasure" => measure(device, p, &ids(action)?),
        "compareApprove" => approve(device, p, action),
        "compareUndo" => undo(device, p, action["at"].as_i64().ok_or("say which approval")?, &ids(action)?, &action["gave"]),
        _ => Err("no such request".into()),
    }
}

// What is said of each, and what it was when it was said (`stamp`); one that
// is hidden, in Trash or gone is not among them
fn facts(p: &Shared, ids: &[Id], shared: &HashSet<Id>) -> Result<Value, String> {
    let lib = p.read();
    let lib = lib.library();
    // one stored original that several photos show: its space comes free with the last of them
    let mut over: HashMap<&str, usize> = ids.iter().filter_map(|i| Some((lib.get(i)?.content.as_str(), 0))).collect();
    for i in lib.items.values() { if let Some(n) = over.get_mut(i.content.as_str()) { *n += 1; } }
    Ok(ids.iter().filter_map(|id| {
        let (i, stamp) = (lib.get(id)?, approval::stamp(lib, id)?);
        let edit = shown_as(i);
        let (_, _, w, h) = i.edits.as_ref().filter(|_| edit.is_some()).map_or((0, 0, i.width, i.height), |r| r.frame(i.width, i.height));
        let albums: Vec<&str> = lib.albums.values().filter(|a| a.items.contains(id)).map(|a| a.name.as_str()).collect();
        Some(json!({ "id": hex::encode(id), "stamp": stamp, "taken": i.taken, "offset": i.offset_minutes, "w": w, "h": h, "bytes": i.bytes,
            "media": i.media, "duration": i.duration_ms, "name": i.name, "kind": i.kind, "camera": i.camera, "caption": i.caption,
            "favourite": i.favourite, "edit": edit, "albums": albums, "shared": shared.contains(id), "place": i.place.is_some(),
            "over": over.get(i.content.as_str()).filter(|n| **n > 1).map(|n| json!([i.content, n])) }))
    }).collect())
}

// The original of one of those wanted, for its pieces ("/<token>/d/...")
fn deep(device: &Device, p: &Shared, held: &Compared, action: &Value) -> Result<Value, String> {
    let i = id(&action["id"])?;
    let edit = action["edit"].as_i64();
    let at = p.read().original_at(&i, false)?;
    let d = held.of(&edit.map_or(i, |e| with_edits_id(&i, e)), || {
        let item = p.read().get(&i, false).cloned().ok_or("no such photo")?;
        let original = commonty_photos_store::library::read_original(&Store(device), &at)?;
        match edit.and_then(|_| saved_edit(device, &item)) { Some(r) => Deep::edited_with(&original, &r, &commonty_photos_store::stickers::On { b: &Store(device), shelf: device }), None => Deep::open(&original) }
    }, || p.read().check(&[i], false).is_ok())?;
    Ok(d.map_or(json!({ "full": true }), |d| { let (w, h) = d.size(); json!({ "width": w, "height": h }) }))
}

// pictures are measured this large
const MEASURED: u32 = 1280;
// How sharp each is beside the others of its group, and where what the first
// shows is in it. One whose picture cannot be read now is left out
pub(crate) fn measure(device: &Device, p: &Shared, ids: &[Id]) -> Result<Value, String> {
    let mut first = None;
    let mut out = Vec::new();
    for id in ids {
        let Some(item) = p.read().get(id, false).cloned() else { continue };
        let grey = p.image(&Store(device), Size::Screen, id, false).and_then(|s| with_edits(device, &item, s)).and_then(|s| commonty_photos_render::grey(&s, MEASURED));
        let Ok(grey) = grey else { continue };
        let by = first.as_ref().and_then(|f| moved(f, &grey));
        out.push(json!({ "id": hex::encode(id), "sharp": sharpness(&grey), "by": by }));
        first.get_or_insert(grey);
    }
    Ok(json!(out))
}

fn groups(action: &Value) -> Result<Vec<Group>, String> {
    list(action, "groups")?.iter().map(|g| Ok(Group {
        all: list(g, "all")?.iter().map(|one| Ok((id(&one[0])?, one[1].as_str().ok_or("say what was shown")?.to_string()))).collect::<Result<_, String>>()?,
        go: list(g, "go")?.iter().map(id).collect::<Result<_, _>>()?,
        none: g["none"].as_bool().unwrap_or(false),
    })).collect()
}

// Of each group as the person was shown it, those not kept to Trash, in one
// change; a group that is another by now is left as it is and named
// (`changed`). With `give`, the one of those kept that first gets what it
// lacks and they have. `went` and `gave` with `at` take it back.
fn approve(device: &Device, p: &Shared, action: &Value) -> Result<Value, String> {
    let groups = groups(action)?;
    let give = list(action, "groups")?.iter().map(|g| if g["give"].is_null() { Ok(None) } else { id(&g["give"]).map(Some) }).collect::<Result<Vec<_>, _>>()?;
    if groups.iter().zip(&give).any(|(g, to)| to.is_some_and(|to| !g.kept().contains(&to))) { return Err("one that is not kept is given nothing".into()); }
    let b = Store(device);
    let mut lib = p.write();
    let as_shown = approval::check(lib.library(), &groups)?;
    let at = now() as i64;
    let (mut went, mut gone, mut gave, mut stopped) = (Vec::new(), Vec::new(), Vec::new(), None);
    'all: for ((g, to), _) in groups.iter().zip(&give).zip(&as_shown).filter(|(_, ok)| **ok) {
        if let Some(to) = to {
            if let Err(e) = crate::photos_clean::give(&mut lib, &b, to, &g.go, at, &mut gave) { stopped = Some(e); break 'all; }
        }
        let kept = g.kept();
        let on = approval::handed_on(lib.library(), &g.go, &kept);
        for id in &g.go {
            // with what shows as a part of it (a Live Photo's moving half)
            let done = lib.change_all(&b, id, at, |l, i| {
                l.trash(i, at)?;
                if let Some(i) = l.items.get_mut(&hex::encode(i)).filter(|i| i.id == *id) { approval::goes(i, &kept); }
                Ok(())
            });
            // what went stays said, so that it can be taken back
            if let Err(e) = done { stopped = Some(e); break 'all; }
            went.push(hex::encode(id));
            gone.push(*id);
        }
        if !kept.is_empty() {
            for (id, kept) in on {
                let handed = lib.change(&b, &id, at, |l| { if let Some(i) = l.items.get_mut(&hex::encode(id)) { approval::goes(i, &kept); } Ok(()) });
                // it may come back then, and is never lost
                if let Err(e) = handed { eprintln!("photos: what one in Trash went for is not written: {e}"); }
            }
        }
    }
    drop(lib);
    told(device, p, Now::Trashed, &gone);
    let changed: Vec<usize> = as_shown.iter().enumerate().filter(|(_, ok)| !**ok).map(|(n, _)| n).collect();
    Ok(json!({ "at": at, "went": went, "gave": gave, "changed": changed, "stopped": stopped }))
}

// Out of Trash, those that approval put there and that are still there for it;
// and what was given for them is taken back
fn undo(device: &Device, p: &Shared, at: i64, ids: &[Id], gave: &Value) -> Result<Value, String> {
    let b = Store(device);
    let mut lib = p.write();
    let (mut back, mut done) = (Vec::new(), Ok(()));
    for id in ids {
        if lib.get(id, false).is_none_or(|i| i.trashed != Some(at)) { continue; }
        done = lib.change_all(&b, id, now() as i64, restore);
        if done.is_err() { break; }
        back.push(*id);
    }
    done = done.and_then(|()| crate::photos_clean::ungive(&mut lib, &b, gave, now() as i64));
    drop(lib);
    told(device, p, Now::Restored, &back);
    done.map(|()| json!({ "back": back.len() }))
}
// every part of Photos hears of these, and of what is shown as part of them
fn told(device: &Device, p: &Shared, now: Now, ids: &[Id]) {
    let all: Vec<Id> = { let lib = p.read(); ids.iter().flat_map(|i| lib.library().parts(i).into_iter().chain([*i])).collect() };
    after(device, now, &all);
}
fn restore(l: &mut commonty_photos_core::library::Library, id: &Id) -> Result<(), String> {
    l.restore(id)?;
    if let Some(i) = l.items.get_mut(&hex::encode(id)) { approval::forgets(i); }
    Ok(())
}

/// What approvals on two devices took between them comes out of Trash again,
/// once this device has read both (approval.rs, `lost`).
pub(crate) fn bring_back(device: &Device, p: &Shared) -> Result<(), String> {
    if approval::lost(p.read().library()).is_empty() { return Ok(()); }
    let b = Store(device);
    let mut lib = p.write();
    for id in approval::lost(lib.library()) { lib.change_all(&b, &id, now() as i64, restore)?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn originals_are_held_while_there_is_room_the_first_always() {
        let s: Several<usize> = Several::new(10, |n| *n);
        let of = |id: u8, n: usize| s.of(&[id; 32], || Ok(n), || true).map(|t| t.is_some());
        assert!(of(1, 4).is_err(), "nobody wants it");
        s.want(&[[1; 32], [2; 32], [3; 32]]);
        assert_eq!((of(1, 4), of(2, 4), of(3, 4)), (Ok(true), Ok(true), Ok(false)));
        assert!(s.held(&[1; 32]).is_some() && s.held(&[2; 32]).is_some() && s.held(&[3; 32]).is_none());
        // the page moved on: the first wanted now takes the place of the last
        s.want(&[[3; 32], [2; 32], [1; 32]]);
        assert_eq!(of(3, 4), Ok(true));
        assert!(s.held(&[1; 32]).is_none() && s.held(&[2; 32]).is_some());
        // one too large for all of it is held alone, and not wanted it goes
        s.want(&[[4; 32], [3; 32]]);
        assert_eq!(of(4, 40), Ok(true));
        assert!(s.held(&[3; 32]).is_none());
        assert_eq!(s.of(&[3; 32], || panic!("no room"), || true).unwrap(), None);
        s.clear();
        assert!(s.held(&[4; 32]).is_none());
        // left while it was made
        s.want(&[[5; 32]]);
        assert!(s.of(&[5; 32], || { s.clear(); Ok(1) }, || true).is_err());
    }
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod on_a_device {
    use super::*;
    use crate::photos::{library_of, PhotosExt};
    use commonty_app_device::testing::{alone, PIN};

    struct Here { d: Device, ids: Vec<Value>, _tmp: tempfile::TempDir }
    fn here(n: u32) -> Here {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let files = (0..n).map(|i| {
            let mut out = Vec::new();
            // the same scene, a little further on and softer each time
            let img = image::RgbImage::from_fn(320, 240, |x, y| {
                let v = ((x + 4 * i) / 11 * 53 + y / 13 * 91) % 200;
                image::Rgb([v as u8 + 20, 90, 200 - v as u8])
            });
            let img = if i == 0 { img } else { image::imageops::blur(&img, i as f32) };
            image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
            (format!("{i}.jpg"), out, 1_700_000_000 + i64::from(i))
        }).collect();
        let ids = d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].clone()).collect();
        Here { d, ids, _tmp: tmp }
    }
    impl Here {
        fn ask(&self, a: Value) -> Result<Value, String> { self.d.photos(&a) }
        fn shown(&self, of: &[usize]) -> Vec<Value> {
            let facts = self.ask(json!({ "do": "compare", "ids": of.iter().map(|n| self.ids[*n].clone()).collect::<Vec<_>>() })).unwrap();
            facts.as_array().unwrap().iter().map(|f| json!([f["id"], f["stamp"]])).collect()
        }
        fn trash(&self) -> Vec<Value> {
            let t = library_of(&self.d).unwrap();
            let t = t.read();
            self.ids.iter().filter(|i| t.library().get(&id(i).unwrap()).is_some_and(|i| i.trashed.is_some())).cloned().collect()
        }
    }

    #[test]
    fn a_moving_half_goes_and_comes_back_with_its_photo() {
        use commonty_photos_core::facts::{As, Facts, With};
        let h = here(3);
        let (photo, half) = (id(&h.ids[0]).unwrap(), id(&h.ids[2]).unwrap());
        library_of(&h.d).unwrap().write().change(&Store(&h.d), &half, 1_800_000_000, |l| l.set_facts(&half, &Facts { with: Some(With { of: photo, part: As::Motion }), ..Default::default() })).unwrap();
        let did = h.ask(json!({ "do": "compareApprove", "groups": [{ "all": h.shown(&[0, 1]), "go": [h.ids[0]] }] })).unwrap();
        assert_eq!(did["went"], json!([h.ids[0]]));
        assert_eq!(h.trash(), [h.ids[0].clone(), h.ids[2].clone()]);
        h.ask(json!({ "do": "compareUndo", "at": did["at"], "ids": did["went"] })).unwrap();
        assert!(h.trash().is_empty());
    }

    #[test]
    fn what_differs_is_said_and_the_sharper_one_measured() {
        let h = here(3);
        let album = "a".repeat(32);
        h.ask(json!({ "do": "albumNew", "album": album, "name": "Trip" })).unwrap();
        h.ask(json!({ "do": "albumAdd", "album": album, "ids": [h.ids[1]] })).unwrap();
        let f = h.ask(json!({ "do": "compare", "ids": h.ids })).unwrap();
        assert_eq!((&f[0]["name"], &f[0]["w"], &f[0]["h"], &f[0]["albums"], &f[1]["albums"]), (&json!("0.jpg"), &json!(320), &json!(240), &json!([]), &json!(["Trip"])));
        let m = h.ask(json!({ "do": "compareMeasure", "ids": h.ids })).unwrap();
        let sharp: Vec<f64> = m.as_array().unwrap().iter().map(|m| m["sharp"].as_f64().unwrap()).collect();
        assert!(sharp[0] > sharp[1] && sharp[1] > sharp[2], "{sharp:?}");
        // the second was taken four pixels further on
        assert!((m[1]["by"][0].as_f64().unwrap() + 4.0 / 320.0).abs() < 0.005, "{m}");
        assert_eq!(m[0]["by"], Value::Null);
    }

    #[test]
    fn several_originals_are_open_at_once_and_their_pieces_served() {
        let h = here(3);
        let token = h.ask(json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
        let piece = |n: usize| h.d.photo_bytes(&format!("/{token}/d/0/0-0/{}", h.ids[n].as_str().unwrap()));
        h.ask(json!({ "do": "compareWant", "ids": h.ids[..2] })).unwrap();
        for n in 0..2 { assert_eq!(h.ask(json!({ "do": "compareDeep", "id": h.ids[n] })).unwrap(), json!({ "width": 320, "height": 240 })); }
        assert!(piece(0).is_ok() && piece(1).is_ok() && piece(2).is_err());
        assert!(h.ask(json!({ "do": "compareDeep", "id": h.ids[2] })).is_err(), "not wanted");
        h.ask(json!({ "do": "compareWant", "ids": [] })).unwrap();
        assert!(piece(0).is_err(), "let go");
    }

    #[test]
    fn nothing_goes_to_trash_but_what_an_approval_showed() {
        let h = here(4);
        let all = h.shown(&[0, 1, 2]);
        // not shown, none kept, a stamp of something else: nothing goes
        let bad = [json!({ "all": all, "go": [h.ids[3]] }), json!({ "all": all, "go": h.ids[..3] }), json!({ "all": [], "go": [h.ids[0]] })];
        for g in bad { assert!(h.ask(json!({ "do": "compareApprove", "groups": [g] })).is_err()); }
        let other = vec![all[0].clone(), json!([h.ids[1], "0"])];
        let r = h.ask(json!({ "do": "compareApprove", "groups": [{ "all": other, "go": [h.ids[1]] }] })).unwrap();
        assert_eq!((&r["went"], &r["changed"]), (&json!([]), &json!([0])));
        for what in ["compare", "compareWant", "compareMeasure"] { h.ask(json!({ "do": what, "ids": h.ids })).unwrap(); }
        assert!(h.trash().is_empty());

        // one group changed since it was shown; the other goes alone
        let pair = h.shown(&[2, 3]);
        h.ask(json!({ "do": "favourite", "id": h.ids[3], "on": true })).unwrap();
        let first = h.shown(&[0, 1]);
        let r = h.ask(json!({ "do": "compareApprove", "groups": [{ "all": pair, "go": [h.ids[2]] }, { "all": first, "go": [h.ids[1]] }] })).unwrap();
        assert_eq!((&r["went"], &r["changed"], &r["stopped"]), (&json!([h.ids[1]]), &json!([0]), &Value::Null));
        assert_eq!(h.trash(), [h.ids[1].clone()]);
        assert_eq!(h.shown(&[0, 1]).len(), 1, "one in Trash is in no group");
        // and back in one step, what was put there by hand since staying
        h.ask(json!({ "do": "trash", "id": h.ids[0] })).unwrap();
        assert_eq!(h.ask(json!({ "do": "compareUndo", "at": r["at"], "ids": [h.ids[1]] })).unwrap()["back"], 1);
        assert_eq!(h.trash(), [h.ids[0].clone()]);
    }

    #[test]
    fn hidden_ones_are_in_no_group_even_while_hidden_is_open() {
        let h = here(2);
        let all = h.shown(&[0, 1]);
        h.ask(json!({ "do": "hide", "id": h.ids[1], "on": true })).unwrap();
        h.d.photos_open_hidden(&Some(zeroize::Zeroizing::new(PIN.into()))).unwrap();
        assert_eq!(h.shown(&[0, 1]).len(), 1);
        assert_eq!(h.ask(json!({ "do": "compareMeasure", "ids": h.ids })).unwrap().as_array().unwrap().len(), 1);
        h.ask(json!({ "do": "compareWant", "ids": h.ids })).unwrap();
        assert!(h.ask(json!({ "do": "compareDeep", "id": h.ids[1] })).is_err());
        let r = h.ask(json!({ "do": "compareApprove", "groups": [{ "all": all, "go": [h.ids[1]] }] })).unwrap();
        assert_eq!((&r["went"], &r["changed"]), (&json!([]), &json!([0])));
        assert!(h.trash().is_empty());
    }

    // Two devices approved the same pair at once, each keeping the other one:
    // here as the entries stand once both were read
    #[test]
    fn approvals_on_two_devices_never_empty_a_group() {
        let h = here(2);
        let all = h.shown(&[0, 1]);
        let p = library_of(&h.d).unwrap();
        h.ask(json!({ "do": "compareApprove", "groups": [{ "all": all, "go": [h.ids[1]] }] })).unwrap();
        // what the other one wrote
        let (one, other) = (id(&h.ids[0]).unwrap(), id(&h.ids[1]).unwrap());
        p.write().change(&Store(&h.d), &one, 9, |l| { l.trash(&one, 9)?; approval::goes(l.items.get_mut(&hex::encode(one)).unwrap(), &[other]); Ok(()) }).unwrap();
        assert_eq!(h.trash().len(), 2);
        // emptied before anything brought them back: neither leaves
        assert_eq!(h.ask(json!({ "do": "emptyTrash" })).unwrap()["gone"], 0);
        assert_eq!(h.trash().len(), 2);
        crate::photos::read_again(&h.d);
        assert!(h.trash().is_empty(), "both are back, for the person to choose again");
        // by hand both may go, and for good
        for i in &h.ids { h.ask(json!({ "do": "trash", "id": i })).unwrap(); }
        crate::photos::read_again(&h.d);
        assert_eq!(h.trash().len(), 2);
        assert_eq!(h.ask(json!({ "do": "emptyTrash" })).unwrap()["gone"], 2);
    }
}
