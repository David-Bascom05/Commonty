//! What the person listened to (docs/design/music.md, History): written into
//! their own storage once a song is over, and what is made of it, for a
//! month, a year or ever. It is theirs alone and goes nowhere else.
use crate::catalogue::shelf::Shelf;
use crate::music::{free_json, free_key, free_songs, listed, Families, Store, ME};
use crate::music_podcast::Ready;
use commonty_app_device::device::{now, Device};
use commonty_music_core::entry::TrackRef;
use commonty_music_core::history;
use commonty_music_core::tags::Tags;
use commonty_music_play::{Listened, Player};
use commonty_music_store::mine::FREE;
use commonty_music_store::{Mine, Music};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

/// The name this device's months stand under: its own, made up, and said nowhere else
const NAME: &str = "music/history";
/// A catalogue's songs are kept by name beside those of playlists: no more than this many of them
const FREE_MOST: usize = 10_000;

fn this_device(device: &Device) -> Result<String, String> {
    let saves = device.saves("music");
    if let Some(b) = saves.read_here(NAME)? { return String::from_utf8(b).map_err(|_| "this device's history name does not read".into()); }
    let name = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    saves.keep_here(NAME, name.as_bytes()).map_err(|e| format!("{e:?}"))?;
    Ok(name)
}

/// A song that is over, as it is written down: one of a library, or `key` of a catalogue.
struct Over { track: TrackRef, key: Option<String>, len: u32, at: i64, secs: u32 }

/// Whose an episode or a catalogue's song is that was listened to: also one over while locked, which no sitting knows.
fn whose(l: &Listened, ready: &dyn Ready) -> Option<Arc<crate::music_podcast::Playing>> {
    ready.get(&l.track.id).map(|(p, _)| p).or_else(|| Some(l.of.get::<crate::music_podcast::Pair>()?.0.clone()))
}

/// What of `all` the person's history takes. An episode has a place of its own and is none.
fn over(all: Vec<Listened>, ready: &dyn Ready) -> Vec<Over> {
    let secs = |ms: u64| u32::try_from(ms / 1000).unwrap_or(u32::MAX);
    all.into_iter().filter_map(|l| {
        let (at, len) = (i64::try_from(l.at_ms / 1000).ok()?, l.length_ms.map(secs));
        if l.track.space != crate::music_podcast::SPACE { return Some(Over { track: l.track, key: None, len: len.unwrap_or(0), at, secs: l.secs }); }
        let playing = whose(&l, ready)?;
        let r = playing.record.as_ref()?;
        let key = format!("{}/{}/{}", r.source, r.id, r.song);
        let len = len.or(playing.seconds.and_then(|s| u32::try_from(s).ok())).unwrap_or(0);
        Some(Over { track: listed(&key, &Families::new()), key: Some(key), len, at, secs: l.secs })
    }).collect()
}

/// How near its end an episode counts as heard: what follows is seldom more than who made it.
const NEAR_END_MS: u64 = 30_000;
/// Whether a place in an episode is its end.
pub(crate) fn to_its_end(ms: u64, length_ms: Option<u64>) -> bool { length_ms.is_some_and(|l| ms + NEAR_END_MS >= l) }

/// An episode, how far into it, and whether that is its end.
type Place = (Arc<crate::music_podcast::Playing>, u64, bool);

/// The episodes among them, each with the place it was left at: also one that ended, or gave way to the
/// next, while Commonty was locked and no page was there to say so.
pub(crate) fn places(all: &[Listened], ready: &dyn Ready) -> Vec<Place> {
    all.iter().filter(|l| l.track.space == crate::music_podcast::SPACE).filter_map(|l| {
        let p = whose(l, ready).filter(|p| !p.feed.is_empty())?;
        Some((p, l.to_ms, to_its_end(l.to_ms, l.length_ms)))
    }).collect()
}

fn keep_places(device: &Device, lib: Arc<RwLock<Music>>, heard: Vec<Place>) {
    if heard.is_empty() { return; }
    device.behind("music", move |s| {
        let store = Store(s.device());
        for (p, ms, done) in heard {
            // one of no podcast they follow has no place to keep
            let _ = lib.write().unwrap_or_else(|e| e.into_inner()).listened(&Mine(&store), &p.feed, &p.episode, ms, done, now() as i64);
        }
    });
}

/// Commonty is unlocked: the place of the episode at hand, which played on, or was paused, with no page there.
pub(crate) fn place_now(device: &Device, lib: Arc<RwLock<Music>>, ready: &dyn Ready, player: &Player) {
    let s = player.status();
    let Some((p, _)) = s.track.filter(|t| t.space == crate::music_podcast::SPACE).and_then(|t| ready.get(&t.id)).filter(|(p, _)| !p.feed.is_empty()) else { return };
    keep_places(device, lib, vec![(p, s.position_ms, to_its_end(s.position_ms, s.length_ms))]);
}

