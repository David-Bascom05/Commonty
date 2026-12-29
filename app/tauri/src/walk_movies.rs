#[allow(unused_imports)]
use crate::services::prelude::*;
// The walk's Movies library, made up: films and a show with two seasons,
// one episode part-way watched; every video is the walk's own sample file
// ("/walk/mv/<id>", walk::video), every picture one made once. With
// WALK_MOVIE naming a Matroska film (the check makes one; locally a real
// film), the library has it too, played as the app plays one: rewrapped by
// ffmpeg on this computer (movies_convert.rs), its subtitles read from its
// own text tracks, and where it stopped kept as the app keeps it
use commonty_movies_core::progress::Place;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

// the walk's Movies world: an empty library, a library that is slow to
// open or does not open, and TMDB slow and then failing
static EMPTY: AtomicBool = AtomicBool::new(false);
static OPEN_MS: AtomicU64 = AtomicU64::new(0);
static OPEN_FAILS: AtomicBool = AtomicBool::new(false);
static TMDB_DOWN: AtomicBool = AtomicBool::new(false);
static APART: AtomicBool = AtomicBool::new(false);
// Add to Movies: two films picked, then going up over UPLOAD_MS, held short of
// the end until a step lets them arrive, however long its pictures take
static PICKED: AtomicBool = AtomicBool::new(false);
static STARTED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
const UPLOAD_MS: u128 = 6000;
static ARRIVED: AtomicBool = AtomicBool::new(false);
const PICKS: [(&str, u32, &str, u64); 2] = [("Sintel", 2010, "Sintel.2010.1080p.mkv", 1_100_000_000), ("Charade", 1963, "Charade (1963).mp4", 1_600_000_000)];

fn import_state() -> Value {
    let plan: Vec<Value> = if PICKED.load(Ordering::SeqCst) {
        PICKS.iter().enumerate().map(|(i, (name, year, file, size))| json!({ "at": i, "kind": "film", "name": name, "year": year,
            "files": [{ "name": file, "season": null, "episode": null, "size": size }] })).collect()
    } else { Vec::new() };
    let started = *STARTED.lock().unwrap_or_else(|e| e.into_inner());
    let gone = started.map_or(0, |t| t.elapsed().as_millis()).min(UPLOAD_MS * 9 / 10);
    let running = started.is_some() && !ARRIVED.load(Ordering::SeqCst);
    let adding: Vec<Value> = if running {
        PICKS.iter().map(|(name, _, _, size)| json!({ "name": name, "of": size, "done": (*size as u128 * gone / UPLOAD_MS) as u64 })).collect()
    } else { Vec::new() };
    json!({ "plan": plan, "running": running, "done": if started.is_some() && !running { 2 } else { 0 }, "total": 2, "bytes": 0, "of": 0, "current": "", "errors": [], "adding": adding })
}
const TMDB_MS: u64 = 1500;
// a TV on the network (movies.md, Casting): none unless a step says so
static TV: AtomicBool = AtomicBool::new(false);
// and what it plays, once cast to
static CAST: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);
// the film unreadable to ffmpeg: its conversion dies before a picture
static CONVERT_DIES: AtomicBool = AtomicBool::new(false);
// entries a refresh says it could not read
static UNREAD: AtomicU64 = AtomicU64::new(0);
// a conversion's answer held back until a step lets it go
static CONVERT_HOLD: AtomicBool = AtomicBool::new(false);
// a conversion's pieces as they come from a box over a home's Wi-Fi: each
// after its bytes at the link's rate (9.5 MB/s measured, 2026-12-19)
// the film's subtitles answer slowly (ms) or are refused
static SUBTITLE_LAG: AtomicU64 = AtomicU64::new(0);
static SUBTITLE_REFUSED: AtomicBool = AtomicBool::new(false);
// a round trip of the link to wherever the film is converted (ms), as a home
// network (about 5) or a relay (about 120) makes it
static RTT_MS: AtomicU64 = AtomicU64::new(0);
// conversions asked for and not yet stopped (a box converts for others too: the walk counts them),
// the ones asked for in all, and how many of the next ones fail
static LIVE: Mutex<std::collections::BTreeSet<String>> = Mutex::new(std::collections::BTreeSet::new());
static ASKED: AtomicU64 = AtomicU64::new(0);
// a film changed here was deleted on another device, not said yet
static GONE: AtomicBool = AtomicBool::new(false);
// a change to a shared library that was refused, not said yet
static REFUSED: AtomicBool = AtomicBool::new(false);
static CONVERT_FAILS: AtomicU64 = AtomicU64::new(0);
static BOX_LINK: AtomicBool = AtomicBool::new(false);
const BOX_LINK_BYTES_PER_S: u64 = 9_500_000;
// where each video stopped, and the player's sound, as the app keeps them
static PLACES: Mutex<BTreeMap<String, Place>> = Mutex::new(BTreeMap::new());
// the film as one added before its subtitles could be read, and how long reading them takes
static WORDLESS: AtomicBool = AtomicBool::new(false);
static SOUND: Mutex<(u8, bool)> = Mutex::new((100, false));
// the subtitle language the person chose, as the app keeps it
static LANGUAGE: Mutex<String> = Mutex::new(String::new());
// the soundtrack chosen, and the one the last conversion was asked for
static SPOKEN: Mutex<String> = Mutex::new(String::new());
static SOUNDTRACK: AtomicU64 = AtomicU64::new(0);

