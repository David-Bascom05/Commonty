//! What Music asks of its catalogues, done once for every source: Home from
//! what is kept on the device with the network asked behind it, a search that
//! a newer one ends, albums, covers, and the suggestions. A source that is
//! down is left alone for a while and its rows stay as they were; nothing here
//! ever says so on the page.
use super::keep::{Keep, What};
use super::mix::Dice;
use super::suggest::{Index, Name};
use super::{picture, Answer, Ask, Catalogue, Found, Kind, Page, Song, Stream, Trouble, MOST_COVER};
use commonty_music_core::text::{clean_to, plain};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// A row is asked for again this long after it came; a search and an album when they are this old.
const ROW_OLD: u64 = 6 * HOUR;
const SEARCH_OLD: u64 = DAY;
const PAGE_OLD: u64 = 30 * DAY;
/// A record without a cover is not asked for one again before this.
const NO_COVER: u64 = 7 * DAY;
/// A source that did not answer; the page asks again by itself (`kept` in music.js).
const NOT_NOW: &str = "that could not be opened just now";
/// How long a source that did not answer is left alone.
const REST: u64 = 20;
/// The pause in typing before a source is asked.
pub(crate) const PAUSE: Duration = Duration::from_millis(250);
/// Most records of this device shown for words the source has nothing for.
const MOST_LIKE: usize = 25;
const MOST_RECENT: usize = 30;
const MOST_PLAYED: usize = 100;
/// What the mix is made from: this many of what was played last.
const LATELY: usize = 10;
/// The popular records Home shows a song of.
const SONGS: usize = 12;
/// Fewer than this are not a row of Home.
const LEAST_ROW: usize = 4;
/// The most of a row Home draws; the rest is behind the row's title.
const MOST_ROW: usize = 20;

pub(crate) struct Shelf {
    keep: Keep,
    sources: Vec<Box<dyn Catalogue>>,
    ask: Box<dyn Ask>,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    // a source is asked one question at a time, its covers four; a record the person points at,
    // opens or plays does not wait behind the rows of Home
    gates: Vec<Mutex<()>>,
    // the records being asked for: who wants the same one waits for that answer
    opening: (Mutex<std::collections::HashSet<String>>, std::sync::Condvar),
    covers: [Mutex<()>; 4],
    // until when a source is left alone, and whether it asked for that itself: one that did not answer
    // is still asked for what a person opens or plays
    rest: Mutex<HashMap<&'static str, (u64, bool)>>,
    // when a followed podcast's feed was last asked, whether it answered or not (podcast_news.rs)
    feeds: Mutex<HashMap<String, u64>>,
    // the newest search typed
    turn: AtomicU64,
    refreshing: AtomicBool,
    // how many are filling Home now (`filling`)
    filling: AtomicUsize,
    // the newest thing pressed to play, and the newest page looked at
    pressed: AtomicU64,
    shown: AtomicU64,
    // the recent searches and what was played are read, changed and written by one at a time
    mine: Mutex<()>,
    // names of what the catalogues answered, for suggestions; and the index of all names, by what it was made from
    known: Mutex<Option<HashMap<(String, String), Found>>>,
    index: Mutex<Option<(u64, Arc<Index>)>>,
    made: AtomicU64,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

// one record being asked for, until the answer is kept or did not come
struct Opening<'a> { shelf: &'a Shelf, name: String }
impl Drop for Opening<'_> {
    fn drop(&mut self) { held(&self.shelf.opening.0).remove(&self.name); self.shelf.opening.1.notify_all(); }
}

// one source, asked at once: for a record the person waits for
struct AtOnce<'a> { shelf: &'a Shelf, at: usize }
impl Ask for AtOnce<'_> {
    fn get(&self, url: &str, most: u64) -> Result<Answer, Trouble> {
        let source = self.shelf.sources[self.at].key();
        { let mut rest = held(&self.shelf.rest); if rest.get(source).is_some_and(|r| !r.1) { rest.remove(source); } }
        self.shelf.asked(source, url, most, true)
    }
}

// one source, asked in its turn and only while somebody waits for the answer
struct Through<'a> { shelf: &'a Shelf, at: usize, still: &'a (dyn Fn() -> bool + Sync) }
impl Ask for Through<'_> {
    fn get(&self, url: &str, most: u64) -> Result<Answer, Trouble> {
        let _one = held(&self.shelf.gates[self.at]);
        // waited its turn: by now a newer search may be typed, or Commonty locked
        if !(self.still)() { return Err(Trouble::Old); }
        self.shelf.asked(self.shelf.sources[self.at].key(), url, most, true)
    }
}

/// How the window has one thing found drawn: its cover's address is below the library's token.
pub(crate) fn found_json(f: &Found) -> Value {
    json!({ "kind": f.kind, "source": f.source, "id": f.id, "title": f.title, "by": f.by, "art": art(f), "licence": f.licence, "link": f.link })
}
pub(crate) fn art(f: &Found) -> Option<String> { f.cover.then(|| format!("mr/{}/{}", f.source, f.id)) }
fn list(all: &[Found]) -> Vec<Value> { all.iter().map(found_json).collect() }

impl Shelf {
    pub fn new(keep: Keep, sources: Vec<Box<dyn Catalogue>>, ask: Box<dyn Ask>, clock: Box<dyn Fn() -> u64 + Send + Sync>) -> Shelf {
        let gates = sources.iter().map(|_| Mutex::new(())).collect();
        Shelf { keep, sources, ask, clock, gates, opening: Default::default(), covers: Default::default(), rest: Default::default(), feeds: Default::default(), turn: AtomicU64::new(0), pressed: AtomicU64::new(0), shown: AtomicU64::new(0), refreshing: AtomicBool::new(false), filling: AtomicUsize::new(0),
            mine: Mutex::new(()), known: Mutex::new(None), index: Mutex::new(None), made: AtomicU64::new(0) }
    }

    fn now(&self) -> u64 { (self.clock)() }
    fn source(&self, key: &str) -> Result<usize, String> { self.sources.iter().position(|s| s.key() == key).ok_or_else(|| "no such catalogue".into()) }

    // ---- asking --------------------------------------------------------

    fn asked(&self, source: &'static str, url: &str, most: u64, rests: bool) -> Result<Answer, Trouble> {
        let now = self.now();
        if self.resting(source, now) { return Err(Trouble::Down("left alone for a while".into())); }
        let got = self.ask.get(url, most);
        let rest = match &got { Err(Trouble::Wait(d)) => d.as_secs(), Err(Trouble::Down(_)) if rests => REST, _ => 0 };
        if rest > 0 { held(&self.rest).insert(source, (self.now() + rest, matches!(got, Err(Trouble::Wait(_))))); }
        got
    }
    fn resting(&self, source: &str, now: u64) -> bool { held(&self.rest).get(source).is_some_and(|(until, _)| *until > now) }

