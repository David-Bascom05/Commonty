//! Keeping some of a group of photos and putting the rest in Trash
//! (photos.md, Similar photos and comparing). Nothing goes there by itself:
//! only what a person was shown and approved, as it was when they were shown
//! it. What each one went for is written on it, so that approvals made on two
//! devices at once, each keeping another of the same photos, never leave a
//! group with none.
use crate::library::{Item, Library};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub type Id = [u8; 32];

/// What a photo was when it was shown: another text once anything about it
/// or the albums it is in has changed. None for one that is not there, is
/// hidden or is in Trash: those are in no group.
pub fn stamp(lib: &Library, id: &Id) -> Option<String> {
    let item = lib.get(id).filter(|i| !i.hidden && i.trashed.is_none())?;
    let mut h = blake3::Hasher::new();
    h.update(&serde_json::to_vec(item).ok()?);
    for (key, album) in &lib.albums {
        if album.items.contains(id) { h.update(key.as_bytes()).update(b"\0"); }
    }
    Some(h.finalize().to_hex()[..32].to_string())
}

/// One group as it was shown and what the person said of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// every photo shown, each with its stamp
    pub all: Vec<(Id, String)>,
    /// those to go
    pub go: Vec<Id>,
    /// the person saw that none of them is kept
    pub none: bool,
}

impl Group {
    pub fn kept(&self) -> Vec<Id> { self.all.iter().map(|(i, _)| *i).filter(|i| !self.go.contains(i)).collect() }
}

/// Which of the groups still are what was shown. Refused whole where the
/// approval itself makes no sense: a photo to go that no group showed, one
/// kept in a group and not in another, a group with none kept unsaid.
pub fn check(lib: &Library, groups: &[Group]) -> Result<Vec<bool>, String> {
    let go: BTreeSet<&Id> = groups.iter().flat_map(|g| &g.go).collect();
    for g in groups {
        if !g.go.iter().all(|i| g.all.iter().any(|(a, _)| a == i)) { return Err("a photo that was not shown".into()); }
        let kept = g.kept();
        if kept.is_empty() && !g.none { return Err("none of a group is kept".into()); }
        if kept.iter().any(|i| go.contains(i)) { return Err("a photo is kept in one group and not in another".into()); }
    }
    Ok(groups.iter().map(|g| g.all.iter().all(|(i, was)| stamp(lib, i).as_ref() == Some(was))).collect())
}