/// The walk's world changed by a step (`__w.world`).
pub fn set(v: &Value) {
    if let Some(on) = v["moviesEmpty"].as_bool() { EMPTY.store(on, Ordering::SeqCst); }
    if let Some(ms) = v["moviesOpenMs"].as_u64() { OPEN_MS.store(ms, Ordering::SeqCst); }
    if let Some(n) = v["moviesUnread"].as_u64() { UNREAD.store(n, Ordering::SeqCst); }
    if let Some(on) = v["moviesGone"].as_bool() { GONE.store(on, Ordering::SeqCst); }
    if let Some(on) = v["moviesRefused"].as_bool() { REFUSED.store(on, Ordering::SeqCst); }
    if let Some(on) = v["moviesArrived"].as_bool() { ARRIVED.store(on, Ordering::SeqCst); }
    if let Some(on) = v["moviesOpenFails"].as_bool() { OPEN_FAILS.store(on, Ordering::SeqCst); }
    if let Some(on) = v["moviesApart"].as_bool() { APART.store(on, Ordering::SeqCst); }
    if let Some(on) = v["tmdbDown"].as_bool() { TMDB_DOWN.store(on, Ordering::SeqCst); }
    if let Some(on) = v["tv"].as_bool() { TV.store(on, Ordering::SeqCst); }
    if let Some(on) = v["convertDies"].as_bool() { CONVERT_DIES.store(on, Ordering::SeqCst); }
    if let Some(on) = v["convertHold"].as_bool() { CONVERT_HOLD.store(on, Ordering::SeqCst); }
    if let Some(on) = v["boxLink"].as_bool() { BOX_LINK.store(on, Ordering::SeqCst); }
    if let Some(ms) = v["moviesRtt"].as_u64() { RTT_MS.store(ms, Ordering::SeqCst); }
    if let Some(n) = v["convertFails"].as_u64() { CONVERT_FAILS.store(n, Ordering::SeqCst); }
    if let Some(on) = v["wordless"].as_bool() { WORDLESS.store(on, Ordering::SeqCst); }
    if let Some(ms) = v["subtitleLag"].as_u64() { SUBTITLE_LAG.store(ms, Ordering::SeqCst); }
    if let Some(on) = v["subtitleRefused"].as_bool() { SUBTITLE_REFUSED.store(on, Ordering::SeqCst); }
    if v["moviesForget"].as_bool() == Some(true) { PLACES.lock().unwrap_or_else(|e| e.into_inner()).clear(); }
}

