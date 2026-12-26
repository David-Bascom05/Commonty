//! The long lists of a catalog, held once and shared: a copy of one is a
//! pointer, and a change to one that is shared copies the small piece it is in
//! and the way to it, never the whole. So a read goes on over the list as it
//! was while a save changes it, and the device's memory holds the list once
//! (docs/design/layers.md, The gate; app/device/tests/memory.rs).
use commonty_storage_core::index::{compare_version, contains_id, listing, merge_ids, sort_ids, Index, Version, VersionId};
use commonty_storage_core::order::Hash;
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::Arc;

// the most in one piece: what one change copies
const FULL: usize = 128;

/// What a `Map` finds its entries by: its digits (four bits each), well spread,
/// and different for different keys
pub trait Key: Copy + Ord {
    fn digit(&self, at: usize) -> usize;
}

// from the first on: a map of hashes is in their order
impl Key for Hash {
    fn digit(&self, at: usize) -> usize {
        (self[at / 2] >> if at % 2 == 0 { 4 } else { 0 }) as usize & 15
    }
}

// the counter's last digits first: those of one device's versions differ most
impl Key for VersionId {
    fn digit(&self, at: usize) -> usize {
        (if at < 16 { self.seq >> (4 * at) } else { self.device >> (4 * (at - 16)) }) as usize & 15
    }
}

/// How a `Map` holds a value: as it is, or (`Arc`) one that may be long, which
/// is then not copied with the piece it is in
pub trait Hold<V>: Clone {
    fn hold(v: V) -> Self;
    fn held(&self) -> &V;
    fn held_mut(&mut self) -> &mut V;
    fn unheld(self) -> V;
}

#[derive(Clone, Debug)]
pub struct Plain<V>(V);

impl<V: Clone> Hold<V> for Plain<V> {
    fn hold(v: V) -> Self {
        Plain(v)
    }
    fn held(&self) -> &V {
        &self.0
    }
    fn held_mut(&mut self) -> &mut V {
        &mut self.0
    }
    fn unheld(self) -> V {
        self.0
    }
}

impl<V: Clone> Hold<V> for Arc<V> {
    fn hold(v: V) -> Self {
        Arc::new(v)
    }
    fn held(&self) -> &V {
        self
    }
    fn held_mut(&mut self) -> &mut V {
        Arc::make_mut(self)
    }
    fn unheld(self) -> V {
        Arc::unwrap_or_clone(self)
    }
}

// a tree by the key's digits: its leaves are sorted
enum Node<K, H> {
    Leaf(Arc<Vec<(K, H)>>),
    Fork(Arc<[Node<K, H>; 16]>),
}

impl<K, H> Clone for Node<K, H> {
    fn clone(&self) -> Self {
        match self {
            Node::Leaf(l) => Node::Leaf(l.clone()),
            Node::Fork(f) => Node::Fork(f.clone()),
        }
    }
}

// the piece to change, copied if it is shared, with room for `more` and little else
fn own<T: Clone>(piece: &mut Arc<Vec<T>>, more: usize) -> &mut Vec<T> {
    if Arc::get_mut(piece).is_none() {
        let mut copy = Vec::with_capacity(piece.len() + more);
        copy.extend_from_slice(piece);
        *piece = Arc::new(copy);
    }
    let own = Arc::make_mut(piece);
    if own.capacity() - own.len() < more {
        own.reserve_exact(more.max(own.len() / 8));
    }
    own
}

impl<K: Key, H: Clone> Node<K, H> {
    fn put(&mut self, depth: usize, k: K, h: H) -> Option<H> {
        if let Node::Leaf(l) = self {
            match l.binary_search_by(|e| e.0.cmp(&k)) {
                Ok(i) => return Some(std::mem::replace(&mut own(l, 0)[i].1, h)),
                Err(i) if l.len() < FULL => {
                    own(l, 1).insert(i, (k, h));
                    return None;
                }
                Err(_) => {
                    let mut parts: [Vec<(K, H)>; 16] = Default::default();
                    for e in l.iter() {
                        parts[e.0.digit(depth)].push(e.clone());
                    }
                    *self = Node::Fork(Arc::new(parts.map(|mut p| {
                        p.shrink_to_fit();
                        Node::Leaf(Arc::new(p))
                    })));
                }
            }
        }
        match self {
            Node::Fork(f) => Arc::make_mut(f)[k.digit(depth)].put(depth + 1, k, h),
            Node::Leaf(_) => None,
        }
    }
}

