//! The queue and what it may open (music.md, Playing while locked; Threats
//! T19). A queue is built from the unlocked library, which holds the
//! space's key; what it keeps is only each queued track's own file
//! handles. So a player that holds a queue, locked or not, can open
//! those files and nothing else: there is no way from a `LockedQueue` back
//! to the library.
use crate::source::RangeSource;
use crate::Error;
use commonty_music_core::entry::{Track, TrackRef};
use serde::{Deserialize, Serialize};
use std::io;
use std::sync::Arc;

/// One stored file (an original or a small copy), able to open itself:
/// the store's handle holding that file's own key, never the space's.
pub trait FileHandle: Send + Sync {
    /// `NotConnected`, here and at a read of what it opened: the network is
    /// away. The player waits for it and goes on where it was.
    fn open(&self) -> io::Result<Arc<dyn RangeSource>>;
    /// Commonty locks: whether this goes on opening without it. A file kept
    /// whole here with its own key does, and a public one of the web; what
    /// is read through storage, or with a password of the person's, does not.
    fn plays_on(&self) -> bool {
        false
    }
    /// What the app knows of it, kept with the song and gone with it: in the
    /// queue, and with the word that it was listened to.
    fn of(&self) -> Of {
        Of::default()
    }
}

/// What whoever made a queue's song knows of it; the player only carries it.
#[derive(Clone, Default)]
pub struct Of(pub Option<Arc<dyn std::any::Any + Send + Sync>>);

impl Of {
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.0.clone()?.downcast().ok()
    }
}

impl std::fmt::Debug for Of {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "Of(..)" } else { "Of" })
    }
}

/// A queued track: its entry and its files.
pub struct Item {
    pub track_ref: TrackRef,
    pub track: Track,
    pub original: Arc<dyn FileHandle>,
    pub small: Option<Arc<dyn FileHandle>>,
}

impl Item {
    pub(crate) fn plays_on(&self) -> bool {
        self.original.plays_on() && self.small.as_ref().is_none_or(|s| s.plays_on())
    }
}

/// The open library (the store with the space's key): the only maker of
/// queue items. Locked, the app has none.
pub trait Library {
    fn item(&self, r: &TrackRef) -> Result<Item, Error>;
}

/// The current queue's tracks and their file handles, and nothing more.
/// Dropping it drops the handles, and with them the file keys.
pub struct LockedQueue {
    items: Vec<Queued>,
}

#[derive(Clone)]
struct Queued {
    item: Arc<Item>,
    /// put in by the person after the queue was made: not of the list it plays from
    by_hand: bool,
}

impl LockedQueue {
    /// Make a queue from the open library. Fails as a whole if any track
    /// cannot be had.
    pub fn build(library: &dyn Library, refs: &[TrackRef]) -> Result<LockedQueue, Error> {
        let items = refs.iter().map(|r| library.item(r).map(|i| Queued { item: Arc::new(i), by_hand: false })).collect::<Result<Vec<_>, _>>()?;
        Ok(LockedQueue { items })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn refs(&self) -> Vec<TrackRef> {
        self.items.iter().map(|i| i.item.track_ref.clone()).collect()
    }

    /// Where a track sits in the queue, if it is there.
    pub fn index_of(&self, r: &TrackRef) -> Option<usize> {
        self.items.iter().position(|i| &i.item.track_ref == r)
    }

    pub(crate) fn known(&self) -> Vec<(TrackRef, Of)> {
        self.items.iter().map(|q| (q.item.track_ref.clone(), q.item.original.of())).filter(|(_, of)| of.0.is_some()).collect()
    }

    pub(crate) fn copy(&self) -> LockedQueue {
        LockedQueue { items: self.items.clone() }
    }

    pub(crate) fn plays_on(&self) -> bool {
        self.items.iter().all(|q| q.item.plays_on())
    }

    /// The same queue for a lock: what plays on as it is, any other song as
    /// `library` has it. None if one can not.
    pub(crate) fn locked(&self, library: &dyn Library) -> Option<LockedQueue> {
        let one = |q: &Queued| if q.item.plays_on() { Some(q.clone()) } else { library.item(&q.item.track_ref).ok().map(|i| Queued { item: Arc::new(i), by_hand: q.by_hand }) };
        Some(LockedQueue { items: self.items.iter().map(one).collect::<Option<_>>()? })
    }

    pub(crate) fn append(&mut self, more: LockedQueue) {
        self.items.extend(more.items);
    }

    pub(crate) fn item(&self, i: usize) -> Option<Arc<Item>> {
        self.items.get(i).map(|q| q.item.clone())
    }

    pub(crate) fn by_hand(&self, i: usize) -> bool {
        self.items.get(i).is_some_and(|q| q.by_hand)
    }

    /// `more`, by hand, from place `i` on.
    pub(crate) fn insert(&mut self, i: usize, more: LockedQueue) {
        self.items.splice(i..i, more.items.into_iter().map(|q| Queued { by_hand: true, ..q }));
    }

    pub(crate) fn remove(&mut self, i: usize) {
        self.items.remove(i);
    }

    /// The songs in the order of `order`, which names each once.
    pub(crate) fn arrange(&mut self, order: &[usize]) {
        let mut had: Vec<Option<Queued>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        self.items = order.iter().filter_map(|&i| had.get_mut(i)?.take()).collect();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// The player as another device needs it to carry on (music.md, Playing:
/// the queue, the shuffle, the repeat and the place are synced).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub queue: Vec<TrackRef>,
    /// the play order: indexes into `queue`, shuffled or in order
    pub order: Vec<usize>,
    /// where in `order` the current track is
    pub at: usize,
    pub position_ms: u64,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
}

/// splitmix64: the shuffle's numbers, from a seed the app gives (so a
/// test is the same every run).
pub(crate) fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A play order over `n` tracks with `first` at its head.
pub(crate) fn shuffled(n: usize, first: usize, seed: &mut u64) -> Vec<usize> {
    let mut rest: Vec<usize> = (0..n).filter(|&i| i != first).collect();
    for i in (1..rest.len()).rev() {
        let j = (next_random(seed) % (i as u64 + 1)) as usize;
        rest.swap(i, j);
    }
    let mut order = Vec::with_capacity(n);
    if first < n {
        order.push(first);
    }
    order.extend(rest);
    order
}
