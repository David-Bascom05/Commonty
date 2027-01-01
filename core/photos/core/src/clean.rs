//! What Clean up offers (docs/design/photos-similar.md): photos to keep one
//! of, and photos to look through, with what is marked to go beforehand.
//! Nothing here moves a photo: the marks are a beginning, and only an
//! approval of what a person was shown puts any in Trash (approval.rs).
use crate::library::{entry, Item, Library};
use crate::similar::{self, Closer, Id, Pair, Seen};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind { Copies, Series, Edited, Blurred, Clutter, Videos }
impl Kind {
    pub const ALL: [(Kind, &'static str); 6] = [(Kind::Copies, "copies"), (Kind::Series, "series"), (Kind::Edited, "edited"), (Kind::Blurred, "blurred"), (Kind::Clutter, "clutter"), (Kind::Videos, "videos")];
    pub fn named(s: &str) -> Option<Kind> { Kind::ALL.iter().find(|k| k.1 == s).map(|k| k.0) }
    /// Whether its photos belong together, one of them to be kept; else each
    /// is looked at for itself.
    pub fn together(self) -> bool { matches!(self, Kind::Copies | Kind::Series | Kind::Edited) }
}

/// Photos shown with each other. `go`: marked beforehand. `sure`: not to be
/// looked at one by one before it may be approved with others.
#[derive(Clone, Debug, PartialEq)]
pub struct Set { pub ids: Vec<Id>, pub best: Option<Id>, pub go: Vec<Id>, pub sure: bool }

/// A video as large as this is very large.
pub const LARGE: u64 = 200_000_000;
// Less sharp than this in its tile is blurred. Measured on openly licensed
// pictures: one that moved 3.1; of 17 that did not 16 are 7 to 54 and one,
// through a microscope, 2.9; made soft by a hundredth of their width, 3.0 at most
const BLURRED: f32 = 4.0;

/// Photos only the person marks: a favourite, an edited one or one that was
/// edited as a copy, one in an album and one that is shared.
pub struct Spared(HashSet<Id>);
impl Spared {
    pub fn of(lib: &Library, shared: impl IntoIterator<Item = Id>) -> Spared {
        let mut all: HashSet<Id> = lib.albums.values().flat_map(|a| a.items.iter().copied()).chain(shared).collect();
        all.extend(lib.items.values().filter(|i| i.favourite || i.edits.is_some()).map(|i| i.id));
        all.extend(similar::plain(lib).filter_map(|i| similar::copy(lib, i)));
        Spared(all)
    }
    pub fn has(&self, id: &Id) -> bool { self.0.contains(id) }
}

/// The sets of one kind, the newest first; videos the largest first.
pub fn sets(lib: &Library, kind: Kind, seen: &impl Seen, looked: &BTreeMap<Pair, Closer>, spared: &Spared) -> Vec<Set> {
    let taken = |s: &Set| s.ids.iter().filter_map(|i| lib.get(i)).map(|i| i.taken).max();
    let but = |ids: &[Id], best: Id| ids.iter().filter(|i| **i != best && !spared.has(i)).copied().collect();
    let mut out: Vec<Set> = match kind {
        Kind::Copies => similar::copies(lib, looked).into_iter().map(|c| Set { best: Some(c.ids[0]), go: but(&c.ids, c.ids[0]), ids: c.ids, sure: c.sure }).collect(),
        Kind::Series => similar::series(lib, seen).into_iter().map(|s| Set { best: Some(s.best), go: but(&s.ids, s.best), ids: s.ids, sure: s.sure }).collect(),
        Kind::Edited => edited(lib, |_| true),
        Kind::Blurred => months(similar::plain(lib).filter(|i| !i.screenshot && seen.look(&i.id).is_some_and(|l| l.sharp < BLURRED)), |_| false),
        Kind::Clutter => months(similar::plain(lib).filter(|i| i.screenshot && !i.archived()), |i| !spared.has(&i.id)),
        Kind::Videos => {
            let mut all: Vec<&Item> = lib.items.values().filter(|i| i.media == 1 && i.bytes >= LARGE && !i.hidden && i.trashed.is_none() && lib.lead(i).is_none()).collect();
            all.sort_by_key(|i| (std::cmp::Reverse(i.bytes), i.id));
            return if all.is_empty() { vec![] } else { vec![Set { ids: all.iter().map(|i| i.id).collect(), best: None, go: vec![], sure: true }] };
        }
    };
    out.sort_by_key(|s| std::cmp::Reverse(taken(s)));
    out
}

/// An original and the copies edited from it, those that are `there`: none is
/// marked, the person says which goes.
pub fn edited(lib: &Library, there: impl Fn(&Id) -> bool) -> Vec<Set> {
    let mut by: BTreeMap<Id, Vec<&Item>> = BTreeMap::new();
    for i in similar::plain(lib).filter(|i| there(&i.id)) { if let Some(o) = similar::copy(lib, i).filter(|o| there(o)) { by.entry(o).or_default().push(i); } }
    by.into_iter().map(|(o, mut of)| {
        of.sort_by_key(|i| (i.changed, i.id));
        Set { ids: std::iter::once(o).chain(of.iter().map(|i| i.id)).collect(), best: None, go: vec![], sure: true }
    }).collect()
}

// each for itself, shown by its month
fn months<'a>(of: impl Iterator<Item = &'a Item>, go: impl Fn(&Item) -> bool) -> Vec<Set> {
    let mut by: BTreeMap<u32, Vec<&Item>> = BTreeMap::new();
    for i in of { by.entry(entry(i).month()).or_default().push(i); }
    by.into_values().map(|mut all| {
        all.sort_by_key(|i| (std::cmp::Reverse(i.taken), i.id));
        Set { go: all.iter().filter(|i| go(i)).map(|i| i.id).collect(), ids: all.iter().map(|i| i.id).collect(), best: None, sure: true }
    }).collect()
}

/// The space that comes free when these go: a stored original that another
/// photo shows as well stays.
pub fn space(lib: &Library, go: &HashSet<Id>) -> u64 {
    let kept: HashSet<&str> = lib.items.values().filter(|i| !go.contains(&i.id)).map(|i| i.content.as_str()).collect();
    let mut once = HashSet::new();
    go.iter().filter_map(|i| lib.get(i)).filter(|i| !kept.contains(i.content.as_str()) && once.insert(i.content.as_str())).map(|i| i.bytes).sum()
}

/// What one that is kept lacks and those that go have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lacks { pub place: Option<crate::library::Place>, pub caption: Option<String>, pub albums: Vec<String> }
impl Lacks {
    pub fn none(&self) -> bool { *self == Lacks::default() }
    pub fn of(lib: &Library, kept: &Id, go: &[Id]) -> Lacks {
        let Some(k) = lib.get(kept) else { return Lacks::default() };
        let from: Vec<&Item> = go.iter().filter_map(|i| lib.get(i)).collect();
        Lacks {
            place: if k.place.is_none() { from.iter().find_map(|i| i.place.clone()) } else { None },
            caption: if k.caption.is_none() { from.iter().find_map(|i| i.caption.clone()) } else { None },
            albums: lib.albums.iter().filter(|(_, a)| !a.items.contains(kept) && go.iter().any(|i| a.items.contains(i))).map(|(k, _)| k.clone()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copies;
    use crate::library::{item, Album, Place};
    use crate::similar::Look;
    use std::collections::HashMap;

    struct World { lib: Library, looks: HashMap<Id, Look> }
    fn tile(soft: bool) -> Vec<u8> { (0..64 * 64).flat_map(|i: u32| { let (x, y) = (i % 64, i / 64); let v = if soft { (x + y) as u8 } else { ((x / 5 * 37 + y / 5 * 91) % 200) as u8 }; [v; 3] }).collect() }
    impl World {
        fn new() -> World { World { lib: Library::default(), looks: HashMap::new() } }
        fn add(&mut self, n: u8, taken: i64, f: impl FnOnce(&mut Item)) { let mut i = item(n, taken); f(&mut i); self.lib.add(i).unwrap(); self.looks.insert([n; 32], Look::of(64, &tile(false)).unwrap()); }
        fn of(&self, k: Kind) -> Vec<(Vec<u8>, Vec<u8>, Option<u8>)> {
            let short = |ids: &[Id]| ids.iter().map(|i| i[0]).collect::<Vec<_>>();
            sets(&self.lib, k, &self.looks, &BTreeMap::new(), &Spared::of(&self.lib, [[9; 32]])).iter().map(|s| (short(&s.ids), short(&s.go), s.best.map(|b| b[0]))).collect()
        }
    }

    #[test]
    fn a_favourite_an_edited_one_one_in_an_album_and_a_shared_one_are_never_marked() {
        let mut w = World::new();
        for n in 1..=3 { w.add(n, 100 + i64::from(n), |_| ()); }
        w.add(4, 104, |i| i.favourite = true);
        w.add(5, 105, |i| i.edits = Some(Default::default()));
        w.add(6, 106, |_| ());
        w.add(9, 107, |_| ());
        w.lib.albums.insert("a".into(), Album { name: "A".into(), items: vec![[6; 32]], ..Default::default() });
        // (the favourite is the best of them)
        assert_eq!(w.of(Kind::Series), [(vec![1, 2, 3, 4, 5, 6, 9], vec![1, 2, 3], Some(4))]);
        let mut c = copies::copy(w.lib.get(&[2; 32]).unwrap(), [20; 32]);
        c.edits = Some(Default::default());
        w.lib.add(c).unwrap();
        assert_eq!(w.of(Kind::Series)[0].1, [1, 3], "nor one that an edited copy is of");
        // the same of clutter
        for i in w.lib.items.values_mut() { i.screenshot = true; }
        let ticked: Vec<u8> = w.of(Kind::Clutter).into_iter().flat_map(|s| s.1).collect();
        assert!(!ticked.is_empty() && ticked.iter().all(|n| [1, 3].contains(n)), "{ticked:?}");
    }

    #[test]
    fn an_edited_copy_and_its_original_are_no_copies_and_neither_is_marked() {
        let mut w = World::new();
        w.add(1, 100, |_| ());
        let mut c = copies::copy(w.lib.get(&[1; 32]).unwrap(), [2; 32]);
        c.edits = Some(Default::default());
        w.lib.add(c).unwrap();
        assert!(w.of(Kind::Copies).is_empty());
        assert_eq!(w.of(Kind::Edited), [(vec![1, 2], vec![], None)]);
        // in an album only where both are in it
        assert!(edited(&w.lib, |i| i[0] == 1).is_empty());
        assert_eq!(edited(&w.lib, |_| true).len(), 1);
    }

    #[test]
    fn hidden_ones_and_those_in_trash_are_in_none_of_it() {
        for hide in [true, false] {
            for k in Kind::ALL {
                let mut w = World::new();
                for n in 1..=3 {
                    w.add(n, 100 + i64::from(n), |i| match k.0 { Kind::Videos => { i.media = 1; i.bytes = LARGE; } Kind::Clutter => i.screenshot = true, Kind::Copies => i.content = "one".into(), _ => () });
                    if k.0 == Kind::Blurred { w.looks.insert([n; 32], Look::of(64, &tile(true)).unwrap()); }
                }
                if k.0 == Kind::Edited { for n in [4, 5] { let c = copies::copy(w.lib.get(&[2; 32]).unwrap(), [n; 32]); w.lib.add(c).unwrap(); } }
                let all = |w: &World| w.of(k.0).into_iter().flat_map(|s| s.0).collect::<Vec<_>>();
                let out = if k.0 == Kind::Edited { 4 } else { 2 };
                assert!(all(&w).contains(&out) && all(&w).len() >= 3, "{:?}", k.1);
                let i = w.lib.items.get_mut(&hex::encode([out; 32])).unwrap();
                if hide { i.hidden = true } else { i.trashed = Some(5) }
                assert!(!all(&w).contains(&out) && !all(&w).is_empty(), "{:?}", k.1);
            }
        }
    }

    #[test]
    fn space_is_what_no_other_photo_shows_and_what_the_kept_one_lacks_is_known() {
        let mut w = World::new();
        w.add(1, 100, |i| { i.content = "one".into(); i.bytes = 10; });
        w.add(2, 100, |i| { i.content = "one".into(); i.bytes = 10; i.place = Some(Place { lat: 1.0, lon: 2.0 }); i.caption = Some("Tea".into()); });
        w.add(3, 100, |i| { i.content = "two".into(); i.bytes = 7; });
        assert_eq!(space(&w.lib, &[[2; 32], [3; 32]].into()), 7);
        assert_eq!(space(&w.lib, &[[1; 32], [2; 32]].into()), 10);
        w.lib.albums.insert("a".into(), Album { name: "A".into(), items: vec![[2; 32]], ..Default::default() });
        let l = Lacks::of(&w.lib, &[1; 32], &[[2; 32]]);
        assert_eq!((l.place.is_some(), l.caption.as_deref(), l.albums), (true, Some("Tea"), vec!["a".to_string()]));
        assert!(Lacks::of(&w.lib, &[2; 32], &[[1; 32]]).none());
    }
}
