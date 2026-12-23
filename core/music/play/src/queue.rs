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
    fn open(&self) -> io::Result<Arc<dyn RangeSource>>;
    /// An endless stream with no size (internet radio), read forward only.
    /// None for every file: they are opened by `open` and sought.
    fn live(&self) -> Option<io::Result<Box<dyn io::Read + Send + Sync>>> { None }
}

/// A queued track: its entry and its files.
pub struct Item {
    pub track_ref: TrackRef,
    pub track: Track,
    pub original: Arc<dyn FileHandle>,
    pub small: Option<Arc<dyn FileHandle>>,
}

/// The open library (the store with the space's key): the only maker of
/// queue items. Locked, the app has none.
pub trait Library {
    fn item(&self, r: &TrackRef) -> Result<Item, Error>;
}

/// The current queue's tracks and their file handles, and nothing more.
/// Dropping it drops the handles, and with them the file keys.
pub struct LockedQueue {
    items: Vec<Arc<Item>>,
}

impl LockedQueue {
    /// Make a queue from the open library. Fails as a whole if any track
    /// cannot be had.
    pub fn build(library: &dyn Library, refs: &[TrackRef]) -> Result<LockedQueue, Error> {
        let items = refs.iter().map(|r| library.item(r).map(Arc::new)).collect::<Result<Vec<_>, _>>()?;
        Ok(LockedQueue { items })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn refs(&self) -> Vec<TrackRef> {
        self.items.iter().map(|i| i.track_ref.clone()).collect()
    }

    /// Where a track sits in the queue, if it is there.
    pub fn index_of(&self, r: &TrackRef) -> Option<usize> {
        self.items.iter().position(|i| &i.track_ref == r)
    }

    pub(crate) fn item(&self, i: usize) -> Option<Arc<Item>> {
        self.items.get(i).cloned()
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