// What is written on a photo that went to Trash in an approval: when, which
// is when it went there, and the ones kept instead. `went`, `goes` and
// `forgets` alone know where it stands.
const FIELD: &str = "approved";
#[derive(Serialize, Deserialize)]
struct Went { at: i64, r#for: Vec<String> }

/// The photos it went to Trash for; none for one that is not there, or that
/// a person put there by hand.
pub fn went(item: &Item) -> Option<Vec<Id>> {
    let w: Went = serde_json::from_value(item.other.get(FIELD)?.clone()).ok()?;
    let kept: Vec<Id> = w.r#for.iter().filter_map(|i| crate::fingerprint::parse(i)).collect();
    (item.trashed == Some(w.at) && !kept.is_empty()).then_some(kept)
}
/// Written on one in Trash: it is there for these
pub fn goes(item: &mut Item, kept: &[Id]) {
    let Some(at) = item.trashed else { return };
    if let Ok(v) = serde_json::to_value(Went { at, r#for: kept.iter().map(hex::encode).collect() }) { item.other.insert(FIELD.into(), v); }
}
pub fn forgets(item: &mut Item) { item.other.remove(FIELD); }

/// Those in Trash for a photo that goes now for `kept`: they are there for
/// these from now on.
pub fn handed_on(lib: &Library, go: &[Id], kept: &[Id]) -> Vec<(Id, Vec<Id>)> {
    lib.items.values().filter(|i| !go.contains(&i.id)).filter_map(|i| {
        let was = went(i)?;
        if !was.iter().any(|k| go.contains(k)) { return None; }
        let now: BTreeSet<Id> = was.into_iter().filter(|k| !go.contains(k)).chain(kept.iter().copied()).collect();
        Some((i.id, now.into_iter().collect()))
    }).collect()
}

/// Photos that approvals on two devices took between them: each went for
/// others that went too. The kept ones come back, and one whose kept ones
/// are all gone for good comes back itself. The same on every device. One a
/// person then put in Trash by hand stays there, and so does what went for it.
pub fn lost(lib: &Library) -> BTreeSet<Id> {
    let mut back = BTreeSet::new();
    for i in lib.items.values() {
        let Some(kept) = went(i) else { continue };
        let there: Vec<&Item> = kept.iter().filter_map(|k| lib.get(k)).collect();
        if there.iter().any(|k| k.trashed.is_none() || went(k).is_none()) { continue; }
        if there.is_empty() { back.insert(i.id); } else { back.extend(there.iter().map(|k| k.id)); }
    }
    back
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::item;

    fn library(n: u8) -> Library {
        let mut lib = Library::default();
        for i in 1..=n { lib.add(item(i, 100 + i64::from(i))).unwrap(); }
        lib
    }
    fn group(lib: &Library, all: &[u8], go: &[u8]) -> Group {
        Group { all: all.iter().map(|i| ([*i; 32], stamp(lib, &[*i; 32]).unwrap())).collect(), go: go.iter().map(|i| [*i; 32]).collect(), none: false }
    }
    // as a device does it
    fn approve(lib: &mut Library, g: &Group, now: i64) {
        assert_eq!(check(lib, std::slice::from_ref(g)).unwrap(), [true]);
        let kept = g.kept();
        let on = handed_on(lib, &g.go, &kept);
        for id in &g.go { lib.trash(id, now).unwrap(); goes(lib.items.get_mut(&hex::encode(id)).unwrap(), &kept); }
        for (id, kept) in on { goes(lib.items.get_mut(&hex::encode(id)).unwrap(), &kept); }
    }
    // the entries one device changed, taken in by the other
    fn joined(base: &Library, a: &Library, b: &Library) -> Library {
        let mut out = b.clone();
        for (k, i) in &a.items { if base.items.get(k) != Some(i) { out.items.insert(k.clone(), i.clone()); } }
        out
    }
    fn in_trash(lib: &Library) -> Vec<u8> { lib.items.values().filter(|i| i.trashed.is_some()).map(|i| i.id[0]).collect() }

    #[test]
    fn a_group_that_changed_since_it_was_shown_is_not_in_the_approval() {
        type Does = fn(&mut Library);
        let does: [Does; 7] = [
            |l| l.favourite(&[2; 32], true).unwrap(),
            |l| l.caption(&[1; 32], Some("us".into())).unwrap(),
            |l| l.trash(&[1; 32], 5).unwrap(),
            |l| l.hide(&[2; 32], true).unwrap(),
            |l| { l.album_new("a", "Trip", 0).unwrap(); l.album_add("a", &[[2; 32]]).unwrap(); },
            |l| { l.drop_entry(&[1; 32]); },
            |l| l.items.get_mut(&hex::encode([2; 32])).unwrap().taken += 1,
        ];
        for (n, change) in does.iter().enumerate() {
            let mut lib = library(4);
            let groups = [group(&lib, &[1, 2], &[2]), group(&lib, &[3, 4], &[4])];
            assert_eq!(check(&lib, &groups).unwrap(), [true, true]);
            change(&mut lib);
            assert_eq!(check(&lib, &groups).unwrap(), [false, true], "{n}");
        }
    }

    #[test]
    fn only_what_was_shown_can_go_and_none_kept_is_said() {
        let lib = library(4);
        let one = group(&lib, &[1, 2], &[2]);
        assert!(check(&lib, &[Group { go: vec![[3; 32]], ..one.clone() }]).is_err(), "not shown");
        let none = group(&lib, &[1, 2], &[1, 2]);
        assert!(check(&lib, std::slice::from_ref(&none)).is_err());
        assert_eq!(check(&lib, &[Group { none: true, ..none }]).unwrap(), [true]);
        assert!(check(&lib, &[one, group(&lib, &[2, 3], &[3])]).is_err(), "kept in one and not in the other");
    }

    #[test]
    fn hidden_ones_and_those_in_trash_are_in_no_group() {
        let mut lib = library(3);
        lib.hide(&[1; 32], true).unwrap();
        lib.trash(&[2; 32], 9).unwrap();
        assert!(stamp(&lib, &[1; 32]).is_none() && stamp(&lib, &[2; 32]).is_none() && stamp(&lib, &[9; 32]).is_none());
        assert!(stamp(&lib, &[3; 32]).is_some());
    }

    #[test]
    fn approvals_on_two_devices_at_once_leave_every_group_one() {
        // each keeps another one
        let base = library(3);
        let (mut a, mut b) = (base.clone(), base.clone());
        approve(&mut a, &group(&base, &[1, 2, 3], &[2, 3]), 50);
        approve(&mut b, &group(&base, &[1, 2, 3], &[1, 3]), 60);
        assert!(lost(&a).is_empty() && lost(&b).is_empty(), "one approval alone is as it was made");
        for both in [joined(&base, &a, &b), joined(&base, &b, &a)] {
            assert_eq!(in_trash(&both), [1, 2, 3]);
            assert_eq!(lost(&both), [[1; 32], [2; 32]].into(), "both kept ones, and only those");
        }
        // round a ring of three
        let (mut a, mut b, mut c) = (base.clone(), base.clone(), base.clone());
        approve(&mut a, &group(&base, &[1, 2], &[1]), 50);
        approve(&mut b, &group(&base, &[2, 3], &[2]), 50);
        approve(&mut c, &group(&base, &[1, 3], &[3]), 50);
        let all = joined(&base, &c, &joined(&base, &a, &b));
        assert_eq!(in_trash(&all), [1, 2, 3]);
        assert_eq!(lost(&all).len(), 3);
        // a pair of which the kept one went for a third at the same time
        let (mut a, mut b) = (base.clone(), base.clone());
        approve(&mut a, &group(&base, &[1, 2], &[2]), 50);
        approve(&mut b, &group(&base, &[1, 3], &[1]), 50);
        assert_eq!(lost(&joined(&base, &a, &b)), [[1; 32]].into());
        // and the kept one left Trash for good there
        let mut gone = a.clone();
        gone.drop_entry(&[1; 32]);
        assert_eq!(lost(&gone), [[2; 32]].into());
    }

    #[test]
    fn one_after_the_other_nothing_comes_back() {
        let mut lib = library(3);
        let g = group(&lib, &[1, 2], &[2]);
        approve(&mut lib, &g, 50);
        let g = group(&lib, &[1, 3], &[1]);
        approve(&mut lib, &g, 60);
        assert_eq!(in_trash(&lib), [1, 2]);
        assert!(lost(&lib).is_empty());
        assert_eq!(went(lib.get(&[2; 32]).unwrap()), Some(vec![[3; 32]]));
        // the last one by hand: a person wants none of them
        lib.trash(&[3; 32], 70).unwrap();
        assert!(lost(&lib).is_empty());
        // one taken out of Trash and put there again by hand went for nothing
        lib.restore(&[2; 32]).unwrap();
        lib.trash(&[2; 32], 80).unwrap();
        assert_eq!(went(lib.get(&[2; 32]).unwrap()), None);
    }
}