/// A map of `K`, in the order of its keys' digits (for `Hash`, their order)
pub struct Map<K, V, H = Plain<V>> {
    root: Node<K, H>,
    len: usize,
    of: std::marker::PhantomData<V>,
}

impl<K, V, H> Clone for Map<K, V, H> {
    fn clone(&self) -> Self {
        Map { root: self.root.clone(), len: self.len, of: self.of }
    }
}

impl<K, V, H> Default for Map<K, V, H> {
    fn default() -> Self {
        Map { root: Node::Leaf(Arc::default()), len: 0, of: std::marker::PhantomData }
    }
}

impl<K: Key, V, H: Hold<V>> Map<K, V, H> {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, k: &K) -> Option<&V> {
        let (mut node, mut depth) = (&self.root, 0);
        loop {
            match node {
                Node::Fork(f) => (node, depth) = (&f[k.digit(depth)], depth + 1),
                Node::Leaf(l) => return l.binary_search_by(|e| e.0.cmp(k)).ok().map(|i| l[i].1.held()),
            }
        }
    }

    pub fn contains_key(&self, k: &K) -> bool {
        self.get(k).is_some()
    }

    pub fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        // one that is not there copies nothing
        self.get(k)?;
        let (mut node, mut depth) = (&mut self.root, 0);
        loop {
            match node {
                Node::Fork(f) => (node, depth) = (&mut Arc::make_mut(f)[k.digit(depth)], depth + 1),
                Node::Leaf(l) => {
                    let i = l.binary_search_by(|e| e.0.cmp(k)).ok()?;
                    return Some(own(l, 0)[i].1.held_mut());
                }
            }
        }
    }

    pub fn insert(&mut self, k: K, v: V) -> Option<V> {
        let was = self.root.put(0, k, H::hold(v));
        self.len += was.is_none() as usize;
        was.map(H::unheld)
    }

    pub fn remove(&mut self, k: &K) -> Option<V> {
        self.get(k)?;
        let (mut node, mut depth) = (&mut self.root, 0);
        loop {
            match node {
                Node::Fork(f) => (node, depth) = (&mut Arc::make_mut(f)[k.digit(depth)], depth + 1),
                Node::Leaf(l) => {
                    let i = l.binary_search_by(|e| e.0.cmp(k)).ok()?;
                    self.len -= 1;
                    return Some(own(l, 0).remove(i).1.unheld());
                }
            }
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let gone: Vec<K> = self.iter().filter(|(k, v)| !keep(k, v)).map(|(k, _)| *k).collect();
        for k in gone {
            self.remove(&k);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn iter(&self) -> Iter<'_, K, V, H> {
        Iter { nodes: vec![std::slice::from_ref(&self.root).iter()], leaf: [].iter(), left: self.len, of: std::marker::PhantomData }
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }

    /// `change` made to every value `which` takes: the others are not copied.
    /// How many
    pub fn change(&mut self, which: impl Fn(&V) -> bool, mut change: impl FnMut(&mut V)) -> usize {
        let those: Vec<K> = self.iter().filter(|(_, v)| which(v)).map(|(k, _)| *k).collect();
        for k in &those {
            if let Some(v) = self.get_mut(k) {
                change(v);
            }
        }
        those.len()
    }
}

pub struct Iter<'a, K, V, H> {
    nodes: Vec<std::slice::Iter<'a, Node<K, H>>>,
    leaf: std::slice::Iter<'a, (K, H)>,
    left: usize,
    of: std::marker::PhantomData<&'a V>,
}