/// The songs that are over since the last look, written down behind the page.
pub(crate) fn note(device: &Device, lib: Arc<RwLock<Music>>, shelf: Arc<Shelf>, ready: &dyn Ready, player: &Player) {
    let all = player.listened();
    keep_places(device, lib.clone(), places(&all, ready));
    if all.is_empty() || lib.read().unwrap_or_else(|e| e.into_inner()).settings().history_paused { return; }
    let all = over(all, ready);
    if all.is_empty() { return; }
    device.behind("music", move |s| if let Err(e) = write(s.device(), &lib, &shelf, all) { eprintln!("music: what was listened to was not written down: {e}"); });
}

fn write(device: &Device, lib: &RwLock<Music>, shelf: &Shelf, all: Vec<Over>) -> Result<(), String> {
    let store = Store(device);
    put(lib, &Mine(&store), &this_device(device)?, shelf, all)
}

fn put(lib: &RwLock<Music>, mine: &Mine, name: &str, shelf: &Shelf, all: Vec<Over>) -> Result<(), String> {
    for o in all.into_iter().filter(|o| history::counts(o.len, o.secs)) {
        if let Some(key) = &o.key {
            // what the song is called, for a list of it that asks nobody
            let new = free_songs(&json!([key]), lib, shelf, o.at)?;
            let mut m = lib.write().unwrap_or_else(|e| e.into_inner());
            if !new.is_empty() && m.free().items.len() >= FREE_MOST { continue; }
            m.keep_free(mine, new)?;
        }
        lib.write().unwrap_or_else(|e| e.into_inner()).heard(mine, name, o.track, o.len, o.at, o.secs)?;
    }
    Ok(())
}

/// What the person listened to with `from <= at < until`: how much, and what the most. `other` gives
/// the words of a song of a library that is not their own.
pub(crate) fn listening(m: &Music, from: i64, until: i64, other: &dyn Fn(&TrackRef) -> Option<Value>) -> Value {
    let plays = m.history();
    let mut far = BTreeMap::new();
    for p in plays.iter().filter(|p| p.track.space != ME && p.track.space != FREE) {
        if !far.contains_key(&p.track) { if let Some(v) = other(&p.track) { far.insert(p.track.clone(), v); } }
    }
    let tags = |t: &TrackRef| -> Option<Tags> {
        if t.space == ME { return m.track(&t.id).map(|t| t.tags()); }
        let says = |title: &str, by: &str, album: &str| Tags { title: Some(title.into()), artists: vec![by.to_string()].into_iter().filter(|b| !b.is_empty()).collect(), album: Some(album.to_string()).filter(|a| !a.is_empty()), ..Tags::default() };
        if t.space == FREE { return m.free().items.get(&t.id).map(|f| says(&f.title, if f.by.is_empty() { &f.maker } else { &f.by }, &f.album)); }
        far.get(t).map(|v| { let w = |k: &str| v[k].as_str().unwrap_or_default(); says(w("title"), w("artist"), w("album")) })
    };
    let r = history::listening(&plays, from, until, &tags);
    let (mut songs, mut top) = (Vec::new(), Vec::new());
    for (t, n) in &r.tracks {
        let id = if t.space == FREE {
            let Some(f) = m.free().items.get(&t.id) else { continue };
            songs.push(free_json(f));
            free_key(f)
        } else if let Some(v) = far.get(t) { songs.push(v.clone()); t.id.clone() }
        else if t.space == ME && m.track(&t.id).is_some() { t.id.clone() } else { continue };
        top.push(json!([id, n]));
    }
    json!({ "plays": r.plays, "minutes": r.minutes, "days": r.days, "tracks": top, "songs": songs, "artists": r.artists, "albums": r.albums,
        "first": plays.first().map(|p| p.at), "paused": m.settings().history_paused })
}

/// How often each of these songs was listened to, those that were.
pub(crate) fn times(m: &Music, songs: &[TrackRef]) -> Value {
    let asked: std::collections::HashSet<&TrackRef> = songs.iter().collect();
    let mut n: BTreeMap<String, u32> = BTreeMap::new();
    for p in m.history().iter().filter(|p| asked.contains(&p.track)) { *n.entry(p.track.id.clone()).or_default() += 1; }
    json!(n)
}

#[cfg(test)]
pub(crate) fn heard(lib: &RwLock<Music>, mine: &Mine, shelf: &Shelf, all: Vec<Listened>, ready: &dyn Ready) -> Result<(), String> {
    put(lib, mine, &"d".repeat(32), shelf, over(all, ready))
}