// The film WALK_MOVIE names: its tracks and length as import reads them,
// and its subtitles from its own text tracks
struct Film {
    path: std::path::PathBuf,
    // mkv, or mp4 played as it is (jumps.py)
    container: &'static str,
    // its name and year as the file's name says (Import's parse)
    name: String,
    year: u32,
    size: u64,
    tracks: Vec<commonty_movies_core::library::Track>,
    ms: u64,
    subs: Vec<(String, String)>,
}
const FILM: u32 = 9;
// what the walk removed and has not brought back
static TRASHED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The film read once, behind the walk's start (a real film's subtitles
/// take a while to read), so the library's first paint never waits on it.
pub fn ready() { let _ = film(); }
fn film() -> Option<&'static Film> {
    static F: OnceLock<Option<Film>> = OnceLock::new();
    F.get_or_init(|| {
        let path = std::path::PathBuf::from(std::env::var_os("WALK_MOVIE")?);
        let f = commonty_app_movies::movies::LocalFile::open(&path)?;
        let size = std::fs::metadata(&path).ok()?.len();
        let container = if path.extension().is_some_and(|e| e == "mp4") { "mp4" } else { "mkv" };
        let found = commonty_movies_core::probe::probe(container, &f)?;
        let subs = commonty_movies_core::subtitles::texts(container, &f).into_iter().filter(|t| !t.cues.is_empty())
            .map(|t| (t.language, commonty_movies_core::subtitles::vtt(&t.cues))).collect();
        let parsed = commonty_movies_core::name::parse(&path.file_name()?.to_string_lossy());
        Some(Film { path, container, size, tracks: found.tracks, ms: found.duration_ms, subs, name: parsed.title, year: parsed.year.unwrap_or(2010) })
    }).as_ref()
}

/// The film itself, when it is one played as it is (an MP4) and `path` is its.
pub fn direct(path: &str) -> Option<&'static std::path::Path> {
    if path.strip_prefix("/walk/mv/")? != id(200 + FILM) { return None; }
    film().filter(|f| f.container == "mp4").map(|f| f.path.as_path())
}

fn id(n: u32) -> String { format!("{n:032x}") }

fn place_json(p: &Place) -> Value {
    json!({ "at": p.at, "of": p.of, "when": p.when, "device": p.device, "done": p.done, "started": p.started() })
}

fn place(at: u32, of: u32) -> Value { json!({ "at": at, "of": of, "when": 1_764_000_000, "device": "the app on Linux", "done": false, "started": at > 30 }) }

fn video(n: u32, title: u32, season: Option<u32>, episode: Option<u32>, name: &str, p: Value) -> Value {
    // where it stopped in this walk, once the player has said
    let p = PLACES.lock().unwrap_or_else(|e| e.into_inner()).get(&id(n)).map_or(p, place_json);
    json!({ "id": id(n), "title": id(title), "season": season, "episode": episode, "size": 2_000_000, "name": name, "file": format!("{name}.mp4"),
        "overview": "", "runtime": 50, "still": if season.is_some() { Some(id(n)) } else { None }, "place": p })
}

fn title(n: u32, kind: &str, name: &str, year: u32, count: u32, art: bool) -> Value {
    json!({ "id": id(n), "kind": kind, "name": name, "year": year, "overview": "A made-up title for the walk.",
        "poster": art.then(|| id(n)), "backdrop": art.then(|| id(n + 1000)), "still": null, "count": count, "added": 1_764_000_000 - i64::from(n),
        "rating": null, "listed": false, "size": 2_000_000 })
}

const FILMS: [(u32, &str, u32); 8] = [(1, "Charade", 1963), (2, "Paris, Texas", 1984), (3, "Arrival", 2016), (4, "Heat", 1995),
    (5, "In the Mood for Love", 2000), (6, "Spirited Away", 2001), (7, "Rear Window", 1954), (8, "The Third Man", 1949)];
const SHOW: u32 = 50;