impl<'a, K, V: 'a, H: Hold<V>> Iterator for Iter<'a, K, V, H> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, h)) = self.leaf.next() {
                self.left -= 1;
                return Some((k, h.held()));
            }
            match self.nodes.last_mut()?.next() {
                Some(Node::Leaf(l)) => self.leaf = l.iter(),
                Some(Node::Fork(f)) => self.nodes.push(f.iter()),
                None => drop(self.nodes.pop()),
            }
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl<'a, K: Key, V, H: Hold<V>> IntoIterator for &'a Map<K, V, H> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V, H>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<K: Key, V, H: Hold<V>> Extend<(K, V)> for Map<K, V, H> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, more: I) {
        for (k, v) in more {
            self.insert(k, v);
        }
    }
}

impl<K: Key, V, H: Hold<V>> FromIterator<(K, V)> for Map<K, V, H> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(all: I) -> Self {
        let mut map = Self::default();
        map.extend(all);
        map
    }
}

impl<K: Key, V, H: Hold<V>> std::ops::Index<&K> for Map<K, V, H> {
    type Output = V;
    fn index(&self, k: &K) -> &V {
        self.get(k).expect("no such key")
    }
}

impl<K: Key, V: PartialEq, H: Hold<V>> PartialEq for Map<K, V, H> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl<K: Key + std::fmt::Debug, V: std::fmt::Debug, H: Hold<V>> std::fmt::Debug for Map<K, V, H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

/// Every version seen, in the core's order, each once; and which of them
/// another was made from
#[derive(Clone, Debug, Default)]
pub struct Versions {
    pieces: Arc<Vec<Arc<Vec<Version>>>>,
    len: usize,
    replaced: Map<VersionId, ()>,
}

type AllVersions<'a> = std::iter::FlatMap<std::slice::Iter<'a, Arc<Vec<Version>>>, std::slice::Iter<'a, Version>, fn(&'a Arc<Vec<Version>>) -> std::slice::Iter<'a, Version>>;

impl Versions {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> AllVersions<'_> {
        self.pieces.iter().flat_map(|p| p.iter())
    }

    /// Whether another version was made from this one
    pub fn is_replaced(&self, id: &VersionId) -> bool {
        self.replaced.contains_key(id)
    }

    // the first that is not before: its piece, and its place there
    fn at(&self, before: impl Fn(&Version) -> bool) -> (usize, usize) {
        let piece = self.pieces.partition_point(|p| p.last().is_some_and(&before));
        (piece, self.pieces.get(piece).map_or(0, |p| p.partition_point(before)))
    }

    fn has(&self, v: &Version) -> bool {
        let (piece, at) = self.at(|x| compare_version(x, v) == Ordering::Less);
        self.pieces.get(piece).and_then(|p| p.get(at)) == Some(v)
    }

    /// Every version at exactly `path`, oldest id first
    pub fn of_path(&self, path: &[u8]) -> Vec<&Version> {
        let (piece, at) = self.at(|v| v.path.as_slice() < path);
        let rest = self.pieces[piece..].iter().flat_map(|p| p.iter()).skip(at);
        rest.take_while(|v| v.path == path).collect()
    }

    /// Whether it was not there. The core's insert: the same order, with
    /// nothing copied but the piece it comes into
    pub fn insert(&mut self, v: Version) -> bool {
        let (piece, at) = self.at(|x| compare_version(x, &v) == Ordering::Less);
        if self.pieces.get(piece).and_then(|p| p.get(at)).is_some_and(|x| *x == v) {
            return false;
        }
        if let Some(p) = v.parent.filter(|p| !self.is_replaced(p)) {
            self.replaced.insert(p, ());
        }
        self.len += 1;
        let pieces = Arc::make_mut(&mut self.pieces);
        // after all others: on the last piece, or in a new one
        if piece == pieces.len() {
            match pieces.last_mut().filter(|p| p.len() < FULL) {
                Some(p) => own(p, 1).push(v),
                None => pieces.push(Arc::new(vec![v])),
            }
            return true;
        }
        if pieces[piece].len() < FULL {
            own(&mut pieces[piece], 1).insert(at, v);
            return true;
        }
        let (first, second) = pieces[piece].split_at(FULL / 2);
        let (mut first, mut second) = (Arc::new(first.to_vec()), Arc::new(second.to_vec()));
        if at <= FULL / 2 {
            own(&mut first, 1).insert(at, v);
        } else {
            own(&mut second, 1).insert(at - FULL / 2, v);
        }
        pieces.splice(piece..=piece, [first, second]);
        true
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Version) -> bool) {
        *self = self.iter().filter(|v| keep(v)).cloned().collect();
    }
}

