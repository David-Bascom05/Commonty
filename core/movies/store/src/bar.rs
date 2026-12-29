//! A film's small pictures for the player's bar (movies.md, Pictures on the
//! bar), kept in this device's recent cache alone: made here, never stored.
use crate::Movies;
use commonty_movies_core::library::{Kind, Video};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Films whose pictures are worth making: more would push each other out
const FILMS: usize = 40;
const MARK: &[u8; 4] = b"bar1";

/// The pictures of one film, in order, as far as they are made
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    /// nothing more comes: the film was read to its end, or to the most kept
    pub done: bool,
    /// seconds of film from one to the next
    pub every: u32,
    pub pictures: Vec<Vec<u8>>,
}

impl Bar {
    pub fn bytes(&self) -> usize { self.pictures.iter().map(Vec::len).sum() }

    // MARK, done, the seconds, how many, each one's length, then all of them
    fn write(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(13 + 4 * self.pictures.len() + self.bytes());
        out.extend(MARK);
        out.push(self.done.into());
        out.extend(self.every.to_le_bytes());
        out.extend((self.pictures.len() as u32).to_le_bytes());
        for p in &self.pictures { out.extend((p.len() as u32).to_le_bytes()); }
        for p in &self.pictures { out.extend(p); }
        out
    }

    fn read(b: &[u8]) -> Option<Bar> {
        let (done, every, n) = head(b)?;
        Some(Bar { done, every, pictures: (0..n).map(|i| picture(b, i).map(<[u8]>::to_vec)).collect::<Option<_>>()? })
    }
}

fn four(b: &[u8], at: usize) -> Option<usize> { Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize) }

// whether it is done, the seconds between two, and how many it has
fn head(b: &[u8]) -> Option<(bool, u32, usize)> {
    if b.get(..4)? != MARK { return None; }
    let (every, n) = (four(b, 5)? as u32, four(b, 9)?);
    (13usize.checked_add(n.checked_mul(4)?)? <= b.len()).then_some((b[4] == 1, every, n))
}

fn picture(b: &[u8], i: usize) -> Option<&[u8]> {
    let (_, _, n) = head(b)?;
    if i >= n { return None; }
    let mut at = 13 + 4 * n;
    for k in 0..i { at = at.checked_add(four(b, 13 + 4 * k)?)?; }
    b.get(at..at.checked_add(four(b, 13 + 4 * i)?)?)
}

fn name(video: &str) -> String { format!("movies/b/{video}") }

impl Movies {
    fn bar_bytes(&self, video: &str) -> Option<Arc<Vec<u8>>> {
        self.library().videos.get(video)?;
        let n = name(video);
        if let Some(b) = self.art.get(&n) { return Some(b); }
        let b = Arc::new(self.recent.get(&n)?);
        self.art.put(&n, b.clone());
        Some(b)
    }

    /// Whether `video`'s pictures are all here, the seconds between two, and how many are
    pub fn bar_state(&self, video: &str) -> (bool, u32, usize) { self.bar_bytes(video).and_then(|b| head(&b)).unwrap_or_default() }
    /// Its picture `n`
    pub fn bar_picture(&self, video: &str, n: usize) -> Option<Vec<u8>> { picture(&*self.bar_bytes(video)?, n).map(<[u8]>::to_vec) }
    /// All of them, to go on from
    pub fn bar(&self, video: &str) -> Bar { self.bar_bytes(video).and_then(|b| Bar::read(&b)).unwrap_or_default() }

    pub fn keep_bar(&self, video: &str, bar: &Bar) {
        if !self.library().videos.contains_key(video) { return; }
        let (n, b) = (name(video), bar.write());
        self.recent.put(&n, &b);
        // only what the cache took: with none kept there is none
        if self.recent.has(&n) { self.art.put(&n, Arc::new(b)); }
    }

    /// The videos whose pictures are not all here, those a person is most
    /// likely to play first: what they are part-way through, the episodes that
    /// come next, then the newest
    pub fn bars_wanted(&self) -> Vec<String> {
        let lib = self.library();
        let shown = |v: &&Video| v.trashed.is_none() && lib.titles.get(&v.title).is_some_and(|t| t.trashed.is_none());
        let mut begun: Vec<(i64, &str)> = self.records().values().flat_map(|r| &r.places).filter(|(_, p)| p.started()).map(|(v, p)| (p.when, v.as_str())).collect();
        begun.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
        let next = lib.titles.values().filter(|t| t.kind == Kind::Show).filter_map(|t| {
            let r = self.records().get(&t.id)?;
            lib.next_episode(&t.id, &r.places).map(|v| v.id.as_str())
        });
        let mut newest: Vec<&Video> = lib.videos.values().collect();
        newest.sort_by_key(|v| std::cmp::Reverse(v.added));
        let mut seen = BTreeSet::new();
        begun.iter().map(|(_, v)| *v).chain(next).chain(newest.iter().map(|v| v.id.as_str()))
            .filter(|v| lib.videos.get(*v).as_ref().is_some_and(shown) && seen.insert(v.to_string()))
            .take(FILMS)
            .filter(|v| !self.bar_state(v).0)
            .map(str::to_string).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_is_read_and_damage_is_not() {
        let bar = Bar { done: true, every: 10, pictures: vec![vec![1, 2, 3], vec![], vec![4]] };
        let b = bar.write();
        assert_eq!(Bar::read(&b), Some(bar));
        assert_eq!((picture(&b, 2), picture(&b, 3)), (Some(&[4u8][..]), None));
        for n in 0..b.len() { assert_eq!(Bar::read(&b[..n]), None, "cut at {n}"); }
        let mut many = b;
        many[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Bar::read(&many), None);
    }
}
