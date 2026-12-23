//! The highest number seen for each thing whose signed records replace one
//! another (docs/design/core-data.md, Marks). A mark only rises; two lists of
//! marks are joined by the higher of each; and a mark stays when its record
//! goes, so an old record never comes back in the empty place.
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marks<K: Ord>(BTreeMap<K, u64>);

impl<K: Ord> Default for Marks<K> {
    fn default() -> Self {
        Marks(BTreeMap::new())
    }
}

impl<K: Ord> Marks<K> {
    /// Whether record `number` of `key` is taken: above the mark, or at it
    /// when nothing newer is held. `held`: the number of the record held, and
    /// whether the one that comes says the same decision for longer. Never
    /// below the mark
    pub fn passes(&self, key: &K, number: u64, held: Option<(u64, bool)>) -> bool {
        match self.0.get(key) {
            None => true,
            Some(m) => number > *m || (number == *m && held.is_none_or(|(n, longer)| n < number || longer)),
        }
    }

    /// Whether a record held is older than one seen: after `join` it goes
    pub fn outdates(&self, key: &K, number: u64) -> bool {
        self.0.get(key).is_some_and(|m| *m > number)
    }

    pub fn raise(&mut self, key: K, number: u64) {
        let m = self.0.entry(key).or_insert(number);
        *m = (*m).max(number);
    }

    /// Another list of the same marks joined in, all of it, however long this
    /// one is already: a mark left out would let an old record pass
    pub fn join(&mut self, others: impl IntoIterator<Item = (K, u64)>) {
        for (key, number) in others {
            self.raise(key, number);
        }
    }

    /// Whether a record of `key` may be taken with `most` things remembered:
    /// a full list takes no new thing, and forgets none for one
    pub fn room(&self, key: &K, most: usize) -> bool {
        self.0.len() < most || self.0.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &u64)> {
        self.0.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Do {
        /// a record with this number comes
        Comes(u64),
        /// the thing goes (a server taken off): its record with it
        Goes,
        /// what is held and the marks are written down
        Kept,
        /// the records on the disk damaged: the marks apart are whole
        RecordsBad,
        /// a start with the disk not readable yet, and read later
        StartBlind,
        ReadLate,
        Start,
    }

    // one thing: what is held of it, its marks, and the disk
    #[derive(Clone, Default)]
    struct World {
        marks: Marks<u8>,
        held: Option<u64>,
        disk: (Option<u64>, Marks<u8>),
        blind: bool,
        // the highest number this node has acted on and written down
        known: u64,
        // the highest since the last start
        now: u64,
    }

    impl World {
        fn comes(&mut self, n: u64) {
            if self.marks.passes(&0, n, self.held.map(|h| (h, false))) {
                self.held = Some(n);
                self.marks.raise(0, n);
                self.now = self.now.max(n);
            }
        }
        // the marks first, so that what is on the disk is judged by all
        fn read(&mut self) {
            self.blind = false;
            self.marks.join(self.disk.1.clone().0);
            self.held = self.held.filter(|h| !self.marks.outdates(&0, *h));
            if let Some(n) = self.disk.0 {
                self.comes(n);
            }
        }
        fn step(&mut self, what: Do) {
            match what {
                Do::Comes(n) => self.comes(n),
                Do::Goes => self.held = None,
                Do::Kept => {
                    if self.blind {
                        self.read();
                    }
                    self.disk = (self.held, self.marks.clone());
                    self.known = self.known.max(self.now);
                }
                Do::RecordsBad => self.disk.0 = None,
                Do::ReadLate => self.read(),
                Do::Start | Do::StartBlind => {
                    (self.marks, self.held, self.now) = (Marks::default(), None, 0);
                    self.blind = true;
                    if matches!(what, Do::Start) {
                        self.read();
                    }
                }
            }
        }
    }

    // Every order of what can happen to one thing's records: none older than
    // one this node acted on is ever held again
    #[test]
    fn an_older_record_never_comes_back_in_any_order() {
        let all = [Do::Comes(1), Do::Comes(2), Do::Comes(3), Do::Goes, Do::Kept, Do::RecordsBad, Do::StartBlind, Do::ReadLate, Do::Start];
        let (depth, mut held_newest) = (6u32, 0u32);
        for n in 0..all.len().pow(depth) {
            let order: Vec<Do> = (0..depth).map(|i| all[n / all.len().pow(i) % all.len()]).collect();
            let mut w = World::default();
            for (i, what) in order.iter().enumerate() {
                let (held, disk) = (w.held, w.disk.1.clone());
                w.step(*what);
                // reading the disk takes away only what it knows a higher
                // number of
                if matches!(what, Do::ReadLate | Do::Kept) {
                    assert!(held.is_none_or(|h| disk.outdates(&0, h) || w.held >= Some(h)), "{held:?} went after {:?}", &order[..=i]);
                }
                // before the disk is read a node knows only what came since
                let least = if w.blind { w.now } else { w.known.max(w.now) };
                assert!(w.held.is_none_or(|h| h >= least), "{:?} held after {:?}", w.held, &order[..=i]);
                // and the record that is on the disk, whole and newest, is held
                if matches!(what, Do::Start) {
                    assert!(w.disk.0.is_none() || w.held == w.disk.0, "{:?}", &order[..=i]);
                    held_newest += u32::from(w.held.is_some());
                }
            }
        }
        assert!(held_newest > 10_000, "refusing everything is no answer");
    }

    #[test]
    fn the_same_number_again_is_taken_only_for_longer_or_for_nothing() {
        let mut m = Marks::default();
        m.raise("a", 2);
        m.raise("a", 1);
        let taken = [None, Some((1, false)), Some((2, true)), Some((2, false))].map(|h| [1, 2, 3].map(|n| m.passes(&"a", n, h)));
        assert_eq!(taken, [[false, true, true], [false, true, true], [false, true, true], [false, false, true]]);
    }

    // Others' things came first and filled the list; then the disk is read
    #[test]
    fn a_full_list_forgets_nothing_and_takes_nothing_new() {
        let mut m = Marks::default();
        for other in 0..4 {
            assert!(m.room(&other, 4));
            m.raise(other, 1);
        }
        assert!(!m.room(&9, 4) && m.room(&3, 4));
        m.join([(9, 7), (3, 1), (2, 5)]);
        assert_eq!(m.len(), 5);
        assert!(!m.passes(&9, 6, None) && !m.passes(&2, 4, None), "what the disk knew is known");
        assert!((0..4).all(|k| !m.passes(&k, 0, None)));
        assert!(!m.room(&10, 4) && m.room(&9, 4));
    }
}