impl FromIterator<Version> for Versions {
    fn from_iter<I: IntoIterator<Item = Version>>(all: I) -> Self {
        let mut versions = Self::default();
        for v in all {
            versions.insert(v);
        }
        versions
    }
}

impl<'a> IntoIterator for &'a Versions {
    type Item = &'a Version;
    type IntoIter = AllVersions<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl PartialEq for Versions {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

/// The core's `Index`, in pieces
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Files {
    pub versions: Versions,
    pub forgotten: Arc<Vec<VersionId>>,
}

impl Files {
    /// The core's `merge`: both hold every version and every one let go, and
    /// what this one had already is not touched
    pub fn merge(&mut self, other: &Files) {
        if self.versions.is_empty() {
            self.versions = other.versions.clone();
        } else {
            for v in &other.versions {
                if !self.versions.has(v) {
                    self.versions.insert(v.clone());
                }
            }
        }
        if !other.forgotten.iter().all(|id| contains_id(&self.forgotten, id)) {
            self.forgotten = Arc::new(merge_ids(&self.forgotten, &other.forgotten));
        }
    }

    /// The core's `forget`
    pub fn forget(&mut self, ids: &[VersionId]) {
        self.forgotten = Arc::new(merge_ids(&self.forgotten, &sort_ids(ids)));
    }

    /// The core's `listing`, as if the versions in `without` were not there:
    /// each file's version, and whether it is a conflict copy. The core is
    /// asked for some paths at a time, of the versions nothing replaced: those
    /// are all it lists, and what it lists of a path hangs on no other path
    pub fn listing(&self, without: &BTreeSet<VersionId>) -> Vec<(&Version, bool)> {
        let known;
        let replaced = if without.is_empty() {
            &self.versions.replaced
        } else {
            known = self.versions.iter().filter(|v| !without.contains(&v.id)).filter_map(|v| v.parent).map(|p| (p, ())).collect();
            &known
        };
        self.listing_under(&[], |v| !without.contains(&v.id) && !replaced.contains_key(&v.id))
    }

    /// The same of the paths that start with `prefix`, and the versions
    /// `live` takes: nothing else is looked at
    pub fn listing_under(&self, prefix: &[u8], live: impl Fn(&Version) -> bool) -> Vec<(&Version, bool)> {
        let mut out = Vec::new();
        let mut some: Vec<&Version> = Vec::new();
        let (piece, at) = self.versions.at(|v| v.path.as_slice() < prefix);
        for v in self.versions.pieces[piece..].iter().flat_map(|p| p.iter()).skip(at).take_while(|v| v.path.starts_with(prefix)) {
            #[cfg(test)]
            LOOKED_AT.set(LOOKED_AT.get() + 1);
            if v.deleted || !live(v) || contains_id(&self.forgotten, &v.id) {
                continue;
            }
            if some.len() >= FULL && some.last().is_some_and(|l| l.path != v.path) {
                list(&mut some, &mut out);
            }
            some.push(v);
        }
        list(&mut some, &mut out);
        out
    }
}

// how many versions a listing looked at, and copied, for the tests that count
#[cfg(test)]
thread_local! {
    pub(crate) static LOOKED_AT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// A path with one version left has one answer, that version: only where two
// stand at one path is the core asked, for which it takes a copy of each
fn list<'a>(some: &mut Vec<&'a Version>, out: &mut Vec<(&'a Version, bool)>) {
    for one in some.chunk_by(|a, b| a.path == b.path) {
        if let [v] = one {
            out.push((v, false));
            continue;
        }
        #[cfg(test)]
        COPIED.set(COPIED.get() + one.len());
        let idx = Index { versions: one.iter().copied().cloned().collect(), forgotten: Vec::new() };
        out.extend(listing(&idx).iter().map(|e| (one[e.at as usize], e.conflict)));
    }
    some.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage_core::index::{canonical, forget, insert, merge};
    use std::collections::BTreeMap;

    fn dice(seed: u64) -> impl FnMut(u64) -> u64 {
        let mut x = seed;
        move |n| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 33) % n
        }
    }

    // what the standard library's map holds after the same changes, copies
    // taken between them as they were, in the same order
    fn as_the_standard_one<H: Hold<u64>>() {
        let mut next = dice(7);
        let (mut map, mut plain) = (Map::<Hash, u64, H>::default(), BTreeMap::new());
        let mut copies = Vec::new();
        let same = |map: &Map<Hash, u64, H>, plain: &BTreeMap<Hash, u64>| {
            assert_eq!(map.len(), plain.len());
            assert!(map.iter().eq(plain.iter()) && map.iter().len_hint() == plain.len());
        };
        for step in 0..30_000u64 {
            // some keys alike up to their last digit
            let mut k: Hash = *blake3::hash(&next(4000).to_le_bytes()).as_bytes();
            if next(4) == 0 {
                k = [9; 32];
                k[31] = next(200) as u8;
            }
            match next(if step < 20_000 { 8 } else { 12 }) {
                0..=3 => assert_eq!(map.insert(k, step), plain.insert(k, step)),
                4 => {
                    let (a, b) = (map.get_mut(&k), plain.get_mut(&k));
                    assert_eq!(a, b);
                    for v in [a, b].into_iter().flatten() {
                        *v += 1;
                    }
                }
                5 | 6 => assert_eq!(map.get(&k), plain.get(&k)),
                7 if step % 50 == 0 => copies.push((map.clone(), plain.clone())),
                7 => assert_eq!(map.contains_key(&k), plain.contains_key(&k)),
                _ => assert_eq!(map.remove(&k), plain.remove(&k)),
            }
            if step % 5000 == 0 {
                map.change(|v| v % 3 == 0, |v| *v += 1);
                plain.values_mut().filter(|v| **v % 3 == 0).for_each(|v| *v += 1);
                map.retain(|_, v| v % 7 != 0);
                plain.retain(|_, v| *v % 7 != 0);
                same(&map, &plain);
            }
        }
        same(&map, &plain);
        assert!(copies.len() > 5);
        copies.iter().for_each(|(map, plain)| same(map, plain));
    }

    impl<'a, K, V: 'a, H: Hold<V>> Iter<'a, K, V, H> {
        fn len_hint(&self) -> usize {
            self.size_hint().0
        }
    }