fn episodes() -> Vec<Value> {
    (1..=2).flat_map(|s| (1..=6).map(move |e| {
        let n = 100 + s * 10 + e;
        video(n, SHOW, Some(s), Some(e), &format!("Episode {e}"), if s == 2 && e == 4 { place(600, 3000) } else { Value::Null })
    })).collect()
}

// the Matroska film, as the app describes its video to the window
fn film_video(f: &Film) -> Value {
    let mut v = video(200 + FILM, FILM, None, None, &f.name, Value::Null);
    v["size"] = json!(f.size);
    v["file"] = json!(f.path.file_name().map(|n| n.to_string_lossy().to_string()));
    v["container"] = json!(f.container);
    v["ms"] = json!(f.ms);
    // WALK_MOVIE_CONVERT: a film whose kind the window is not told, so all of it is converted
    v["mime"] = if std::env::var_os("WALK_MOVIE_CONVERT").is_some() { Value::Null } else { json!(commonty_movies_core::probe::mime(&f.tracks, false)) };
    v["subs"] = json!(f.subs.iter().map(|(l, _)| l).collect::<Vec<_>>());
    v["sounds"] = json!(commonty_app_movies::movies::sounds_of(&f.tracks));
    v["burn"] = json!([]);
    // a French track the file holds and this cannot read (the Subtitles menu says so)
    v["unread"] = json!([{ "lang": "fre", "why": "bzip2 compression" }]);
    if WORDLESS.load(Ordering::SeqCst) {
        v["subs"] = json!([]);
        v["unread"] = json!([{ "lang": "eng", "why": "tx3g subtitles in a .mp4 file" }]);
        v["wordless"] = json!(true);
    }
    v
}

fn library() -> Value {
    let mut titles = serde_json::Map::new();
    for (n, name, year) in FILMS { titles.insert(id(n), title(n, "film", name, year, 1, n % 3 != 0)); }
    titles.insert(id(SHOW), title(SHOW, "show", "Severance", 2022, 12, true));
    let mut file: serde_json::Map<String, Value> = FILMS.iter().map(|(n, name, _)| (id(*n), video(200 + n, *n, None, None, name, Value::Null))).collect();
    let mut films: Vec<String> = FILMS.iter().map(|f| id(f.0)).collect();
    if let Some(f) = film() {
        titles.insert(id(FILM), title(FILM, "film", &f.name, f.year, 1, true));
        file.insert(id(FILM), film_video(f));
        films.insert(0, id(FILM));
    }
    let gone = TRASHED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for t in &gone { titles.remove(t); file.remove(t); }
    films.retain(|t| !gone.contains(t));
    let ep = episodes().into_iter().find(|e| e["place"]["started"] == true).unwrap_or_default();
    // part-way watched, newest first, as Continue watching is (library.rs)
    let mut going: Vec<(i64, Value)> = file.values().filter(|v| v["place"]["started"] == true).map(|v| (v["place"]["when"].as_i64().unwrap_or(0), json!({ "title": v["title"], "video": v }))).collect();
    if !ep.is_null() { going.push((ep["place"]["when"].as_i64().unwrap_or(0), json!({ "title": id(SHOW), "video": ep.clone() }))); }
    going.sort_by_key(|a| std::cmp::Reverse(a.0));
    let (volume, muted) = *SOUND.lock().unwrap_or_else(|e| e.into_inner());
    json!({ "token": "walk", "titles": titles, "continuing": going.into_iter().map(|g| g.1).collect::<Vec<_>>(),
        "recent": films.clone(), "shows": [id(SHOW)], "films": films,
        "listed": [], "next": { id(SHOW): ep }, "film": file, "credit": true, "converts": film().is_some(),
        "sound": { "volume": volume, "muted": muted, "language": SPOKEN.lock().unwrap_or_else(|e| e.into_inner()).clone() }, "subtitles": { "language": LANGUAGE.lock().unwrap_or_else(|e| e.into_inner()).clone(), "size": "" } })
}

