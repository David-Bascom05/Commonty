//! What the timeline shows as one (docs/design/photos-similar.md, Closed
//! series): shots of one moment, and an edited copy with its original. It is
//! a way of showing, and changes no photo.
use crate::copies::original_of;
use crate::library::{Item, Library};
use crate::similar::{self, Id, Seen};
use std::collections::{BTreeMap, HashMap};

/// The groups, each by the one on top of it: that one shows for all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Closed { of: HashMap<Id, Vec<Id>>, under: HashMap<Id, Id> }

impl Closed {
    fn new(groups: impl IntoIterator<Item = (Id, Vec<Id>)>) -> Closed {
        let of: HashMap<Id, Vec<Id>> = groups.into_iter().filter(|(top, ids)| ids.len() > 1 && ids.contains(top)).collect();
        let under = of.iter().flat_map(|(top, ids)| ids.iter().filter(move |i| *i != top).map(move |i| (*i, *top))).collect();
        Closed { of, under }
    }
    pub fn is_empty(&self) -> bool { self.of.is_empty() }
    /// Those a photo on top shows for, itself among them, in the order taken.
    pub fn of(&self, top: &Id) -> Option<&[Id]> { self.of.get(top).map(Vec::as_slice) }
    pub fn tops(&self) -> impl Iterator<Item = &Id> { self.of.keys() }
    /// The one on top of a photo that is under another.
    pub fn over(&self, id: &Id) -> Option<&Id> { self.under.get(id) }

    /// Without those that may not be named here any more. Where one on top
    /// goes, its others stand by themselves until it is worked out again.
    pub fn only(&self, may: impl Fn(&Id) -> bool) -> Closed {
        Closed::new(self.of.iter().map(|(top, ids)| (*top, ids.iter().filter(|i| may(i)).copied().collect())))
    }

    /// As a device keeps it: the one on top, how many, and each.
    pub fn bytes(&self) -> Vec<u8> {
        self.of.iter().flat_map(|(top, ids)| top.iter().copied().chain((ids.len() as u32).to_le_bytes()).chain(ids.iter().flatten().copied()).collect::<Vec<_>>()).collect()
    }
    /// None for bytes that are not such a record: it is made again.
    pub fn read(mut b: &[u8]) -> Option<Closed> {
        let mut groups = Vec::new();
        while !b.is_empty() {
            let (top, rest) = b.split_at_checked(32)?;
            let (n, rest) = rest.split_at_checked(4)?;
            let n = usize::try_from(u32::from_le_bytes(n.try_into().ok()?)).ok()?;
            let (ids, rest) = rest.split_at_checked(n.checked_mul(32)?)?;
            groups.push((top.try_into().ok()?, ids.chunks_exact(32).filter_map(|i| i.try_into().ok()).collect()));
            b = rest;
        }
        Some(Closed::new(groups))
    }
}

