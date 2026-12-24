//! Whose lost piece is rebuilt next: the members take turns, each with its
//! least protected stripe first, and one tried is behind the rest of that
//! member's until all were
use crate::wire::Key;
use commonty_storage::repair::Due;
use std::collections::{BTreeMap, BTreeSet};

const MOST: usize = 8192;

// how many pieces it can still lose, and its name
type At = (u64, String);
pub type Item = (Key, At, u32);

#[derive(Default)]
pub struct Turns {
    todo: BTreeMap<Key, BTreeMap<At, u32>>,
    tried: BTreeSet<(Key, String)>,
    // whose turn was the last
    last: Option<Key>,
    // put back: before all others when the next round begins
    first: Option<(Key, At)>,
}

impl Turns {
    pub fn len(&self) -> usize {
        self.todo.values().map(BTreeMap::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.todo.is_empty()
    }

    /// `of`: how many members share the list
    pub fn add(&mut self, owner: &Key, due: Due, of: usize) {
        let tried = self.tried.contains(&(*owner, due.name.clone()));
        let mine = self.todo.get(owner).map_or(0, BTreeMap::len);
        if !tried && mine < (MOST / of.max(1)).max(1) {
            self.todo.entry(*owner).or_default().insert((due.spare, due.name), due.frames);
        }
    }

    /// The records were read to the end: who has none left to try begins again
    pub fn read_whole(&mut self) {
        let todo = &self.todo;
        self.tried.retain(|(o, _)| todo.contains_key(o));
    }

    /// The next one that takes fewer frames than `below`, u32::MAX until one
    /// was put back in this round
    pub fn next(&mut self, below: u32) -> Option<Item> {
        let first = if below == u32::MAX { self.first.take() } else { None };
        let first = first.and_then(|(o, at)| Some((o, *self.todo.get(&o)?.get(&at)?, at)));
        let (owner, frames, at) = first.or_else(|| {
            let fits = |(o, all): (&Key, &BTreeMap<At, u32>)| all.iter().find(|(_, f)| **f < below).map(|(at, f)| (*o, *f, at.clone()));
            let last = self.last;
            let after = self.todo.iter().filter(|(o, _)| Some(**o) > last).find_map(fits);
            after.or_else(|| self.todo.iter().find_map(fits))
        })?;
        if let Some(all) = self.todo.get_mut(&owner) {
            all.remove(&at);
            if all.is_empty() {
                self.todo.remove(&owner);
            }
        }
        self.tried.insert((owner, at.1.clone()));
        self.last = Some(owner);
        Some((owner, at, frames))
    }

    /// Not begun for want of time, frames or rate: the first put back in a
    /// round is the next one's first
    pub fn put_back(&mut self, (owner, at, frames): Item, first: bool) {
        self.tried.remove(&(owner, at.1.clone()));
        if first {
            self.first = Some((owner, at.clone()));
        }
        self.todo.entry(owner).or_default().insert(at, frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(of: &[(u8, u64, u32, &str)]) -> Turns {
        let mut t = Turns::default();
        for (owner, spare, frames, name) in of {
            t.add(&[*owner; 32], Due { spare: *spare, frames: *frames, name: name.to_string() }, 3);
        }
        t
    }
    fn names(t: &mut Turns, below: u32) -> Vec<String> {
        std::iter::from_fn(|| t.next(below)).map(|(_, at, _)| at.1).collect()
    }

    #[test]
    fn members_take_turns_each_with_its_least_protected_first() {
        let mut t = list(&[(1, 1, 16, "a1"), (1, 0, 16, "b0"), (1, 1, 16, "c1"), (2, 2, 16, "d2"), (3, 0, 16, "e0"), (3, 1, 16, "f1")]);
        assert_eq!(names(&mut t, u32::MAX), ["b0", "d2", "e0", "a1", "f1", "c1"]);
    }

    #[test]
    fn one_tried_waits_for_the_rest_and_one_put_back_goes_first() {
        let again = |t: &mut Turns| for name in ["a", "b"] {
            t.add(&[1; 32], Due { spare: 0, frames: 16, name: name.into() }, 1);
        };
        let mut t = Turns::default();
        again(&mut t);
        assert_eq!(t.next(99).unwrap().1 .1, "a");
        again(&mut t);
        t.read_whole();
        let b = t.next(99).unwrap();
        assert_eq!(b.1 .1, "b");
        t.put_back(b, true);
        t.add(&[2; 32], Due { spare: 0, frames: 16, name: "c".into() }, 1);
        assert_eq!(names(&mut t, u32::MAX), ["b", "c"]);
        t.read_whole();
        again(&mut t);
        assert_eq!(names(&mut t, 99), ["a", "b"]);
    }

    #[test]
    fn one_without_frames_lets_those_by_that_take_fewer() {
        let mut t = list(&[(1, 0, 50, "wide"), (1, 0, 60, "wider"), (2, 0, 16, "x"), (3, 0, 50, "too")]);
        let wide = t.next(u32::MAX).unwrap();
        t.put_back(wide, true);
        assert_eq!(names(&mut t, 50), ["x"]);
        assert_eq!(names(&mut t, u32::MAX), ["wide", "too", "wider"]);
    }

    #[test]
    fn no_member_fills_the_list() {
        let mut t = Turns::default();
        for owner in [1, 2] {
            for i in 0..9000 {
                t.add(&[owner; 32], Due { spare: 0, frames: 16, name: format!("{i:05}") }, 2);
            }
        }
        assert_eq!(t.todo.values().map(BTreeMap::len).collect::<Vec<_>>(), [4096, 4096]);
    }
}
