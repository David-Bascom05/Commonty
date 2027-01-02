//! The timeline's closed series on this device (docs/design/photos-similar.md):
//! what shows as one is worked out again after a change, and the person puts
//! another shot on top, takes one out or puts some together. None of it
//! touches more than where a photo stands.
use crate::photos::Store;
use crate::photos_similar::Looks;
use commonty_app_device::device::{now, Device};
use commonty_photos_core::copies::original_of;
use commonty_photos_core::facts::Stands;
use commonty_photos_core::{closed, fingerprint};
use commonty_photos_store::{Blobs, Photos, Shared};
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Id = [u8; 32];

/// Works out what shows as one, where the library or the looks are others
/// than at the last time. The page is told when it is another.
pub(crate) fn close(device: &Device, lib: &Shared, looks: &Looks) {
    let did = looks.closing(lib, || crate::photos_similar::wanted(device), |p, seen| p.close(closed::closed(p.library(), seen)));
    match did {
        Ok(true) => device.tell_page("photos"),
        Ok(false) => {}
        Err(e) => eprintln!("photos: what shows as one is not kept: {e}"),
    }
}

fn ids(v: &Value) -> Result<Vec<Id>, String> {
    let all = v.as_array().ok_or("say which photos")?;
    if all.is_empty() || all.len() > crate::photos_many::MOST { return Err(format!("one to {} photos at once", crate::photos_many::MOST)); }
    all.iter().map(|x| x.as_str().and_then(fingerprint::parse).ok_or_else(|| "not a photo's id".into())).collect()
}

/// The group a photo of the timeline is in, whichever of it: the one on top,
/// and all of them in the order taken. None for one that stands alone.
pub(crate) fn of(lib: &Photos, id: &Id) -> Option<(Id, Vec<Id>)> {
    let c = lib.closed();
    let top = *c.over(id).unwrap_or(id);
    lib.shows_for(&top).filter(|all| all.contains(id)).map(|all| (top, all))
}

type To = BTreeMap<Id, Stands>;

fn on_top(lib: &Photos, id: &Id) -> To {
    let now_top = of(lib, id).map(|g| g.1).unwrap_or_default().iter().filter_map(|i| lib.library().get(i)?.stands().top).max();
    let was = lib.library().get(id).map(|i| i.stands()).unwrap_or_default();
    [(*id, Stands { top: Some((now() as i64).max(now_top.unwrap_or(0) + 1)), ..was })].into()
}

fn out(lib: &Photos, out: &[Id]) -> To {
    let item = |i: &Id| lib.library().get(i);
    let mut to: To = out.iter().map(|i| (*i, Stands { apart: true, ..Default::default() })).collect();
    for i in out {
        // what was put beside it stays with the rest
        let rest: Vec<Id> = of(lib, i).map(|g| g.1).unwrap_or_default().into_iter()
            .filter(|x| !out.contains(x) && !item(x).and_then(original_of).is_some_and(|o| out.contains(&o))).collect();
        let stands = |x: &Id| item(x).map(|x| x.stands()).unwrap_or_default();
        let Some(first) = rest.iter().find(|x| stands(x).beside.is_none()).or(rest.first()) else { continue };
        for x in &rest {
            let s = stands(x);
            if s.beside.is_some_and(|b| out.contains(&b)) { to.insert(*x, Stands { beside: Some(*first).filter(|f| f != x), ..s }); }
        }
    }
    to
}

fn together(lib: &Photos, ids: &[Id]) -> Result<To, String> {
    let mut all: Vec<_> = ids.iter().filter_map(|i| lib.library().get(i)).collect();
    all.sort_by_key(|i| (i.taken, i.id));
    all.dedup_by_key(|i| i.id);
    // an edited copy is with its original, wherever that goes
    let (copies, all): (Vec<_>, Vec<_>) = all.into_iter().partition(|i| original_of(i).is_some_and(|o| ids.contains(&o)));
    let first = all.first().ok_or("no such photo")?;
    if all.len() + copies.len() < 2 { return Err("two photos or more show as one".into()); }
    let mut to: To = copies.iter().map(|i| (i.id, Stands::default())).collect();
    to.insert(first.id, Stands { beside: None, ..first.stands() });
    to.extend(all[1..].iter().map(|i| (i.id, Stands { beside: Some(first.id), ..Default::default() })));
    Ok(to)
}