    #[test]
    fn a_map_is_the_standard_one() {
        as_the_standard_one::<Plain<u64>>();
        as_the_standard_one::<Arc<u64>>();
    }

    // The core's own functions over the core's own list are what this must
    // give: insert, merge, forget and listing, with some versions unread too
    #[test]
    fn the_files_are_the_cores_index() {
        for seed in 0..30 {
            let mut next = dice(seed);
            let mut both: Vec<(Files, Index)> = vec![Default::default(), Default::default()];
            let paths = 1 + next(300);
            let mut seq = 0;
            for _ in 0..1500 {
                let (files, index) = &mut both[next(2) as usize];
                let of = |i: u64| index.versions.get(i as usize).map(|v| v.id);
                let parent = of(next(400)).filter(|_| next(3) > 0);
                match next(40) {
                    0 => {
                        let ids: Vec<VersionId> = (0..3).filter_map(|_| of(next(1500))).collect();
                        files.forget(&ids);
                        *index = forget(index, &ids);
                    }
                    _ => {
                        seq += next(2);
                        let v = Version { id: VersionId { device: next(3), seq }, path: format!("p/{}", next(paths)).into_bytes(), parent, content: [next(5) as u8; 32], size: 1, time: next(20), deleted: next(6) == 0 };
                        let had = index.versions.contains(&v);
                        assert_eq!(files.versions.insert(v.clone()), !had);
                        *index = insert(index, &v);
                    }
                }
            }
            let (theirs, whole) = both.pop().unwrap();
            let (mut files, index) = both.pop().unwrap();
            let before = files.clone();
            files.merge(&theirs);
            assert!(before.versions.iter().eq(&index.versions), "a copy stays as it was");
            let index = merge(&index, &whole);
            assert!(canonical(&index) && files.versions.iter().eq(&index.versions) && *files.forgotten == index.forgotten);
            assert_eq!(files.versions.len(), index.versions.len());
            let mut first = Files::default();
            first.merge(&files);
            assert_eq!(first, files);
            for v in &index.versions {
                assert_eq!(files.versions.is_replaced(&v.id), index.versions.iter().any(|x| x.parent == Some(v.id)));
                let there: Vec<&Version> = index.versions.iter().filter(|x| x.path == v.path).collect();
                assert_eq!(files.versions.of_path(&v.path), there);
            }
            assert!(files.versions.of_path(b"p").is_empty() && files.versions.of_path(b"q").is_empty());
            for unread in [0, 60] {
                let without: BTreeSet<VersionId> = (0..unread).filter_map(|_| index.versions.get(next(1500) as usize).map(|v| v.id)).collect();
                let mut seen = index.clone();
                seen.versions.retain(|v| !without.contains(&v.id));
                let core: Vec<(&Version, bool)> = listing(&seen).iter().map(|e| (&seen.versions[e.at as usize], e.conflict)).collect();
                assert_eq!(files.listing(&without), core);
            }
        }
    }