    /// What is kept, if it is young or nothing may be asked; else the
    /// source's answer, kept; else what is kept, however old. With whether it
    /// is old.
    fn answer<T: serde::Serialize + serde::de::DeserializeOwned>(&self, what: What, name: &str, old: u64, kept_only: bool, ask: impl FnOnce() -> Result<T, Trouble>, learn: impl FnOnce(&T) -> Vec<Found>) -> Result<(Option<T>, bool), Trouble> {
        let kept = self.keep.get::<T>(what, name);
        let is_old = kept.as_ref().is_none_or(|(at, _)| self.now().saturating_sub(*at) > old);
        if kept_only || !is_old { return Ok((kept.map(|k| k.1), is_old)); }
        match ask() {
            Ok(got) => {
                // a disk that is full keeps nothing: the answer is still given
                let _ = self.keep.put(what, name, self.now(), &got);
                self.keep.prune(what);
                self.learn(learn(&got));
                Ok((Some(got), false))
            }
            Err(Trouble::Old) => Err(Trouble::Old),
            Err(Trouble::Missing) => { let _ = self.keep.remove(what, name); Err(Trouble::Missing) }
            Err(_) => Ok((kept.map(|k| k.1), true)),
        }
    }

    fn row_of(&self, at: usize, key: &str, kept_only: bool, still: &(dyn Fn() -> bool + Sync)) -> Result<(Option<Vec<Found>>, bool), Trouble> {
        let s = &self.sources[at];
        self.answer(What::Rows, &format!("{} {key}", s.key()), ROW_OLD, kept_only, || s.row(&Through { shelf: self, at, still }, key, self.now()), Clone::clone)
    }

    // ---- Home ----------------------------------------------------------

    /// Home from this device alone: no source is asked. A row not here yet,
    /// or with too little in it, is not in the list. `old`: worth a `refresh`;
    /// `again`: in how many seconds it is, for what a source left alone still owes.
    pub fn home(&self) -> Value {
        let (mut rows, mut old, mut shown, mut again) = (Vec::new(), false, HashSet::new(), None::<u64>);
        for (at, s) in self.sources.iter().enumerate() {
            let now = self.now();
            let rest = held(&self.rest).get(s.key()).map_or(0, |(until, _)| until.saturating_sub(now));
            let (resting, mut owes) = (rest > 0, false);
            for (key, title) in s.rows() {
                let (items, o) = self.row_of(at, key, true, &|| false).unwrap_or((None, true));
                old |= o && !resting;
                owes |= o;
                // a record is in the first row that has it, and in no other
                let items: Vec<Found> = items.unwrap_or_default().into_iter().filter(|f| !shown.contains(&(f.source.clone(), f.id.clone()))).take(MOST_ROW).collect();
                if items.len() >= LEAST_ROW { shown.extend(items.iter().map(|f| (f.source.clone(), f.id.clone()))); rows.push(json!({ "source": s.key(), "key": key, "title": title, "items": list(&items) })); }
            }
            if resting && (owes || self.popular(at, true).iter().take(SONGS).any(|f| !matches!(self.page_of(s.key(), &f.id, true), Ok((Some(_), _))))) { again = Some(again.map_or(rest, |a| a.min(rest))); }
        }
        json!({ "played": list(&self.played().unwrap_or_default()), "rows": rows, "old": old, "again": again })
    }