fn said(i: &Id, s: &Stands) -> Value { json!({ "id": hex::encode(i), "apart": s.apart, "beside": s.beside.map(hex::encode), "top": s.top }) }
fn back(v: &Value) -> Result<To, String> {
    let all = v.as_array().filter(|a| a.len() <= 2 * crate::photos_many::MOST).ok_or("say how they stood")?;
    all.iter().map(|x| {
        let id = x["id"].as_str().and_then(fingerprint::parse).ok_or("not a photo's id")?;
        Ok((id, Stands { apart: x["apart"] == true, beside: x["beside"].as_str().and_then(fingerprint::parse), top: x["top"].as_i64() }))
    }).collect()
}

// Each that stands otherwise than before, and how those stood. A photo that
// is Hidden or in Trash is not moved, nor told of
fn stand(p: &Shared, b: &dyn Blobs, action: &Value) -> Result<Vec<Value>, String> {
    let mut lib = p.write();
    let to = match action["to"].as_str().unwrap_or_default() { "as" => back(&action["was"])?, what => {
        let ids = ids(&action["ids"])?;
        seen(&lib, &ids)?;
        match what { "top" if ids.len() == 1 => on_top(&lib, &ids[0]), "out" => out(&lib, &ids), "together" => together(&lib, &ids)?, _ => return Err("say where they go".into()) }
    } };
    seen(&lib, &to.keys().copied().collect::<Vec<_>>())?;
    let mut was = Vec::new();
    for (i, s) in to {
        let before = lib.library().get(&i).map(|x| x.stands()).unwrap_or_default();
        if before == s { continue; }
        lib.change(b, &i, now() as i64, |l| { if let Some(x) = l.items.get_mut(&i) { x.set_stands(&s); } Ok(()) })?;
        was.push(said(&i, &before));
    }
    Ok(was)
}
fn seen(lib: &Photos, ids: &[Id]) -> Result<(), String> {
    lib.check(ids, false)?;
    if ids.iter().any(|i| lib.get(i, false).is_none_or(|x| x.hidden || x.trashed.is_some())) { return Err("no such photo".into()); }
    Ok(())
}

