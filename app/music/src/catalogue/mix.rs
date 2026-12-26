//! What plays on after a song (docs/design/music.md, Radio and the mix): a
//! pool of the person's own songs and of records of the catalogues, near to
//! the song it began from or to what was played, out of which the queue is
//! given a few songs at a time. Nothing here asks anybody or keeps anything.
use super::{Found, Page, Song, Stream};
use commonty_music_core::entry::Track;
use commonty_music_core::text::plain;
use std::collections::{HashSet, VecDeque};

/// The most a pool holds
const MOST: usize = 80;

/// Numbers from a seed (splitmix64), so that a test has the same every run.
pub(crate) struct Dice(pub u64);
impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub(crate) fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    pub(crate) fn mix<T>(&mut self, mut all: Vec<T>) -> Vec<T> {
        for i in (1..all.len()).rev() { all.swap(i, self.below(i + 1)); }
        all
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pick { Own(String), Record(Found) }

/// A song for the queue.
pub(crate) enum Next { Own(String), Far(Box<Page>, Song, Stream) }

/// A record's songs and where each is read.
pub(crate) type Open<'a> = dyn Fn(&Found) -> Result<(Page, Vec<(Song, Stream)>), String> + 'a;

/// What is still to play. A song is played once.
pub(crate) struct Pool { picks: VecDeque<Pick>, used: HashSet<String>, dice: Dice }

fn name(f: &Found, song: &str) -> String { format!("{}\n{}\n{song}", f.source, f.id) }

impl Pool {
    /// `first` is what plays already: a song of one's own, or one of a record
    pub(crate) fn new(picks: Vec<Pick>, first: Option<(&Pick, &str)>, dice: Dice) -> Pool {
        let mut pool = Pool { picks: VecDeque::new(), used: HashSet::new(), dice };
        match first {
            Some((Pick::Own(id), _)) => { pool.used.insert(id.clone()); }
            Some((Pick::Record(f), song)) => { pool.used.insert(name(f, song)); }
            None => {}
        }
        for p in picks { if pool.picks.len() < MOST && !pool.picks.contains(&p) { pool.picks.push_back(p); } }
        pool
    }

    /// The next `n` songs: one of each pick in turn. A record comes again after the others while it
    /// has songs that were not played. One that does not open is left for later, and three in a row
    /// end this: false, the source is down.
    pub(crate) fn next(&mut self, n: usize, has: &dyn Fn(&str) -> bool, open: &Open) -> (Vec<Next>, bool) {
        let (mut got, mut shut) = (Vec::new(), 0);
        while got.len() < n && shut < 3 {
            match self.picks.pop_front() {
                None => break,
                Some(Pick::Own(id)) => if has(&id) && self.used.insert(id.clone()) { got.push(Next::Own(id)); },
                Some(Pick::Record(f)) => match open(&f) {
                    Err(_) => { shut += 1; self.picks.push_back(Pick::Record(f)); }
                    Ok((page, songs)) => {
                        shut = 0;
                        let mut left: Vec<(Song, Stream)> = songs.into_iter().filter(|(s, at)| matches!(at, Stream::File { .. }) && !self.used.contains(&name(&f, &s.id))).collect();
                        if left.is_empty() { continue; }
                        // a whole song before a word of welcome or an hour's set
                        let whole: Vec<usize> = (0..left.len()).filter(|i| whole(&left[*i].0)).collect();
                        let at = if whole.is_empty() { self.dice.below(left.len()) } else { whole[self.dice.below(whole.len())] };
                        let (song, stream) = left.swap_remove(at);
                        self.used.insert(name(&f, &song.id));
                        if !left.is_empty() { self.picks.push_back(Pick::Record(f)); }
                        got.push(Next::Far(Box::new(page), song, stream));
                    }
                },
            }
        }
        (got, shut < 3)
    }
}

/// A song neither a snippet nor a whole evening.
pub(crate) fn whole(s: &Song) -> bool { s.seconds.is_some_and(|t| (60..=900).contains(&t)) }

/// The person's own songs near to `id`: by the same people first, then of its genres; in each a
/// different order every time. And the genres it has, for the catalogues.
pub(crate) fn near<'a>(id: &str, all: impl Iterator<Item = &'a Track>, dice: &mut Dice) -> (Vec<String>, Vec<String>) {
    let all: Vec<&Track> = all.collect();
    let Some(of) = all.iter().find(|t| t.id == id).copied().map(Track::tags) else { return (Vec::new(), Vec::new()) };
    let set = |x: &[String]| x.iter().map(|s| plain(s)).filter(|s| !s.is_empty()).collect::<HashSet<_>>();
    let (people, genres) = (set(&[of.artists.clone(), of.album_artists.clone()].concat()), set(&of.genres));
    let (mut same, mut like) = (Vec::new(), Vec::new());
    for t in all.into_iter().filter(|t| t.id != id) {
        let g = t.tags();
        if !set(&[g.artists, g.album_artists].concat()).is_disjoint(&people) { same.push(t.id.clone()); }
        else if !set(&g.genres).is_disjoint(&genres) { like.push(t.id.clone()); }
    }
    (weave(vec![dice.mix(same), dice.mix(like)]), of.genres)
}