/// What shows as one. Of series only those that are sure; of one that is not,
/// what the person put together.
pub fn closed(lib: &Library, seen: &impl Seen) -> Closed {
    let item = |id: &Id| lib.get(id);
    let mut groups: Vec<Vec<Id>> = similar::series(lib, seen).into_iter().map(|s| {
        if s.sure { return s.ids; }
        let put: Vec<(Id, Id)> = s.ids.iter().filter_map(|i| Some((*i, similar::beside(lib, item(i)?)?))).collect();
        s.ids.into_iter().filter(|i| put.iter().any(|(a, b)| a == i || b == i)).collect()
    }).collect();
    let mut at: BTreeMap<Id, usize> = groups.iter().enumerate().flat_map(|(n, g)| g.iter().map(move |i| (*i, n))).collect();
    for (i, original) in similar::plain(lib).filter_map(|i| similar::copy(lib, i).map(|o| (i, o))) {
        let n = *at.entry(original).or_insert_with(|| { groups.push(vec![original]); groups.len() - 1 });
        groups[n].push(i.id);
    }
    Closed::new(groups.into_iter().filter_map(|ids| {
        // (archived ones are not in the timeline)
        let mut of: Vec<&Item> = ids.iter().filter_map(item).filter(|i| !i.archived()).collect();
        of.sort_by_key(|i| (i.taken, i.id));
        // the edited copy is over its original, unless that was put on top
        let copied: Vec<Id> = of.iter().filter_map(|i| similar::copy(lib, i)).collect();
        let may: Vec<&Item> = of.iter().copied().filter(|i| i.stands().top.is_some() || !copied.contains(&i.id)).collect();
        let loved = |i: &Item| i.favourite || original_of(i).and_then(|o| lib.get(&o)).is_some_and(|o| o.favourite);
        Some((similar::best_of(&may, seen, loved)?, of.iter().map(|i| i.id).collect()))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copies;
    use crate::facts::Stands;
    use crate::library::item;
    use crate::similar::Look;

    // three of one moment, or as many as are asked for; `far` gives one that
    // is only somewhat like them
    struct World { lib: Library, looks: HashMap<Id, Look> }
    fn tile(k: u32, bent: u32) -> Vec<u8> {
        (0..64 * 64).flat_map(|i: u32| { let (x, y) = (i % 64, i / 64); let v = ((x / 5 * 37 + y / 5 * 91 + k * 53) % 200) as u8; let v = if x < bent { 200 - v } else { v }; [v; 3] }).collect()
    }
    fn world(n: u8) -> World {
        let mut w = World { lib: Library::default(), looks: HashMap::new() };
        for i in 1..=n { w.add(i, 100 + i64::from(i), 1, 0); }
        w
    }
    impl World {
        fn add(&mut self, n: u8, taken: i64, k: u32, bent: u32) { self.looks.insert([n; 32], Look::of(64, &tile(k, bent)).unwrap()); self.lib.add(item(n, taken)).unwrap(); }
        fn item(&mut self, n: u8) -> &mut Item { self.lib.items.get_mut(&hex::encode([n; 32])).unwrap() }
        fn stand(&mut self, n: u8, s: Stands) { self.item(n).set_stands(&s); }
        fn copy(&mut self, of: u8, n: u8) { let mut c = copies::copy(self.item(of), [n; 32]); c.edits = Some(Default::default()); self.lib.add(c).unwrap(); }
        fn is(&self) -> Vec<(u8, Vec<u8>)> { let mut all: Vec<_> = closed(&self.lib, &self.looks).of.iter().map(|(t, ids)| (t[0], ids.iter().map(|i| i[0]).collect())).collect(); all.sort(); all }
    }

    #[test]
    fn a_sure_series_shows_as_one_and_reads_back_as_it_was_kept() {
        let mut w = world(3);
        w.add(9, 5_000, 1, 0);
        assert_eq!(w.is(), [(1, vec![1, 2, 3])]);
        let c = closed(&w.lib, &w.looks);
        assert_eq!((c.of(&[1; 32]).unwrap().len(), c.over(&[2; 32]), c.over(&[1; 32]), c.over(&[9; 32])), (3, Some(&[1; 32]), None, None));
        let b = c.bytes();
        assert_eq!(Closed::read(&b), Some(c.clone()));
        assert_eq!(c.only(|i| i[0] != 2), Closed::new([([1; 32], vec![[1; 32], [3; 32]])]));
        assert!(c.only(|i| i[0] != 1).is_empty(), "the one on top went");
        for cut in [1, 31, 33, 40, b.len() - 1] { assert_eq!(Closed::read(&b[..cut]), None); }
        assert_eq!(Closed::read(&[255; 36]), None, "more than there is");
    }

    #[test]
    fn one_that_is_not_sure_stays_open_but_for_what_the_person_put_together() {
        let mut w = world(2);
        let bent = (1..64).find(|b| { let s = crate::similar::close(&Look::of(64, &tile(1, 0)).unwrap(), &Look::of(64, &tile(1, *b)).unwrap()); (0.71..0.79).contains(&s) }).unwrap();
        w.add(3, 104, 1, bent);
        assert!(!similar::series(&w.lib, &w.looks)[0].sure);
        assert!(w.is().is_empty());
        w.stand(2, Stands { beside: Some([1; 32]), ..Default::default() });
        assert_eq!(w.is(), [(1, vec![1, 2])]);
    }

    #[test]
    fn an_edited_copy_is_on_top_of_its_original_wherever_that_stands() {
        // by itself, without a look of either
        let mut w = world(1);
        w.copy(1, 7);
        w.looks.clear();
        assert_eq!(w.is(), [(7, vec![1, 7])]);
        // in a series, and with a favourite original: still the copy
        let mut w = world(3);
        w.copy(2, 7);
        assert_eq!(w.is(), [(7, vec![1, 2, 7, 3])]);
        w.item(2).favourite = true;
        assert_eq!(w.is()[0].0, 7);
        // another favourite goes before an edited one
        w.item(2).favourite = false;
        w.item(3).favourite = true;
        assert_eq!(w.is()[0].0, 3);
        // and the person's choice before all, the original too
        w.stand(2, Stands { top: Some(5), ..Default::default() });
        assert_eq!(w.is()[0].0, 2);
        // the original taken out of the series: its copy goes with it
        w.stand(2, Stands { apart: true, ..Default::default() });
        assert_eq!(w.is(), [(3, vec![1, 3]), (7, vec![2, 7])]);
        // and the copy taken out stands alone
        w.stand(7, Stands { apart: true, ..Default::default() });
        assert_eq!(w.is(), [(3, vec![1, 3])]);
    }

    #[test]
    fn a_hidden_one_and_one_in_trash_are_under_nothing_and_over_nothing() {
        for what in 0..3 {
            let mut w = world(3);
            w.copy(1, 7);
            let i = w.item(7);
            match what { 0 => i.hidden = true, 1 => i.trashed = Some(5), _ => i.set_facts(&crate::facts::Facts { archived: true, ..i.facts() }) }
            assert_eq!(w.is(), [(1, vec![1, 2, 3])]);
        }
    }

    #[test]
    fn two_put_beside_each_other_on_two_devices_lose_neither() {
        let mut w = world(0);
        w.add(1, 100, 1, 0);
        w.add(2, 9_000, 4, 0);
        w.stand(1, Stands { beside: Some([2; 32]), ..Default::default() });
        w.stand(2, Stands { beside: Some([1; 32]), ..Default::default() });
        assert!(w.is().iter().all(|g| g.1 == [1, 2]));
    }
}