    /// Home is being filled until what this gives is dropped: a row not there
    /// yet may still come (`is_filling`).
    pub fn filling(&self) -> impl Drop + '_ {
        struct Over<'a>(&'a AtomicUsize);
        impl Drop for Over<'_> { fn drop(&mut self) { self.0.fetch_sub(1, SeqCst); } }
        self.filling.fetch_add(1, SeqCst);
        Over(&self.filling)
    }
    pub fn is_filling(&self) -> bool { self.filling.load(SeqCst) > 0 }

    /// The rows that are old asked for again, a source after the other;
    /// `told` after each that came. One at a time; `still` says whether to go on.
    pub fn refresh(&self, still: &(dyn Fn() -> bool + Sync), told: &dyn Fn()) {
        struct Done<'a>(&'a AtomicBool);
        impl Drop for Done<'_> { fn drop(&mut self) { self.0.store(false, SeqCst); } }
        if self.refreshing.swap(true, SeqCst) { return; }
        let _done = Done(&self.refreshing);
        for (at, s) in self.sources.iter().enumerate() {
            for (key, _) in s.rows() {
                if !matches!(self.row_of(at, key, true, still), Ok((_, true))) { continue; }
                match self.row_of(at, key, false, still) {
                    Ok((_, false)) => told(),
                    Err(Trouble::Old) => return,
                    // down: its other rows wait too
                    _ => break,
                }
            }
        }
    }

    /// One row or genre whole. `kept`: only what is on this device, at once.
    pub fn row(&self, source: &str, key: &str, kept: bool) -> Result<Value, String> {
        let (items, old) = self.row_of(self.source(source)?, key, kept, &|| true).map_err(|_| "no such row")?;
        Ok(json!({ "items": items.map(|i| list(&i)), "old": old }))
    }

    // ---- what plays on (mix.rs) -------------------------------------------

    /// Records near to `f`: the maker's others, and those of the rows and genres it stands in; of
    /// neither, the popular ones. `kept`: only what is on this device.
    pub fn near(&self, f: &Found, kept: bool, dice: &mut Dice) -> Vec<Found> {
        let Ok(at) = self.source(&f.source) else { return Vec::new() };
        let mut theirs = if f.by.is_empty() || f.by == "Various Artists" { Vec::new() } else { self.artist_of(at, &f.by, kept).ok().and_then(|r| r.0).unwrap_or_default() };
        theirs.retain(|x| x.id != f.id);
        let s = &self.sources[at];
        let keys: HashSet<&str> = s.rows().iter().chain(s.genres()).map(|r| r.0).filter(|k| !["popular", "new"].contains(k)).collect();
        let mut like: Vec<Found> = Vec::new();
        for key in keys {
            let row = self.row_of(at, key, true, &|| true).ok().and_then(|r| r.0).unwrap_or_default();
            if row.iter().any(|x| x.id == f.id) { like.extend(row); }
        }
        if like.is_empty() { like = self.popular(at, kept); }
        like.retain(|x| x.id != f.id && x.kind == Kind::Album);
        super::mix::weave(vec![dice.mix(like), dice.mix(theirs)])
    }
    fn popular(&self, at: usize, kept: bool) -> Vec<Found> { self.row_of(at, "popular", kept, &|| true).ok().and_then(|r| r.0).unwrap_or_default() }

    /// The records of the genres named, as far as a source has them.
    pub fn of_genres(&self, names: &[String], dice: &mut Dice) -> Vec<Found> {
        let names: HashSet<String> = names.iter().map(|n| plain(n)).collect();
        let mut all = Vec::new();
        for (at, s) in self.sources.iter().enumerate() {
            for (key, _) in s.genres().iter().filter(|(_, t)| names.contains(&plain(t))) { all.extend(self.row_of(at, key, false, &|| true).ok().and_then(|r| r.0).unwrap_or_default()); }
        }
        all.retain(|x| x.kind == Kind::Album);
        dice.mix(all)
    }

    /// From what was played lately on this device: those records and the ones near to them, from this
    /// device alone; and the songs of the person's own, by their ids. Nothing played: what is popular.
    pub fn after_played(&self, dice: &mut Dice) -> (Vec<Found>, Vec<String>) {
        let own: Vec<String> = self.mine("own").unwrap_or_default().into_iter().take(LATELY).collect();
        let lately: Vec<Found> = self.played().unwrap_or_default().into_iter().filter(|f| f.kind == Kind::Album).take(LATELY).collect();
        if lately.is_empty() { let all = (0..self.sources.len()).flat_map(|at| self.popular(at, false)).filter(|f| f.kind == Kind::Album).collect(); return (dice.mix(all), dice.mix(own)); }
        let near = lately.iter().flat_map(|f| self.near(f, true, dice).into_iter().take(4)).collect::<Vec<_>>();
        (super::mix::weave(vec![dice.mix(lately), dice.mix(near)]), dice.mix(own))
    }

    /// A song of one's own was pressed to play.
    pub fn own_played(&self, id: &str) -> Result<(), String> {
        let _one = held(&self.mine);
        let mut all: Vec<String> = self.mine("own")?;
        all.retain(|x| x != id);
        all.insert(0, id.into());
        all.truncate(MOST_PLAYED);
        self.keep.put(What::Mine, "own", self.now(), &all)
    }

    /// Songs for Home, one of each popular record that is here with its songs; and whether more of
    /// those records are to be asked for (`refresh_songs`).
    pub fn songs(&self) -> (Vec<Value>, bool) {
        let (mut all, mut old) = (Vec::new(), false);
        for (at, s) in self.sources.iter().enumerate() {
            for f in self.popular(at, true).iter().take(SONGS) {
                match self.page_of(s.key(), &f.id, true) {
                    Ok((Some(p), _)) => if let Some(x) = p.songs.iter().find(|x| super::mix::whole(x)).or(p.songs.first()) { all.push(json!({ "id": x.id, "title": x.title, "by": if x.by.is_empty() { &p.found.by } else { &x.by }, "seconds": x.seconds, "found": found_json(&p.found) })); },
                    _ => old |= !self.resting(s.key(), self.now()),
                }
            }
        }
        if all.len() < LEAST_ROW { all.clear(); }
        (all, old)
    }
    /// `told` once the row is as wide as most windows show: the others are put after it.
    pub fn refresh_songs(&self, still: &(dyn Fn() -> bool + Sync), told: &dyn Fn()) {
        let mut came = 0;
        for (at, s) in self.sources.iter().enumerate() {
            for f in self.popular(at, true).iter().take(SONGS) {
                if !still() || self.resting(s.key(), self.now()) { break; }
                if !matches!(self.page_of(s.key(), &f.id, true), Ok((Some(_), _))) && self.page_of(s.key(), &f.id, false).is_ok() { came += 1; if came == 5 { told(); } } // not there: Home has a song less
            }
        }
    }

    // ---- search --------------------------------------------------------

    /// What one source has for `words`. `turn` grows with every letter typed
    /// (the page counts from the time, so a page loaded again still grows):
    /// the source is asked after `pause`, and only if no newer turn came. An
    /// answer a newer turn overtook says `late` and carries nothing.
    pub fn search(&self, source: &str, words: &str, turn: u64, kept: bool, pause: &dyn Fn()) -> Result<Value, String> {
        let at = self.source(source)?;
        self.turn.fetch_max(turn, SeqCst);
        let still = || self.turn.load(SeqCst) <= turn;
        let typed: String = plain(words).chars().take(100).collect();
        let answer = |items: Vec<Value>, late: bool| json!({ "source": source, "words": words, "turn": turn, "items": items, "late": late });
        // one letter finds everything, which is nothing: that is for the suggestions
        if typed.chars().count() < 2 && typed.is_ascii() { return Ok(answer(Vec::new(), !still())); }
        let s = &self.sources[at];
        let got = self.answer(What::Searches, &format!("{source} {typed}"), SEARCH_OLD, kept, || {
            pause();
            if !still() { return Err(Trouble::Old); }
            s.search(&Through { shelf: self, at, still: &still }, &typed)
        }, Clone::clone);
        Ok(match got {
            Ok((items, _)) if still() => answer(list(&items.filter(|i| !i.is_empty()).unwrap_or_else(|| self.like(source, &typed))), false),
            Err(Trouble::Missing) if still() => answer(list(&self.like(source, &typed)), false),
            _ => answer(Vec::new(), true),
        })
    }

    /// The records of `source` this device has seen that nearly have these words, the best first: what
    /// the suggestions name is found below them too, where the source itself finds nothing.
    fn like(&self, source: &str, typed: &str) -> Vec<Found> {
        let mut known = held(&self.known);
        if known.is_none() { *known = self.on_disk().ok(); }
        let mut all: Vec<(u32, &Found)> = known.iter().flat_map(|k| k.values()).filter(|f| f.source == source)
            .map(|f| (super::suggest::fits(typed, &f.title, &f.by), f)).filter(|(fit, _)| *fit > 0).collect();
        all.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| (&a.1.title, &a.1.id).cmp(&(&b.1.title, &b.1.id))));
        all.into_iter().map(|(_, f)| f.clone()).take(MOST_LIKE).collect()
    }

    // ---- albums, artists, playing ---------------------------------------

    fn page_of(&self, source: &str, id: &str, kept: bool) -> Result<(Option<Page>, bool), String> {
        let at = self.source(source)?;
        let (s, name) = (&self.sources[at], format!("{source} {id}"));
        let _one = (!kept).then(|| {
            let (all, told) = &self.opening;
            told.wait_while(held(all), |all| all.contains(&name)).unwrap_or_else(|e| e.into_inner()).insert(name.clone());
            Opening { shelf: self, name: name.clone() }
        });
        self.answer(What::Pages, &name, PAGE_OLD, kept, || s.album(&AtOnce { shelf: self, at }, id), |p: &Page| vec![p.found.clone()])
            .map_err(|_| "that is not there any more".into())
    }

    pub fn album(&self, source: &str, id: &str, kept: bool) -> Result<Value, String> {
        let (page, old) = self.page_of(source, id, kept)?;
        if page.is_none() && !kept { return Err(NOT_NOW.into()); }
        let songs = |p: &Page| p.songs.iter().map(|s| json!({ "id": s.id, "title": s.title, "by": s.by, "seconds": s.seconds })).collect::<Vec<_>>();
        Ok(json!({ "found": page.as_ref().map(|p| found_json(&p.found)), "songs": page.as_ref().map(songs), "old": old }))
    }

    /// What a record is: from this device when it is here, else asked for.
    pub fn found(&self, source: &str, id: &str) -> Result<Found, String> {
        let kept = self.page_of(source, id, true)?.0;
        let page = match kept { Some(p) => Some(p), None => self.page_of(source, id, false)?.0 };
        page.map(|p| p.found).ok_or_else(|| NOT_NOW.into())
    }

    fn artist_of(&self, at: usize, name: &str, kept: bool) -> Result<(Option<Vec<Found>>, bool), Trouble> {
        let s = &self.sources[at];
        self.answer(What::Pages, &format!("{} by {}", s.key(), plain(name)), ROW_OLD, kept, || s.artist(&Through { shelf: self, at, still: &|| true }, name), Clone::clone)
    }
    pub fn artist(&self, source: &str, name: &str, kept: bool) -> Result<Value, String> {
        let (items, old) = self.artist_of(self.source(source)?, name, kept).map_err(|_| "that is not there any more")?;
        Ok(json!({ "items": items.map(|i| list(&i)), "old": old }))
    }

    /// Something was pressed to play: what was pressed before and has not begun will not.
    pub fn press(&self) -> u64 { self.pressed.fetch_add(1, SeqCst) + 1 }
    pub fn still_pressed(&self, press: u64) -> bool { self.pressed.load(SeqCst) == press }

    /// The page shows other songs now: those of the page before are not made ready any more.
    pub fn show(&self) -> u64 { self.shown.fetch_add(1, SeqCst) + 1 }
    pub fn still_shown(&self, shown: u64) -> bool { self.shown.load(SeqCst) == shown }
    /// `streams` for what nobody pressed: a source left alone is not asked.
    pub fn streams_shown(&self, source: &str, id: &str) -> Result<(Page, Vec<(Song, Stream)>), String> {
        if self.resting(source, self.now()) { return Err(NOT_NOW.into()); }
        self.streams(source, id)
    }

    /// Every song of an album and where each is read, for the queue.
    pub fn streams(&self, source: &str, id: &str) -> Result<(Page, Vec<(Song, Stream)>), String> {
        let page = self.page_of(source, id, false)?.0.ok_or(NOT_NOW)?;
        let s = &self.sources[self.source(source)?];
        let songs = page.songs.iter().filter_map(|x| Some((x.clone(), s.stream(&page, x)?))).collect();
        Ok((page, songs))
    }

    /// The same for a press: with the network away (`up` says so) it is asked for until it is back, as
    /// long as somebody waits for it (`wanted`): a press is not lost, nor to be made again.
    pub fn streams_when_back(&self, source: &str, id: &str, up: &dyn Fn() -> bool, wanted: &dyn Fn() -> bool) -> Result<(Page, Vec<(Song, Stream)>), String> {
        loop {
            let got = self.streams(source, id);
            if !got.as_ref().is_err_and(|e| e == NOT_NOW) || !wanted() { return got; }
            // there after all: it may just have come back
            if up() { return self.streams(source, id); }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Where a song is read from, when what it is was kept outside this shelf (a playlist's).
    pub fn stream(&self, page: &Page, song: &Song) -> Option<Stream> { self.sources[self.source(&page.found.source).ok()?].stream(page, song) }

    /// One song of a record, with the record: from this device when it is here, else asked for.
    pub fn song(&self, source: &str, id: &str, song: &str) -> Result<(Found, Song), String> {
        let kept = self.page_of(source, id, true)?.0;
        let page = match kept { Some(p) => p, None => self.page_of(source, id, false)?.0.ok_or(NOT_NOW)? };
        let song = page.songs.into_iter().find(|s| s.id == song).ok_or("that song is not there any more")?;
        Ok((page.found, song))
    }

    /// A cover, from this device or asked for once. A record without one is remembered.
    pub fn cover(&self, source: &str, id: &str) -> Result<Vec<u8>, String> {
        let at = self.source(source)?;
        let s = &self.sources[at];
        let name = format!("{source} {id}");
        let _one = held(&self.covers[blake3::hash(id.as_bytes()).as_bytes()[0] as usize % self.covers.len()]);
        if let Some((at, b)) = self.keep.bytes(What::Covers, &name).ok().flatten() {
            if !b.is_empty() { return Ok(b); }
            if self.now().saturating_sub(at) < NO_COVER { return Err("no cover".into()); }
        }
        let bytes = match self.asked(s.key(), &s.cover(id).ok_or("no cover")?, MOST_COVER, false) {
            Ok(a) if !a.url.contains("notfound") && picture(&a.bytes) => a.bytes,
            Ok(_) | Err(Trouble::Missing) => Vec::new(),
            Err(_) => return Err("no cover just now".into()),
        };
        let _ = self.keep.put_bytes(What::Covers, &name, self.now(), &bytes);
        if self.made.fetch_add(1, SeqCst).is_multiple_of(64) { self.keep.prune(What::Covers); }
        if bytes.is_empty() { Err("no cover".into()) } else { Ok(bytes) }
    }

    // ---- suggestions ---------------------------------------------------

    fn learn(&self, found: Vec<Found>) {
        if let Some(known) = held(&self.known).as_mut() { known.extend(found.into_iter().map(|f| ((f.source.clone(), f.id.clone()), f))); }
        held(&self.index).take();
    }
    fn unlearn(&self) { held(&self.known).take(); held(&self.index).take(); }

    // every record a kept answer names
    fn on_disk(&self) -> Result<HashMap<(String, String), Found>, String> {
        let rows = self.keep.all::<Vec<Found>>(What::Rows)?.into_iter().chain(self.keep.all::<Vec<Found>>(What::Searches)?).flatten();
        Ok(rows.chain(self.keep.all::<Page>(What::Pages)?.into_iter().map(|p| p.found)).map(|f| ((f.source.clone(), f.id.clone()), f)).collect())
    }

    // every name of a catalogue on this device, read from the disk once; an error when the disk does not say
    fn names(&self) -> Result<Vec<Name>, String> {
        let mut known = held(&self.known);
        if known.is_none() { *known = Some(self.on_disk()?); }
        let known = known.as_ref().ok_or("nothing read")?;
        let name = |f: &Found, kind, text: &str, by: &str, id: &str, art, weight| Name { kind, source: f.source.clone(), id: id.into(), text: text.into(), by: by.into(), art, weight };
        let mut all: Vec<Name> = known.values().flat_map(|f| {
            let kind = if f.kind == Kind::Station { "station" } else { "album" };
            let one = name(f, kind, &f.title, &f.by, &f.id, art(f), 10);
            let by = (f.kind == Kind::Album && !f.by.is_empty() && f.by != "Various Artists").then(|| name(f, "artist", &f.by, "", &f.by, art(f), 12));
            [Some(one), by]
        }).flatten().collect();
        all.extend(self.played().unwrap_or_default().iter().map(|f| name(f, if f.kind == Kind::Station { "station" } else { "album" }, &f.title, &f.by, &f.id, art(f), 20)));
        all.extend(self.recent().unwrap_or_default().into_iter().map(|w| Name { kind: "search", source: String::new(), id: String::new(), text: w, by: String::new(), art: None, weight: 25 }));
        Ok(all)
    }

    /// Suggestions from this device alone, the best first. `own` are the
    /// names of the person's own music and `stamp` changes when they do.
    pub fn suggest(&self, words: &str, stamp: u64, own: impl FnOnce() -> Vec<Name>) -> Value {
        if plain(words).is_empty() {
            let genres: Vec<Value> = self.sources.iter().flat_map(|s| s.genres().iter().map(|(k, t)| json!({ "source": s.key(), "key": k, "title": t }))).collect();
            return json!({ "words": words, "recent": self.recent().unwrap_or_default(), "genres": genres });
        }
        let index = {
            // held while it is made: what is learned meanwhile takes it away again after
            let mut index = held(&self.index);
            match index.as_ref() {
                Some((s, i)) if *s == stamp => i.clone(),
                _ => {
                    // the disk not read: the person's own alone, and read again at the next letter
                    let names = self.names();
                    let whole = names.is_ok();
                    let i = Arc::new(Index::new(own().into_iter().chain(names.unwrap_or_default())));
                    *index = whole.then(|| (stamp, i.clone()));
                    i
                }
            }
        };
        json!({ "words": words, "names": index.find(words, 8).into_iter().map(super::suggest::name_json).collect::<Vec<_>>() })
    }

    // ---- what the person searched and played: on this device alone -------

    fn mine<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<Vec<T>, String> {
        match self.keep.bytes(What::Mine, name)? { Some((_, b)) => serde_json::from_slice(&b).map_err(|e| e.to_string()), None => Ok(Vec::new()) }
    }
    /// Whether a feed was asked less than `wait` seconds ago.
    pub fn feed_asked(&self, feed: &str, now: u64, wait: u64) -> bool { held(&self.feeds).get(feed).is_some_and(|at| now.saturating_sub(*at) < wait) }
    /// The feed is asked now, by whoever is told true: by one at a time.
    pub fn ask_feed(&self, feed: &str, now: u64, wait: u64) -> bool {
        let mut all = held(&self.feeds);
        if all.get(feed).is_some_and(|at| now.saturating_sub(*at) < wait) { return false; }
        all.insert(feed.into(), now);
        true
    }
    /// The podcasts followed, as they were last read (podcast_news.rs).
    pub fn podcasts(&self) -> Vec<crate::podcast_news::Seen> { self.mine("podcasts").unwrap_or_default() }
    /// One read now, beside the others still followed; whether it has other episodes than before.
    pub fn podcast_seen(&self, seen: crate::podcast_news::Seen, followed: &[String]) -> bool {
        let _one = held(&self.mine);
        let mut all = self.podcasts();
        let new = all.iter().find(|s| s.feed() == seen.feed()).is_none_or(|was| was.news() != seen.news());
        all.retain(|s| s.feed() != seen.feed() && followed.iter().any(|f| f == s.feed()));
        all.push(seen);
        self.keep.put(What::Mine, "podcasts", self.now(), &all).is_ok() && new
    }
    pub fn recent(&self) -> Result<Vec<String>, String> { self.mine("searches") }
    fn played(&self) -> Result<Vec<Found>, String> { self.mine("played") }

    /// A search made: first among the recent ones.
    pub fn searched(&self, words: &str) -> Result<(), String> {
        let Some(words) = clean_to(words, 100).filter(|w| !plain(w).is_empty()) else { return Ok(()) };
        let _one = held(&self.mine);
        let mut all = self.recent()?;
        all.retain(|w| plain(w) != plain(&words));
        all.insert(0, words);
        all.truncate(MOST_RECENT);
        self.keep.put(What::Mine, "searches", self.now(), &all)?;
        held(&self.index).take();
        Ok(())
    }

    /// One recent search forgotten, with what was answered to it and to its beginnings.
    pub fn forget_search(&self, words: &str) -> Result<(), String> {
        let _one = held(&self.mine);
        let mut all = self.recent()?;
        all.retain(|w| plain(w) != plain(words));
        self.keep.put(What::Mine, "searches", self.now(), &all)?;
        let mut typed: String = plain(words).chars().take(100).collect();
        while !typed.is_empty() {
            for s in &self.sources { self.keep.remove(What::Searches, &format!("{} {}", s.key(), typed.trim_end()))?; }
            typed.pop();
        }
        self.unlearn();
        Ok(())
    }

    /// Every search forgotten, and every answer to one.
    pub fn forget_searches(&self) -> Result<(), String> {
        let _one = held(&self.mine);
        self.keep.remove(What::Mine, "searches")?;
        self.keep.clear(What::Searches)?;
        self.unlearn();
        Ok(())
    }

    pub fn has_played(&self, f: &Found) -> Result<(), String> {
        let _one = held(&self.mine);
        let mut all = self.played()?;
        all.retain(|p| (&p.source, &p.id) != (&f.source, &f.id));
        all.insert(0, f.clone());
        all.truncate(MOST_PLAYED);
        self.keep.put(What::Mine, "played", self.now(), &all)?;
        held(&self.index).take();
        Ok(())
    }

    pub fn forget_played(&self) -> Result<(), String> {
        let _one = held(&self.mine);
        self.keep.remove(What::Mine, "played")?;
        self.keep.remove(What::Mine, "own")?;
        held(&self.index).take();
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::tests::Table;
    use super::*;

    /// A shelf with no source, for what else it keeps
    pub(crate) fn alone() -> Shelf {
        Shelf::new(Keep::new(tempfile::tempdir().unwrap().keep(), [3; 32]), Vec::new(), Box::new(Arc::new(Table::new([]))), Box::new(|| 1))
    }
    use std::sync::atomic::AtomicUsize;

    // a source of made-up records, that is down when the table says so
    struct Made(&'static str);
    fn made(source: &str, id: &str, title: &str) -> Found {
        Found { source: source.into(), kind: Kind::Album, id: id.into(), title: title.into(), by: "Anna".into(), cover: true, licence: "CC BY".into(), link: "https://m.test".into() }
    }
    impl Made {
        fn titles(&self, ask: &dyn Ask, what: &str) -> Result<Vec<Found>, Trouble> {
            let a = ask.get(&format!("https://{}.test/{what}", self.0), 1000)?;
            Ok(String::from_utf8(a.bytes).unwrap().split(',').filter(|t| !t.is_empty()).map(|t| made(self.0, &t.to_lowercase(), t)).collect())
        }
    }
    impl Catalogue for Made {
        fn key(&self) -> &'static str { self.0 }
        fn rows(&self) -> &'static [super::super::RowName] { &[("popular", "Popular"), ("new", "New")] }
        fn genres(&self) -> &'static [super::super::RowName] { &[("jazz", "Jazz")] }
        fn row(&self, ask: &dyn Ask, key: &str, _: u64) -> Result<Vec<Found>, Trouble> { self.titles(ask, key) }
        fn search(&self, ask: &dyn Ask, words: &str) -> Result<Vec<Found>, Trouble> { self.titles(ask, &format!("search/{words}")) }
        fn album(&self, ask: &dyn Ask, id: &str) -> Result<Page, Trouble> {
            let found = self.titles(ask, &format!("album/{id}"))?.remove(0);
            Ok(Page { songs: vec![Song { id: "1".into(), title: "S".into(), by: "Anna".into(), seconds: Some(9), bytes: 5, mime: "audio/mpeg".into() }], found, near: None })
        }
        fn artist(&self, ask: &dyn Ask, name: &str) -> Result<Vec<Found>, Trouble> { self.titles(ask, &format!("by/{name}")) }
        fn stream(&self, p: &Page, s: &Song) -> Option<Stream> { Some(Stream::File { url: format!("https://{}.test/{}/{}", self.0, p.found.id, s.id), near: None, bytes: s.bytes }) }
        fn cover(&self, id: &str) -> Option<String> { Some(format!("https://{}.test/cover/{id}", self.0)) }
    }

    struct Set { shelf: Shelf, table: Arc<Table>, clock: Arc<AtomicU64>, _dir: tempfile::TempDir }
    fn set(answers: &[(&'static str, &str)]) -> Set {
        let dir = tempfile::tempdir().unwrap();
        let table = Arc::new(Table::new(answers.iter().map(|(k, v)| (*k, v.to_string()))));
        let clock = Arc::new(AtomicU64::new(1_000_000));
        let shelf = again(&dir, &table, &clock);
        Set { shelf, table, clock, _dir: dir }
    }
    fn again(dir: &tempfile::TempDir, table: &Arc<Table>, clock: &Arc<AtomicU64>) -> Shelf {
        let clock = clock.clone();
        Shelf::new(Keep::new(dir.path().into(), [3; 32]), vec![Box::new(Made("a")), Box::new(Made("b"))], Box::new(table.clone()), Box::new(move || clock.load(SeqCst)))
    }
    const FULL: [(&str, &str); 4] = [("a.test/popular", "One,Two,Three,Four"), ("a.test/new", "Five,Six,Seven,Eight"), ("b.test/popular", "Nine,Ten,Eleven,Twelve"), ("b.test/new", "Few,Nine,Ten,Eleven")];
    fn titles(v: &Value) -> Vec<&str> { v["rows"].as_array().unwrap().iter().map(|r| r["items"][0]["title"].as_str().unwrap()).collect() }

    #[test]
    fn home_draws_what_the_last_visit_left_and_never_asks_a_source_itself() {
        let s = set(&FULL);
        let h = s.shelf.home();
        assert_eq!((titles(&h).len(), h["old"].as_bool()), (0, Some(true)));
        assert!(s.table.asked().is_empty(), "drawing asks nothing");
        let told = AtomicUsize::new(0);
        s.shelf.refresh(&|| true, &|| { told.fetch_add(1, SeqCst); });
        assert_eq!(told.load(SeqCst), 4);
        // the next opening, by a fresh start: at once, nothing asked, a row with one record not shown above it left out
        let next = again(&s._dir, &s.table, &s.clock);
        let h = next.home();
        assert_eq!((titles(&h), h["old"].as_bool()), (vec!["One", "Five", "Nine"], Some(false)));
        assert_eq!(h["rows"][0]["items"][0]["art"], "mr/a/one");
        next.refresh(&|| true, &|| panic!("nothing is old"));
        assert_eq!(s.table.asked().len(), 4);
        s.clock.fetch_add(ROW_OLD + 1, SeqCst);
        assert_eq!((titles(&next.home()).len(), next.home()["old"].as_bool()), (3, Some(true)), "old, and still drawn");
    }

    // a press on a record the pointer has just asked for waits for that answer, and not behind a row of Home
    #[test]
    fn a_record_is_asked_for_once_however_many_want_it_and_not_behind_home() {
        // a row's answer comes only after a record was asked for; a record's a while after
        struct Held(Arc<Table>);
        impl Ask for Held {
            fn get(&self, url: &str, most: u64) -> Result<Answer, Trouble> {
                let got = self.0.get(url, most);
                if url.contains("album") { std::thread::sleep(Duration::from_millis(100)); return got; }
                let t = std::time::Instant::now();
                while !self.0.asked().iter().any(|u| u.contains("album")) { assert!(t.elapsed().as_secs() < 20, "the record waits behind the row"); std::thread::sleep(Duration::from_millis(2)); }
                got
            }
        }
        let (dir, table) = (tempfile::tempdir().unwrap(), Arc::new(Table::new([("a.test/popular", "One,Two,Three,Four".to_string()), ("a.test/album/one", "One".to_string())])));
        let shelf = Shelf::new(Keep::new(dir.path().into(), [3; 32]), vec![Box::new(Made("a"))], Box::new(Held(table.clone())), Box::new(|| 1_000_000));
        std::thread::scope(|s| {
            s.spawn(|| shelf.row("a", "popular", false).unwrap());
            while table.asked().is_empty() { std::thread::sleep(Duration::from_millis(2)); }
            for _ in 0..3 { s.spawn(|| assert_eq!(shelf.streams("a", "one").unwrap().0.songs.len(), 1)); }
        });
        assert_eq!(table.asked().iter().filter(|u| u.contains("album")).count(), 1);
        // one that did not come is asked for again
        assert!(shelf.streams("a", "two").is_err());
    }

    #[test]
    fn a_radio_goes_to_the_same_maker_and_the_same_genre_and_the_mix_to_what_was_played() {
        let s = set(&[("a.test/popular", "One,Two,Three,Four"), ("a.test/jazz", "Two,Sax,Horn"), ("a.test/by/Anna", "Two,Solo"), ("a.test/album/one", "One"), ("a.test/album/two", "Two"), ("a.test/album/three", "Three"), ("a.test/album/four", "Four")]);
        let ids = |all: &[Found]| { let mut v: Vec<String> = all.iter().map(|f| f.id.clone()).collect(); v.sort(); v };
        let two = made("a", "two", "Two");
        // no genre of it is here yet: what is popular beside the maker's own
        assert_eq!(ids(&s.shelf.near(&two, false, &mut Dice(1))), ["four", "one", "solo", "three"]);
        s.shelf.row("a", "jazz", false).unwrap();
        assert_eq!(ids(&s.shelf.near(&two, false, &mut Dice(1))), ["horn", "sax", "solo"]);
        assert_eq!(ids(&s.shelf.of_genres(&["JAZZ".into(), "Polka".into()], &mut Dice(1))), ["horn", "sax", "two"]);
        // the mix: nothing played, the popular ones; then what was played and what is near, asking nobody
        assert_eq!(s.shelf.after_played(&mut Dice(1)).0.len(), 4);
        s.shelf.has_played(&two).unwrap();
        s.shelf.own_played("s1").unwrap();
        let before = s.table.asked().len();
        let (records, own) = s.shelf.after_played(&mut Dice(1));
        assert_eq!((ids(&records), own), (vec!["horn".to_string(), "sax".into(), "solo".into(), "two".into()], vec!["s1".to_string()]));
        assert_eq!(s.table.asked().len(), before);
        s.shelf.forget_played().unwrap();
        assert!(s.shelf.after_played(&mut Dice(1)).1.is_empty(), "forgotten with the rest");
    }

    #[test]
    fn home_has_a_song_of_each_popular_record_once_they_are_here() {
        let s = set(&[("a.test/popular", "One,Two,Three,Four"), ("a.test/album/one", "One"), ("a.test/album/two", "Two"), ("a.test/album/three", "Three"), ("a.test/album/four", "Four")]);
        assert_eq!(s.shelf.songs(), (vec![], false), "no row yet: nothing to ask for");
        s.shelf.row("a", "popular", false).unwrap();
        assert_eq!(s.shelf.songs(), (vec![], true));
        s.shelf.refresh_songs(&|| false, &|| {});
        assert!(s.shelf.songs().1, "locked meanwhile: nobody is asked");
        let filling = s.shelf.filling();
        s.shelf.refresh_songs(&|| true, &|| {});
        assert!(s.shelf.is_filling());
        drop(filling);
        assert!(!s.shelf.is_filling(), "nothing more comes: Home keeps no place for it");
        let (songs, old) = s.shelf.songs();
        assert_eq!((songs.len(), old, songs[1]["found"]["id"].as_str(), songs[1]["by"].as_str()), (4, false, Some("two"), Some("Anna")));
        let before = s.table.asked().len();
        s.shelf.refresh_songs(&|| true, &|| {});
        assert_eq!(s.table.asked().len(), before, "each once");
    }

    #[test]
    fn a_source_that_is_down_leaves_its_rows_out_and_is_left_alone_for_a_while() {
        let s = set(&FULL[2..]);
        s.shelf.refresh(&|| true, &|| {});
        assert_eq!(titles(&s.shelf.home()), ["Nine"], "the other source's rows, and not a word of the one that is down");
        assert_eq!(s.shelf.home()["again"], REST, "when it is worth asking again: the page does so by itself");
        // the first of its rows was asked, not the second
        assert_eq!(s.table.asked().iter().filter(|u| u.contains("a.test")).count(), 1);
        s.shelf.refresh(&|| true, &|| {});
        assert_eq!(s.table.asked().iter().filter(|u| u.contains("a.test")).count(), 1, "resting");
        // back again; then down with rows kept: they stay
        s.table.set("a.test/popular", Ok("One,Two,Three,Four".into()));
        s.table.set("a.test/new", Ok("Five,Six,Seven,Eight".into()));
        s.clock.fetch_add(REST + 1, SeqCst);
        s.shelf.refresh(&|| true, &|| {});
        assert_eq!((&s.shelf.home()["old"], &s.shelf.home()["again"]), (&json!(false), &Value::Null), "all is here");
        s.table.set("a.test/popular", Err(Trouble::Wait(Duration::from_secs(900))));
        s.clock.fetch_add(ROW_OLD + 1, SeqCst);
        s.shelf.refresh(&|| true, &|| {});
        assert_eq!(titles(&s.shelf.home()), ["One", "Five", "Nine"]);
        assert_eq!(s.shelf.home()["again"], 900);
        // it said how long to wait, and is not asked before
        let before = s.table.asked().len();
        s.clock.fetch_add(800, SeqCst);
        s.shelf.search("a", "night", 1, false, &|| {}).unwrap();
        assert_eq!(s.table.asked().len(), before);
        s.clock.fetch_add(101, SeqCst);
        s.shelf.search("a", "night", 2, false, &|| {}).unwrap();
        assert_eq!(s.table.asked().len(), before + 1);
    }

    #[test]
    fn a_search_the_source_has_nothing_for_shows_what_the_suggestions_name() {
        let s = set(&[("a.test/popular", "Beethoven Street,Two,Three,Four"), ("a.test/search/bethofen", ""), ("a.test/search/two", "Other")]);
        s.shelf.row("a", "popular", false).unwrap();
        let found = |source: &str, words: &str, turn, kept| {
            let v = s.shelf.search(source, words, turn, kept, &|| {}).unwrap();
            assert_eq!(v["late"], false, "{v}");
            v["items"].as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        // two letters wrong, and half typed: at once from this device, and still there once the source has said "nothing"
        assert_eq!(s.shelf.suggest("Bethofen", 0, Vec::new)["names"][0]["title"], "Beethoven Street");
        for (turn, kept) in [(1, true), (2, false), (3, true)] { assert_eq!(found("a", "Bethofen", turn, kept), ["Beethoven Street"]); }
        // what the source did find stands alone, and another source's records are not this one's
        assert_eq!(found("a", "two", 4, false), ["Other"]);
        assert!(found("b", "Bethofen", 5, true).is_empty());
        assert!(found("a", "zzqx", 6, true).is_empty());
        // an answer overtaken by a newer letter still carries nothing
        let v = s.shelf.search("a", "Bethofen", 5, true, &|| {}).unwrap();
        assert_eq!((v["late"].as_bool(), v["items"].as_array().unwrap().len()), (Some(true), 0));
    }

    #[test]
    fn a_lock_stops_the_refresh_between_two_questions() {
        let s = set(&FULL);
        let gone_on = AtomicUsize::new(0);
        s.shelf.refresh(&|| gone_on.fetch_add(1, SeqCst) < 2, &|| {});
        assert_eq!(s.table.asked().len(), 2);
        assert_eq!(s.shelf.home()["old"], true);
        s.shelf.refresh(&|| true, &|| {});
        assert_eq!(s.table.asked().len(), 4, "and the next one goes on where it stopped");
    }

    #[test]
    fn a_search_waits_for_the_pause_and_a_newer_one_ends_it() {
        let s = set(&[("a.test/search/night", "Night Ferry"), ("a.test/search/nig", "Nigel")]);
        // typed on during the pause: never asked
        let v = s.shelf.search("a", "nig", 1, false, &|| { s.shelf.search("b", "nigh", 2, false, &|| {}).unwrap(); }).unwrap();
        assert_eq!((v["late"].as_bool(), v["items"].as_array().unwrap().len()), (Some(true), 0));
        assert!(!s.table.asked().iter().any(|u| u.contains("a.test")));
        let v = s.shelf.search("a", "nig", 3, false, &|| {}).unwrap();
        assert_eq!((v["words"].as_str(), v["turn"].as_u64(), v["items"][0]["title"].as_str()), (Some("nig"), Some(3), Some("Nigel")));
        let v = s.shelf.search("a", "nig", 2, false, &|| panic!("kept: nothing waited for")).unwrap();
        assert_eq!((v["late"].as_bool(), v["items"].as_array().unwrap().len()), (Some(true), 0), "an older turn never answers over a newer");
        // the same words again, with the source gone: at once
        s.table.set("a.test/search/nig", Err(Trouble::Down("off".into())));
        assert_eq!(s.shelf.search("a", "Nig ", 4, false, &|| panic!("kept")).unwrap()["items"][0]["title"], "Nigel");
        // off the network with nothing kept: nothing, said as nothing found
        let v = s.shelf.search("b", "night", 5, false, &|| {}).unwrap();
        assert_eq!((v["late"].as_bool(), v["items"].as_array().unwrap().len()), (Some(false), 0));
        // one letter asks nobody
        let n = s.table.asked().len();
        s.shelf.search("a", "n", 6, false, &|| panic!("one letter")).unwrap();
        assert_eq!(s.table.asked().len(), n);
    }

    #[test]
    fn an_answer_overtaken_while_the_source_worked_is_late() {
        let s = set(&[("a.test/search/nig", "Nigel")]);
        let shelf = Arc::new(s.shelf);
        let other = shelf.clone();
        s.table.during("a.test/search/nig", move || { other.turn.fetch_max(9, SeqCst); });
        let v = shelf.search("a", "nig", 1, false, &|| {}).unwrap();
        assert_eq!((v["late"].as_bool(), v["items"].as_array().unwrap().len()), (Some(true), 0));
        assert_eq!(shelf.search("a", "nig", 10, false, &|| panic!("kept")).unwrap()["items"][0]["title"], "Nigel");
    }

    #[test]
    fn suggestions_come_from_the_device_and_a_forgotten_search_is_gone_from_it() {
        let s = set(&[("a.test/search/night", "Night Ferry"), ("a.test/album/night", "Night Ferry")]);
        let own = || vec![Name { kind: "song", source: String::new(), id: "s1".into(), text: "Nightfall".into(), by: "Ben".into(), art: None, weight: 30 }];
        let of = |v: &Value| v["names"].as_array().unwrap().iter().map(|n| (n["kind"].as_str().unwrap().to_string(), n["title"].as_str().unwrap().to_string())).collect::<Vec<_>>();
        let v = s.shelf.suggest("", 1, own);
        assert_eq!((v["recent"].as_array().unwrap().len(), v["genres"][0]["title"].as_str()), (0, Some("Jazz")));
        assert_eq!(of(&s.shelf.suggest("nigth", 1, own)), [("song".to_string(), "Nightfall".to_string())]);
        s.shelf.search("a", "night", 1, false, &|| {}).unwrap();
        s.shelf.searched("Night").unwrap();
        s.shelf.searched("  night ").unwrap();
        assert_eq!(s.shelf.recent().unwrap(), ["night"], "once, as last typed");
        let asked = s.table.asked().len();
        let want = [("song", "Nightfall"), ("search", "night"), ("album", "Night Ferry")].map(|(k, t)| (k.to_string(), t.to_string()));
        assert_eq!(of(&s.shelf.suggest("nig", 1, own)), want);
        assert_eq!(of(&s.shelf.suggest("nigh", 1, || panic!("the person's own did not change: the index stands"))), want);
        assert_eq!(s.table.asked().len(), asked, "a suggestion asks nobody");
        s.shelf.forget_search("NIGHT").unwrap();
        assert!(s.shelf.recent().unwrap().is_empty());
        assert_eq!(of(&s.shelf.suggest("nig", 1, own)), [("song".to_string(), "Nightfall".to_string())]);
    }

    #[test]
    fn every_search_forgotten_leaves_nothing_of_them_on_the_disk() {
        let s = set(&[("a.test/search/ni", "Night Ferry"), ("a.test/album/night", "Night Ferry")]);
        for (i, w) in ["ni", "nig", "nigh"].iter().enumerate() { s.shelf.search("a", w, i as u64, false, &|| {}).unwrap(); }
        s.shelf.searched("nigh").unwrap();
        let left = || std::fs::read_dir(s._dir.path().join("searches")).map_or(0, |d| d.count());
        assert_eq!(left(), 3);
        s.shelf.forget_search("nigh").unwrap();
        assert_eq!(left(), 0, "nor the answers to its first letters");
        s.shelf.search("a", "nig", 9, false, &|| {}).unwrap();
        s.shelf.searched("nig").unwrap();
        s.shelf.forget_searches().unwrap();
        assert_eq!((left(), s.shelf.recent().unwrap().len(), s.shelf.suggest("night", 1, Vec::new)["names"].as_array().unwrap().len()), (0, 0, 0));
        // what was played is its own list
        let p = s.shelf.streams("a", "night").unwrap();
        // what is saved of a record is what its catalogue said, from this device when it is here
        let asked = s.table.asked().len();
        assert_eq!((s.shelf.found("a", "night").unwrap().title.as_str(), s.table.asked().len()), ("Night Ferry", asked));
        assert!(s.shelf.found("a", "nobody").is_err() && s.shelf.found("nowhere", "night").is_err());
        s.shelf.has_played(&p.0.found).unwrap();
        s.shelf.has_played(&p.0.found).unwrap();
        assert_eq!(s.shelf.home()["played"].as_array().unwrap().len(), 1);
        s.shelf.forget_played().unwrap();
        assert!(s.shelf.home()["played"].as_array().unwrap().is_empty());
    }

    #[test]
    fn recent_searches_that_cannot_be_read_are_not_written_over() {
        let s = set(&[]);
        s.shelf.searched("night").unwrap();
        let file = std::fs::read_dir(s._dir.path().join("mine")).unwrap().next().unwrap().unwrap().path();
        std::fs::write(&file, b"damaged").unwrap();
        assert!(s.shelf.searched("day").is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"damaged");
        // the person can still clear them, and searching goes on
        assert!(s.shelf.suggest("", 1, Vec::new)["recent"].as_array().unwrap().is_empty());
        s.shelf.forget_searches().unwrap();
        s.shelf.searched("day").unwrap();
        assert_eq!(s.shelf.recent().unwrap(), ["day"]);
    }

    #[test]
    fn the_newest_press_is_the_one_that_plays() {
        let s = set(&[]);
        let (first, second) = (s.shelf.press(), s.shelf.press());
        assert!(!s.shelf.still_pressed(first) && s.shelf.still_pressed(second));
    }

    #[test]
    fn a_cover_is_asked_for_once_and_only_a_picture_is_kept() {
        let s = set(&[("cover/svg", "<svg onload=\"x()\"/>"), ("cover/gif", "GIF89a...")]);
        assert_eq!(s.shelf.cover("a", "gif").unwrap(), b"GIF89a...");
        assert!(s.shelf.cover("a", "svg").is_err() && s.shelf.cover("nobody", "gif").is_err());
        let n = s.table.asked().len();
        assert!(s.shelf.cover("a", "gif").is_ok() && s.shelf.cover("a", "svg").is_err());
        assert_eq!(s.table.asked().len(), n, "both remembered");
        // no answer is not no cover; and a cover that did not come does not stop a search
        assert!(s.shelf.cover("b", "x").is_err());
        s.table.set("cover/x", Ok("GIF89a".into()));
        assert!(s.shelf.cover("b", "x").is_ok());
    }

    #[test]
    fn an_album_opens_from_the_device_and_one_taken_down_is_gone() {
        let s = set(&[("a.test/album/one", "One")]);
        assert!(s.shelf.album("a", "one", true).unwrap()["found"].is_null(), "not here yet, and not asked");
        assert_eq!(s.shelf.album("a", "one", false).unwrap()["songs"][0]["seconds"], 9);
        s.table.set("a.test/album/one", Err(Trouble::Down("off".into())));
        s.clock.fetch_add(PAGE_OLD + 1, SeqCst);
        assert_eq!(s.shelf.streams("a", "one").unwrap().1[0].1, Stream::File { url: "https://a.test/one/1".into(), near: None, bytes: 5 }, "off the network: what is kept");
        s.table.set("a.test/album/one", Err(Trouble::Missing));
        s.clock.fetch_add(REST + 1, SeqCst);
        assert!(s.shelf.album("a", "one", false).is_err());
        assert!(s.shelf.album("a", "one", true).unwrap()["found"].is_null(), "taken down there, gone here");
    }

    // pressed with the network away: it is asked for until it is back, and only as long as somebody waits;
    // the source's own rest does not hold it up. With the network there it is said, after one more try
    #[test]
    fn a_record_pressed_while_the_network_is_away_comes_when_it_is_back() {
        let s = set(&[("a.test/album/one", "One")]);
        s.table.set("a.test/album/one", Err(Trouble::Down("off".into())));
        let asked = AtomicU64::new(0);
        let got = s.shelf.streams_when_back("a", "one", &|| { if asked.fetch_add(1, SeqCst) == 1 { s.table.set("a.test/album/one", Ok("One".into())); } asked.load(SeqCst) > 1 }, &|| true);
        assert_eq!((got.unwrap().0.found.title.as_str(), asked.load(SeqCst)), ("One", 2));
        let s = set(&[]);
        s.table.set("a.test/album/one", Err(Trouble::Down("off".into())));
        assert_eq!(s.shelf.streams_when_back("a", "one", &|| false, &|| false).unwrap_err(), NOT_NOW, "something else was pressed");
        assert_eq!(s.shelf.streams_when_back("a", "one", &|| true, &|| true).unwrap_err(), NOT_NOW, "its own server is gone");
    }
}