/// The window's requests: `series`, the group a photo is in; `stand`, the
/// person's word on it. `entry`: a photo as the window has it.
pub(crate) fn asked(device: &Device, p: &Shared, looks: &Looks, what: &str, action: &Value, entry: impl Fn(&Photos, &Id) -> Option<Value>) -> Result<Value, String> {
    if what == "stand" {
        let was = stand(p, &Store(device), action)?;
        close(device, p, looks);
        return Ok(json!({ "was": was }));
    }
    let id = action["id"].as_str().and_then(fingerprint::parse).ok_or("say which photo")?;
    let lib = p.read();
    seen(&lib, &[id])?;
    Ok(of(&lib, &id).map_or(Value::Null, |(top, all)| json!({ "top": hex::encode(top), "entries": all.iter().filter_map(|i| entry(&lib, i)).collect::<Vec<_>>() })))
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::photos_similar::tests::{open, world, World, T};
    use commonty_photos_core::library::View;

    struct Shown { w: World, l: Looks }
    fn shown() -> Shown {
        let s = Shown { w: world(), l: Looks::default() };
        s.w.make(&s.l);
        s.close();
        s
    }
    impl Shown {
        fn close(&self) -> bool { self.l.closing(&self.w.p, || true, |p, seen| p.close(closed::closed(p.library(), seen))).unwrap() }
        fn timeline(&self) -> Vec<usize> { let mut all = self.w.is(&self.w.p.read().listed(View::Timeline, false).iter().map(|x| x.1).collect::<Vec<_>>()); all.sort_unstable(); all }
        fn stand(&self, to: &str, of: &[usize]) -> Value {
            let was = stand(&self.w.p, &self.w.b, &json!({ "to": to, "ids": of.iter().map(|n| hex::encode(self.w.ids[*n])).collect::<Vec<_>>() })).unwrap();
            self.close();
            json!(was)
        }
        fn group(&self, n: usize) -> Option<(usize, Vec<usize>)> { of(&self.w.p.read(), &self.w.ids[n]).map(|(top, all)| (self.w.is(&[top])[0], self.w.is(&all))) }
    }

    #[test]
    fn three_shots_show_as_one_which_can_be_another_and_after_a_restart_too() {
        let s = shown();
        let top = s.group(0).unwrap().0;
        assert_eq!(s.timeline(), [top, 3, 4]);
        assert_eq!((s.group(0), s.group(3)), (Some((top, vec![0, 1, 2])), None));
        assert_eq!(s.w.p.read().under().values().sum::<u32>(), 2, "all five are counted");
        assert!(!s.close(), "nothing is another: nothing is worked out");
        for n in [2, 0, 1] {
            s.stand("top", &[n]);
            assert_eq!((s.timeline(), s.group(0).unwrap().0), (vec![n, 3, 4], n));
        }
        // known at once when it is opened again, before anything is looked at
        let again = open(s.w.dir.path(), &s.w.facts);
        assert_eq!(s.w.is(&again.listed(View::Timeline, false).iter().map(|x| x.1).collect::<Vec<_>>()).len(), 3);
        // in every other view each photo is by itself
        assert_eq!(again.timeline().len(), 5);
    }

    #[test]
    fn taken_out_and_put_in_by_hand_and_back_as_it_was() {
        let s = shown();
        let was = s.stand("out", &[1]);
        assert_eq!(s.group(0).unwrap().1, [0, 2]);
        assert_eq!(s.timeline().len(), 4);
        // another view put with them, and then the one it was put beside taken out
        s.stand("together", &[0, 3]);
        assert_eq!(s.group(3).unwrap().1, [0, 2, 3]);
        s.stand("out", &[0]);
        assert_eq!((s.group(3).unwrap().1, s.group(0)), (vec![2, 3], None));
        // and back: how they stood is all that is needed
        stand(&s.w.p, &s.w.b, &json!({ "to": "as", "was": was })).unwrap();
        s.close();
        assert!(s.group(1).is_some());
        // those taken out can be put together again
        s.stand("together", &[0, 1, 2]);
        assert_eq!(s.group(0).unwrap().1, [0, 1, 2, 3]);
    }

    #[test]
    fn a_hidden_one_or_one_in_trash_is_in_no_group_and_is_not_moved_and_takes_none_with_it() {
        for hide in [true, false] {
            let s = shown();
            let top = s.group(0).unwrap().0;
            let id = s.w.ids[top];
            s.w.p.write().change(&s.w.b, &id, T + 9, |l| if hide { l.hide(&id, true) } else { l.trash(&id, T + 9) }).unwrap();
            // before it is worked out again: the others are all there
            assert_eq!(s.timeline().len(), 4);
            assert!((0..3).all(|n| s.group(n).is_none_or(|g| !g.1.contains(&top))));
            s.close();
            assert_eq!((s.timeline().len(), s.group(if top == 0 { 1 } else { 0 }).unwrap().1.len()), (3, 2));
            let asks = [json!({ "to": "top", "ids": [hex::encode(id)] }), json!({ "to": "as", "was": [{ "id": hex::encode(id), "apart": true }] })];
            for a in asks { assert_eq!(stand(&s.w.p, &s.w.b, &a).unwrap_err(), "no such photo"); }
        }
    }

    #[test]
    fn turned_off_every_photo_shows_and_nothing_of_it_is_kept() {
        let s = shown();
        s.l.forget(&s.w.p.read()).unwrap();
        assert_eq!(s.timeline(), [0, 1, 2, 3, 4]);
        assert!(!s.l.closing(&s.w.p, || false, |_, _| panic!("worked out while it is off")).unwrap());
        assert!(open(s.w.dir.path(), &s.w.facts).closed().is_empty());
    }
}