// a library nobody has imported into, as the app answers it
fn empty() -> Value {
    json!({ "token": "walk", "titles": {}, "continuing": [], "recent": [], "shows": [], "films": [], "listed": [], "next": {}, "film": {},
        "credit": false, "converts": false, "space": { "shared": false, "ready": true, "read": true, "write": true } })
}

pub fn movies(action: &Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or("") {
        "open" | "refresh" => {
            std::thread::sleep(std::time::Duration::from_millis(OPEN_MS.load(Ordering::SeqCst)));
            if OPEN_FAILS.load(Ordering::SeqCst) { return Err("locked".into()); }
            let mut l = if EMPTY.load(Ordering::SeqCst) { empty() } else { library() };
            l["unread"] = json!(UNREAD.load(Ordering::SeqCst));
            l["gone"] = if GONE.load(Ordering::SeqCst) { json!(["Charade"]) } else { json!([]) };
            l["refused"] = if REFUSED.load(Ordering::SeqCst) { json!([{ "title": "Charade", "typed": "Charade in Paris", "room": false }]) } else { json!([]) };
            Ok(l)
        }
        // each library its own: a family's holds none of these
        "find" if !action["space"].is_null() => Ok(json!({ "hits": [] })),
        "find" => {
            let q = action["query"].as_str().unwrap_or_default().to_lowercase();
            let mut hits: Vec<Value> = library()["titles"].as_object().into_iter().flatten().map(|(_, t)| t)
                .filter(|t| t["name"].as_str().is_some_and(|n| n.to_lowercase().contains(&q)))
                .map(|t| json!({ "id": t["id"], "kind": t["kind"], "name": t["name"], "year": t["year"], "video": null })).collect();
            if q == "half loop" { hits.push(json!({ "id": id(SHOW), "kind": "show", "name": "Severance", "year": 2022, "video": { "id": episodes()[1]["id"], "season": 1, "episode": 2, "name": "Half Loop" } })); }
            Ok(json!({ "hits": hits }))
        }
        "named" => Ok(json!([{ "id": "v1", "title": library()["films"][0], "name": "Movies/Arrival (2016)/arrival.mkv", "size": 4_200_000_000u64, "time": 1_764_000_000 },
            { "id": "v2", "title": library()["shows"][0], "name": "Movies/Otters/Season 1/otters 1x02.mkv", "size": 900_000_000u64, "time": 1_764_100_000 }])),
        // TMDB away: slow, then refused
        "lookup" if TMDB_DOWN.load(Ordering::SeqCst) => {
            std::thread::sleep(std::time::Duration::from_millis(TMDB_MS));
            Err("movies: no TMDB token from the users service: 502".into())
        }
        "title" => {
            let l = library();
            if action["id"] == id(FILM) {
                if let Some(f) = film() {
                    let v = film_video(f);
                    return Ok(json!({ "title": l["titles"][id(FILM)], "seasons": [], "videos": [v.clone()], "next": v["id"] }));
                }
            }
            let t = l["titles"][action["id"].as_str().unwrap_or("")].clone();
            if t.is_null() { return Err("no such title".into()); }
            if t["kind"] == "show" {
                // episodes that came in as a show each, two of them of the same number
                let apart = if APART.load(Ordering::SeqCst) { json!([(1, "S01E01 Good News.mkv"), (2, "S01E02 Half Loop.mkv"), (2, "S01E02 Another.mkv")]
                    .iter().zip(301..).map(|((e, file), n)| json!({ "id": id(n), "season": 1, "episode": e, "file": file })).collect::<Vec<_>>()) } else { json!([]) };
                Ok(json!({ "title": t, "seasons": [1, 2], "videos": episodes(), "next": id(124), "apart": apart }))
            } else {
                let v = l["film"][t["id"].as_str().unwrap_or("")].clone();
                Ok(json!({ "title": t, "seasons": [], "videos": [v.clone()], "next": v["id"] }))
            }
        }
        // where the player stopped in the film, kept as the app keeps it
        // (Place::new: watched past 95%); the made-up titles' places stay as
        // made up (their eight-second sample is not their length)
        "place" => {
            let v = action["video"].as_str().ok_or("say which video")?.to_string();
            if v != id(200 + FILM) { return Ok(json!({ "ok": true, "download": [] })); }
            let at = action["at"].as_u64().and_then(|x| u32::try_from(x).ok()).ok_or("say where")?;
            let of = action["of"].as_u64().and_then(|x| u32::try_from(x).ok());
            let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            PLACES.lock().unwrap_or_else(|e| e.into_inner()).insert(v, Place::new(at, of, when, "the app on Linux"));
            Ok(json!({ "ok": true, "download": [] }))
        }
        "prefs" => {
            let mut s = SOUND.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(v) = action["volume"].as_u64() { s.0 = v.min(100) as u8; }
            if let Some(m) = action["muted"].as_bool() { s.1 = m; }
            if let Some(l) = action["sound"].as_str() { *SPOKEN.lock().unwrap_or_else(|e| e.into_inner()) = l.to_string(); }
            if let Some(l) = action["language"].as_str() { *LANGUAGE.lock().unwrap_or_else(|e| e.into_inner()) = l.to_string(); }
            Ok(json!({ "ok": true }))
        }
        "words" => {
            std::thread::sleep(std::time::Duration::from_millis(4500));
            let f = film().ok_or("no film")?;
            Ok(json!({ "read": f.subs.iter().map(|(l, t)| json!({ "lang": l, "vtt": t })).collect::<Vec<_>>(), "unread": [], "subs": [], "kept": false }))
        }
        "subtitle" => {
            let f = film().ok_or("no such video")?;
            let n = action["n"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("say which subtitle")?;
            let (lang, vtt) = f.subs.get(n).ok_or("no such subtitle")?;
            std::thread::sleep(std::time::Duration::from_millis(SUBTITLE_LAG.load(Ordering::SeqCst)));
            if SUBTITLE_REFUSED.load(Ordering::SeqCst) { return Err("storage is busy".into()); }
            Ok(json!({ "lang": lang, "vtt": vtt }))
        }
        "castFind" => Ok(json!({ "receivers": if TV.load(Ordering::SeqCst) { json!([{ "id": "tv1", "name": "Living room TV", "kind": "cast" }]) } else { json!([]) } })),
        // the made-up TV: it takes every order, and says what it was told
        "castStart" => {
            let mut tv = CAST.lock().unwrap_or_else(|e| e.into_inner());
            *tv = Some(json!({ "on": "Living room TV", "at": action["from"], "playing": true, "ended": false, "error": null, "sub": action["sub"], "burn": action["burn"] }));
            Ok(json!({ "ok": true }))
        }
        "castControl" => {
            let mut tv = CAST.lock().unwrap_or_else(|e| e.into_inner());
            let tv = tv.as_mut().ok_or("nothing is cast")?;
            match action["what"].as_str() {
                Some("play") => tv["playing"] = json!(true),
                Some("pause") => tv["playing"] = json!(false),
                Some("seek") => tv["at"] = action["at"].clone(),
                Some("subtitles") => { tv["sub"] = action["sub"].clone(); tv["burn"] = action["burn"].clone(); }
                _ => return Err("not a cast order".into()),
            }
            Ok(json!({ "ok": true }))
        }
        "castStop" => { *CAST.lock().unwrap_or_else(|e| e.into_inner()) = None; Ok(json!({ "ok": true })) }
        "castState" => Ok(CAST.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or(json!({ "on": null }))),
        // the film rewrapped by ffmpeg here, as the app does it
        "convert" => {
            let f = film().ok_or("no such video")?;
            ASKED.fetch_add(1, Ordering::SeqCst);
            // the answer comes a round trip later, a failure too
            std::thread::sleep(std::time::Duration::from_millis(RTT_MS.load(Ordering::SeqCst)));
            if CONVERT_FAILS.load(Ordering::SeqCst) > 0 { CONVERT_FAILS.fetch_sub(1, Ordering::SeqCst); return Err("the walk's conversion failed".into()); }
            let from = action["from"].as_f64().unwrap_or(0.0).max(0.0);
            let sound = action["sound"].as_u64().map_or(0, |n| n as u32);
            let copied = action["copy"].as_str().and_then(|how| commonty_app_movies::movies::copy_of(&f.tracks, how, sound));
            SOUNDTRACK.store(u64::from(sound), Ordering::SeqCst);
            let path = f.path.clone();
            let dies = CONVERT_DIES.load(Ordering::SeqCst);
            let read: commonty_movies_convert::serve::Ranges = std::sync::Arc::new(move |at, len| {
                if dies { return Err("the walk's film made unreadable".into()); }
                use std::io::{Read, Seek, SeekFrom};
                let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                file.take(len).read_to_end(&mut out).map_err(|e| e.to_string())?;
                Ok(out)
            });
            let target = commonty_movies_convert::plan::Target::for_link(12_000);
            let copy = copied.as_ref().map(|c| c.0).unwrap_or_default();
            let (pieces, stop) = commonty_app_movies::movies_convert::convert_here(f.size, f.container, read, target, from, copy, commonty_app_movies::movies_convert::Tracks { sound, burn: None })?;
            let session = sessions().keep(commonty_app_movies::movies_convert::Running::new(pieces, stop))?;
            LIVE.lock().unwrap_or_else(|e| e.into_inner()).insert(session.clone());
            held();
            let (mime, offset) = match &copied { Some((_, m)) => (m.clone(), 0.0), None => (commonty_movies_convert::plan::MIME.to_string(), from) };
            Ok(json!({ "session": session, "mime": mime, "from": from, "offset": offset, "on": "here", "copied": copied.is_some() }))
        }
        "together" => {
            APART.store(false, Ordering::SeqCst);
            if action["name"] != "Severance" || action["videos"] != json!([id(301), id(302)]) { return Err(format!("not what was chosen: {action}")); }
            Ok(json!({ "id": id(SHOW) }))
        }
        "trash" => {
            TRASHED.lock().unwrap_or_else(|e| e.into_inner()).push(action["id"].as_str().ok_or("which one")?.into());
            Ok(json!({ "ok": true }))
        }
        "restore" => {
            TRASHED.lock().unwrap_or_else(|e| e.into_inner()).retain(|t| action["id"] != t.as_str());
            Ok(json!({ "ok": true }))
        }
        "refusedSaid" => { REFUSED.store(false, Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "goneSaid" => { GONE.store(false, Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "trashed" => Ok(json!({ "titles": TRASHED.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .filter_map(|t| FILMS.iter().find(|f| id(f.0) == *t)).map(|(n, name, year)| json!({ "id": id(*n), "kind": "film", "name": name, "year": year, "trashed": 1_764_000_000 })).collect::<Vec<_>>() })),
        "walkFrame" => frame_psnr(action),
        // the conversions running now and the ones asked for in all
        "convertCounts" => Ok(json!({ "running": LIVE.lock().unwrap_or_else(|e| e.into_inner()).len(), "asked": ASKED.load(Ordering::SeqCst), "sound": SOUNDTRACK.load(Ordering::SeqCst) })),
        "convertStop" => {
            if let Some(s) = action["session"].as_str() { sessions().end(s); LIVE.lock().unwrap_or_else(|e| e.into_inner()).remove(s); }
            Ok(json!({ "ok": true }))
        }
        "importPick" | "importDropped" => { PICKED.store(true, Ordering::SeqCst); Ok(import_state()) }
        "importRun" => { PICKED.store(false, Ordering::SeqCst); ARRIVED.store(false, Ordering::SeqCst); *STARTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now()); Ok(json!({ "ok": true })) }
        "importState" => Ok(import_state()),
        _ => Ok(json!({ "ok": true })),
    }
}

fn sessions() -> std::sync::MutexGuard<'static, commonty_app_movies::movies_convert::Sessions> {
    static S: std::sync::LazyLock<std::sync::Mutex<commonty_app_movies::movies_convert::Sessions>> = std::sync::LazyLock::new(Default::default);
    S.lock().unwrap_or_else(|e| e.into_inner())
}

// While `convertHold` is on, no conversion answers and none sends a piece: the
// stream that plays ran on, and landed a jump meant to wait by itself
fn held() {
    let since = std::time::Instant::now();
    while CONVERT_HOLD.load(Ordering::SeqCst) && since.elapsed() < std::time::Duration::from_secs(20) { std::thread::sleep(std::time::Duration::from_millis(5)); }
}

/// A piece of the walk's conversion ("/walk/mc/<session>/<n>").
pub fn piece(path: &str) -> Result<Vec<u8>, String> {
    let mut parts = path.trim_start_matches('/').split('/');
    let (token, kind, session, n) = (parts.next(), parts.next(), parts.next().unwrap_or_default(), parts.next().and_then(|n| n.parse::<usize>().ok()).ok_or("no such piece")?);
    if token != Some("walk") || kind != Some("mc") { return Err("no such piece".into()); }
    let pieces = sessions().pieces(session)?;
    let p = commonty_app_movies::movies_convert::piece_of(&pieces, n)?;
    held();
    std::thread::sleep(std::time::Duration::from_millis(RTT_MS.load(Ordering::SeqCst)));
    if BOX_LINK.load(Ordering::SeqCst) { std::thread::sleep(std::time::Duration::from_micros(p.len() as u64 * 1_000_000 / BOX_LINK_BYTES_PER_S)); }
    Ok(p)
}

/// How far the picture the window shows (`gray`, its luma at `width` x
/// `height`, from the canvas's colours) is from the film's own frame at `at` seconds, decoded whole by
/// ffmpeg: the best PSNR of the frames around it, in dB (a picture decoded
/// without its keyframe is blocks and smears, well under 25 dB).
pub fn frame_psnr(action: &Value) -> Result<Value, String> {
    frame_psnr_of(&film().ok_or("no film")?.path, action)
}

/// The same against the film at `path` (livecheck.rs)
pub fn frame_psnr_of(path: &std::path::Path, action: &Value) -> Result<Value, String> {
    use base64::Engine;
    let gray = base64::engine::general_purpose::STANDARD.decode(action["gray"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
    let (w, h) = (action["width"].as_u64().ok_or("width")? as usize, action["height"].as_u64().ok_or("height")? as usize);
    let at = action["at"].as_f64().ok_or("at")?;
    if gray.len() != w * h { return Err("not a picture of that size".into()); }
    let mut best = 0f64;
    let mut best_k = 0i32;
    let mut times = Vec::new();
    for k in -3i32..=3 {
        let t = (at + f64::from(k) / 24.0).max(0.0);
        let out = std::process::Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-ss", &format!("{t:.4}")]).arg("-i").arg(path)
            .args(["-frames:v", "1", "-vf", &format!("scale={w}:{h}"), "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"]).output().map_err(|e| e.to_string())?;
        if out.stdout.len() != gray.len() * 3 { continue; }
        // its luma as the page takes it from the canvas's colours
        let luma: Vec<u8> = out.stdout.as_chunks::<3>().0.iter().map(|p| (0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])).round() as u8).collect();
        let mse = luma.iter().zip(&gray).map(|(a, b)| { let d = f64::from(*a) - f64::from(*b); d * d }).sum::<f64>() / gray.len() as f64;
        let psnr = if mse == 0.0 { 99.0 } else { 10.0 * (255.0 * 255.0 / mse).log10() };
        times.push(format!("{t:.3}:{psnr:.1}"));
        if psnr > best { best = psnr; best_k = k; }
    }
    // `frame`: which of them matched best, in frames from `at` (0 is the
    // picture that belongs at that time)
    Ok(json!({ "psnr": best, "frame": best_k, "tried": times.join(" ") }))
}