    // A listing copies only the versions that share a path with another
    #[test]
    fn a_listing_copies_only_where_two_stand_at_one_path() {
        let version = |device: u64, i: u64| Version { id: VersionId { device, seq: i }, path: format!("{i:06}").into_bytes(), parent: None, content: [device as u8; 32], size: 0, time: 0, deleted: false };
        let mut files = Files::default();
        for i in 0..10_000 {
            files.versions.insert(version(1, i));
        }
        files.versions.insert(version(2, 777));
        COPIED.set(0);
        let listed = files.listing(&BTreeSet::new());
        assert_eq!((listed.len(), listed.iter().filter(|(_, conflict)| *conflict).count()), (10_001, 1));
        assert_eq!(COPIED.get(), 2);
    }

    // A change beside a copy leaves all but the pieces on its way shared
    #[test]
    fn a_change_copies_one_piece() {
        let id = |i: u64| *blake3::hash(&i.to_le_bytes()).as_bytes();
        let mut map: Map<Hash, u64> = (0..100_000).map(|i| (id(i), i)).collect();
        fn leaves(n: &Node<Hash, Plain<u64>>, out: &mut Vec<*const (Hash, Plain<u64>)>) {
            match n {
                Node::Leaf(l) => out.push(l.as_ptr()),
                Node::Fork(f) => f.iter().for_each(|n| leaves(n, out)),
            }
        }
        let copy = map.clone();
        map.insert(id(100_000), 0);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        leaves(&map.root, &mut a);
        leaves(&copy.root, &mut b);
        assert_eq!(a.iter().zip(&b).filter(|(a, b)| a != b).count(), 1);
        let version = |i: u64| Version { id: VersionId { device: 1, seq: i }, path: format!("{i:06}").into_bytes(), parent: None, content: [0; 32], size: 0, time: 0, deleted: false };
        let mut versions: Versions = (0..10_000).map(|i| version(2 * i)).collect();
        let copy = versions.clone();
        assert!(versions.insert(version(777)));
        let shared = versions.pieces.iter().filter(|p| copy.pieces.iter().any(|q| Arc::ptr_eq(p, q))).count();
        assert_eq!(shared, copy.pieces.len() - 1);
        assert!(versions.pieces.iter().all(|p| p.len() <= FULL));
    }
}