/// One of each list in turn, until all are used up.
pub(crate) fn weave<T>(lists: Vec<Vec<T>>) -> Vec<T> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut all = Vec::new();
    loop {
        let before = all.len();
        all.extend(lists.iter_mut().filter_map(Iterator::next));
        if all.len() == before { return all; }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::*;

    fn found(id: &str) -> Found { Found { source: "a".into(), kind: Kind::Album, id: id.into(), title: id.into(), by: "Anna".into(), cover: false, licence: String::new(), link: String::new() } }
    fn record(f: &Found, songs: &[(&str, u64)]) -> (Page, Vec<(Song, Stream)>) {
        let songs: Vec<Song> = songs.iter().map(|(id, t)| Song { id: id.to_string(), title: id.to_string(), by: String::new(), seconds: Some(*t), bytes: 1, mime: String::new() }).collect();
        let all = songs.iter().map(|s| (s.clone(), Stream::File { url: String::new(), near: None, bytes: 1 })).collect();
        (Page { found: f.clone(), songs, near: None }, all)
    }
    fn names(n: &[Next]) -> Vec<String> { n.iter().map(|n| match n { Next::Own(id) => id.clone(), Next::Far(p, s, _) => format!("{}/{}", p.found.id, s.id) }).collect() }

    #[test]
    fn one_song_of_each_in_turn_and_none_twice() {
        let (one, two) = (found("one"), found("two"));
        let picks = vec![Pick::Record(one.clone()), Pick::Own("s1".into()), Pick::Own("gone".into()), Pick::Record(two.clone()), Pick::Own("s1".into())];
        let mut p = Pool::new(picks, Some((&Pick::Record(one.clone()), "b")), Dice(7));
        let open = |f: &Found| Ok(if f.id == "one" { record(f, &[("a", 200), ("b", 200), ("c", 200)]) } else { record(f, &[("hello", 12), ("song", 200)]) });
        let (got, up) = p.next(3, &|id| id != "gone", &open);
        let first = names(&got);
        assert!(up && first[0].starts_with("one/") && first[1..] == ["s1", "two/song"], "{first:?}");
        // each once, the one that played before never, the snippet at the end; then there is no more
        let mut all = [first, names(&p.next(9, &|_| true, &open).0)].concat();
        all.sort();
        assert_eq!(all, ["one/a", "one/c", "s1", "two/hello", "two/song"]);
        assert!(p.next(1, &|_| true, &open).0.is_empty());
    }

    #[test]
    fn a_source_that_is_down_is_asked_three_times_and_its_records_stay() {
        let mut p = Pool::new((0..6).map(|i| Pick::Record(found(&i.to_string()))).collect(), None, Dice(1));
        let asked = std::cell::Cell::new(0);
        let (got, up) = p.next(5, &|_| true, &|_| { asked.set(asked.get() + 1); Err("down".into()) });
        assert!(got.is_empty() && !up && asked.get() == 3);
        assert_eq!(p.next(6, &|_| true, &|f| Ok(record(f, &[("s", 100)]))).0.len(), 6);
    }

    #[test]
    fn near_a_song_are_its_makers_then_its_genres_and_nothing_else() {
        use commonty_music_core::tags::Tags;
        let t = |id: &str, by: &str, genre: &str| -> Track {
            let mut t: Track = serde_json::from_value(serde_json::json!({ "id": id, "original": "o", "size": 1, "container": "flac", "codec": "flac", "rate": 8000, "channels": 1, "read": {}, "added": 1 })).unwrap();
            t.read = Tags { artists: vec![by.into()], genres: vec![genre.into()], ..Default::default() };
            t
        };
        let all = [t("1", "Anna", "Jazz"), t("2", "Bert", "jazz"), t("3", "ANNA", "Rock"), t("4", "Cleo", "Folk"), t("5", "Anna", "Jazz")];
        let (ids, genres) = near("1", all.iter(), &mut Dice(3));
        assert_eq!((ids.len(), ids[1].as_str(), genres), (3, "2", vec!["Jazz".to_string()]));
        assert!(!ids.contains(&"4".to_string()) && !ids.contains(&"1".to_string()));
        assert_eq!(weave(vec![vec![1, 2, 3], vec![], vec![4]]), [1, 4, 2, 3]);
    }
}
