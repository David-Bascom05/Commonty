// The walk's Music library, made up: two albums, a playlist and five songs,
// no covers (every picture is the drawn card), a player that plays nothing
// and says where it is (what the real player says, music.rs `status_json`)
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

const SONGS: [(&str, &str, &str, &str, u64, bool); 5] = [
    ("s1", "Harbour Lights", "The Low Tide Choir", "Night Ferry", 232_000, true),
    ("s2", "Rope and Rail", "The Low Tide Choir", "Night Ferry", 250_000, false),
    ("s3", "The Fog Rolls In", "The Low Tide Choir", "Night Ferry", 211_000, false),
    ("s4", "Small Hours", "Theo Brandt Trio", "Small Hours", 301_000, false),
    ("s5", "Late Tram", "Theo Brandt Trio", "Small Hours", 199_000, false),
];

// the player: its queue, where it is, whether it plays
// how far the song is, moved by a jump alone
static PLACE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(41_000);
static PLAYER: Mutex<Option<(Vec<String>, usize, bool)>> = Mutex::new(None);


// a library with nothing in it, until songs are added (`musicEmpty`)
static EMPTY: AtomicBool = AtomicBool::new(false);
// off the network with no row kept (`musicOffline`)
static OFFLINE: AtomicBool = AtomicBool::new(false);
// how much of Home has come (`musicComing`): 0 nothing yet, 1 its first row, 2 every row, 3 the songs
// too and nothing more on its way, 4 with a record played since, 5 with every row in another order
static COMING: AtomicU64 = AtomicU64::new(3);
// the searches made before, the newest first
static RECENT: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LOOKUPS: AtomicBool = AtomicBool::new(false);
// covers: 0 never asked, 1 no, 2 yes; and what the page last showed (`catalogueWarm`)
static COVERS: AtomicU64 = AtomicU64::new(0);
static SHOWN: Mutex<Value> = Mutex::new(Value::Null);
fn covers() -> Option<bool> { [None, Some(false), Some(true)][COVERS.load(Ordering::SeqCst) as usize % 3] }

pub fn set(value: &Value) {
    if let Some(on) = value["musicEmpty"].as_bool() {
        EMPTY.store(on, Ordering::SeqCst);
        if on { LISTS.lock().unwrap_or_else(|e| e.into_inner()).0.retain(|p| p["fresh"] != true); }
        // nothing plays in a library with nothing in it
        if on { *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = None; }
    }
    if let Some(n) = value["musicComing"].as_u64() { COMING.store(n, Ordering::SeqCst); }
    if let Some(on) = value["musicOffline"].as_bool() {
        OFFLINE.store(on, Ordering::SeqCst);
    }
    // a playlist longer than the window, and two records saved, with covers
    if value["musicLong"] == true {
        let mut lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
        lists.0.retain(|p| p["id"] != "long");
        lists.0.push(json!({ "id": "long", "name": "Long evening", "tracks": (0..60).map(|i| SONGS[i % SONGS.len()].0).collect::<Vec<_>>(), "folder": null }));
        *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = vec![0, 1];
    }
    // a playlist of as many songs as said, none with 0
    if let Some(n) = value["musicMany"].as_u64() {
        let mut lists = LISTS.lock().unwrap_or_else(|e| e.into_inner());
        lists.0.retain(|p| p["id"] != "many");
        if n > 0 { lists.0.push(json!({ "id": "many", "name": "Everything", "tracks": (0..n as usize).map(|i| SONGS[i % SONGS.len()].0).collect::<Vec<_>>(), "folder": null })); }
    }
    // a record saved on another device
    if let Some(i) = value["musicElsewhere"].as_u64() {
        SAVED.lock().unwrap_or_else(|e| e.into_inner()).push(i as usize);
    }
}

// the catalogues' records, made up as the library is
const RECORDS: [(&str, &str); 8] = [("Rooftop Arithmetic", "Kite Assembly"), ("Letters to a Lighthouse", "Paper Tides"), ("Mango Season", "Tamarind Club"), ("Relay", "Juno Static"),
    ("Fence Line", "Copper Fields"), ("Snow on the Antenna", "Polar Post"), ("Kitchen Radio", "Otis Vale"), ("Half Past Blue", "Ines Marlow")];
fn record(i: usize) -> Value {
    let (title, by) = RECORDS[i % RECORDS.len()];
    json!({ "kind": "album", "source": "made", "id": format!("r{i}"), "title": title, "by": by, "art": (i % 4 != 3).then(|| format!("mr/made/r{i}")), "licence": "CC BY", "link": format!("https://example.org/r{i}") })
}
fn at(id: &Value) -> Result<usize, String> { id.as_str().and_then(|s| s.strip_prefix('r')).and_then(|n| n.parse().ok()).filter(|n| *n < RECORDS.len()).ok_or_else(|| "that is not there any more".into()) }
fn record_songs(i: usize) -> Vec<Value> { (1..=4).map(|n| json!({ "id": format!("{n}.mp3"), "title": format!("{} {n}", ["Morning", "Noon", "Dusk", "Night"][(i + n) % 4]), "by": RECORDS[i].1, "seconds": 150 + n * 20 })).collect() }

// a song of a record, as the player's queue holds it: "r3/2.mp3"
fn look(id: &str) -> Option<Value> {
    if let Some(s) = streamed(id) { return Some(s); }
    let (r, song) = id.split_once('/')?;
    let i = at(&json!(r)).ok()?;
    let s = record_songs(i).into_iter().find(|s| s["id"] == song)?;
    Some(json!({ "title": s["title"], "show": s["by"], "feed": "", "episode": "", "art": record(i)["art"], "record": { "source": "made", "id": r, "song": song, "title": RECORDS[i].0, "by": RECORDS[i].1 } }))
}

// the records' songs the playlists name, as the app gives them beside the library's
fn free(lists: &[Value]) -> Vec<Value> {
    let named: std::collections::BTreeSet<&str> = lists.iter().flat_map(|p| p["tracks"].as_array().into_iter().flatten()).filter_map(Value::as_str).filter(|t| t.contains('/')).collect();
    named.into_iter().filter_map(|key| {
        let (_, id) = key.split_once('/')?;
        let (r, song) = id.split_once('/')?;
        let i = at(&json!(r)).ok()?;
        let s = record_songs(i).into_iter().find(|s| s["id"] == song)?;
        Some(json!({ "id": key, "title": s["title"], "artist": s["by"], "album": RECORDS[i].0, "ms": s["seconds"].as_u64().map(|s| s * 1000), "art": record(i)["art"], "song": song, "record": record(i) }))
    }).collect()
}

// the playlists and the folders, as the walk leaves them
static LISTS: LazyLock<Mutex<(Vec<Value>, Vec<Value>)>> = LazyLock::new(|| Mutex::new((vec![json!({ "id": "p1", "name": "Sunday morning", "tracks": ["s1", "s4"], "folder": null })], vec![])));
fn change(action: &Value) -> Result<Value, String> {
    let mut both = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    let (lists, folders) = &mut *both;
    let id = action["id"].clone();
    if action["op"] == "new" {
        let id = format!("p{}", lists.len() + 1);
        lists.push(json!({ "id": id, "name": action["name"], "tracks": action["tracks"], "folder": action["folder"], "fresh": EMPTY.load(Ordering::SeqCst) }));
        return Ok(json!({ "id": id }));
    }
    if action["op"] == "newFolder" {
        let id = format!("f{}", folders.len() + 1);
        folders.push(json!({ "id": id, "name": action["name"] }));
        return Ok(json!({ "id": id }));
    }
    if action["op"] == "removeFolder" {
        folders.retain(|f| f["id"] != id);
        for p in lists.iter_mut().filter(|p| p["folder"] == id) { p["folder"] = Value::Null; }
        return Ok(json!({ "id": id }));
    }
    if action["op"] == "remove" { lists.retain(|p| p["id"] != id); return Ok(json!({ "id": id })); }
    let p = lists.iter_mut().find(|p| p["id"] == id).ok_or("that playlist is not there any more")?;
    let tracks = p["tracks"].as_array_mut().ok_or("no songs")?;
    match action["op"].as_str() {
        Some("add") => tracks.extend(action["tracks"].as_array().ok_or("no songs")?.iter().cloned()),
        Some("take") => {
            let at = action["at"].as_u64().ok_or("no place")? as usize;
            // the same song nearest to its place, as the app does
            if let Some(at) = (0..tracks.len()).filter(|i| tracks[*i] == action["song"]).min_by_key(|i| i.abs_diff(at)) { tracks.remove(at); }
        }
        Some("move") => {
            let (at, to) = (action["at"].as_u64().ok_or("no place")? as usize, action["to"].as_u64().ok_or("no place")? as usize);
            if tracks.get(at) != Some(&action["song"]) { return Err("not the song that stood there".into()); }
            let t = tracks.remove(at);
            tracks.insert(to.min(tracks.len()), t);
        }
        Some("rename") => p["name"] = action["name"].clone(),
        Some("place") => p["folder"] = action["folder"].clone(),
        _ => return Err("not something Music does".into()),
    }
    Ok(json!({ "id": id }))
}

// the records saved, the newest first
static SAVED: Mutex<Vec<usize>> = Mutex::new(vec![]);
// shuffle and repeat, as the walk leaves them
static ORDER: LazyLock<Mutex<(bool, String)>> = LazyLock::new(|| Mutex::new((false, "off".into())));

// this device's sound, and the sleep timer
static SOUND: Mutex<Value> = Mutex::new(Value::Null);
static SLEEP: Mutex<Value> = Mutex::new(Value::Null);
// where what plays was started from
static FROM: Mutex<Value> = Mutex::new(Value::Null);
// whether what plays is a radio or the mix
static RADIO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// what streams: an item of the Archive, a server's album and a podcast
const FILES: [(&str, &str); 3] = [("t1.mp3", "Morning crossing"), ("t2.mp3", "Fog at the pier"), ("t3.mp3", "Last boat")];
const SERVED: [(&str, &str); 3] = [("1", "Mud"), ("2", "Reeds at low tide"), ("3", "Slack water")];
const FEED: &str = "https://field.example/feed";
const EPISODES: [(&str, &str, u64, u64); 2] = [("g1", "Marsh at dawn", 1_780_000_000, 1800), ("g2", "Rain on tin", 1_779_000_000, 1500)];
fn served() -> Vec<Value> {
    SERVED.iter().enumerate().map(|(i, (id, title))| json!({ "id": id, "title": title, "artist": "The Estuary", "album": "Low Water", "albumId": "a", "track": i + 1, "seconds": 200, "cover": "al-a" })).collect()
}
// the podcast is not followed any more
static UNFOLLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// what of these is in the queue, by the ids there
static STREAMS: Mutex<Vec<Value>> = Mutex::new(vec![]);
fn stream(all: Vec<Value>, at: usize) -> Result<Value, String> {
    let ids = (0..all.len()).map(|i| format!("stream{i}")).collect();
    *STREAMS.lock().unwrap_or_else(|e| e.into_inner()) = all;
    RADIO.store(false, Ordering::SeqCst);
    *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some((ids, at, true));
    Ok(status())
}
fn streamed(id: &str) -> Option<Value> { STREAMS.lock().unwrap_or_else(|e| e.into_inner()).get(id.strip_prefix("stream")?.parse::<usize>().ok()?).cloned() }

// whether the one server was removed
static NO_SERVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// the songs in Trash
static TRASH: Mutex<Vec<String>> = Mutex::new(vec![]);

fn library() -> Value {
    let gone = TRASH.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let here = |ids: &[&str]| ids.iter().filter(|id| !gone.iter().any(|g| g == *id)).map(|id| id.to_string()).collect::<Vec<_>>();
    if EMPTY.load(Ordering::SeqCst) {
        // nothing of one's own: the playlists made since of the records' songs alone
        let lists: Vec<Value> = LISTS.lock().unwrap_or_else(|e| e.into_inner()).0.iter().filter(|p| p["fresh"] == true).cloned().collect();
        return json!({ "token": "walk", "songs": [], "albums": [], "artists": [], "free": free(&lists), "playlists": lists, "loose": [], "trash": 0,
            "import": { "running": false, "done": 0, "total": 0, "added": 0, "failed": [] }, "player": status() });
    }
    let songs: Vec<Value> = SONGS.iter().enumerate().filter(|(_, s)| !here(&[s.0]).is_empty()).map(|(i, (id, title, artist, album, ms, lyrics))|
        json!({ "id": id, "title": title, "artist": artist, "album": album, "ms": ms, "art": (*album == "Small Hours").then_some("mr/made/r5"), "lyrics": lyrics, "added": 100 + i })).collect();
    json!({
        "token": "walk",
        "covers": covers(),
        "listened": true,
        "songs": songs,
        "free": free(&LISTS.lock().unwrap_or_else(|e| e.into_inner()).0),
        "albums": [
            { "id": "a1", "title": "Night Ferry", "artist": "The Low Tide Choir", "year": 2019, "art": null, "ms": 693_000, "tracks": here(&["s1", "s2", "s3"]), "added": 102 },
            { "id": "a2", "title": "Small Hours", "artist": "Theo Brandt Trio", "year": 2021, "art": "mr/made/r5", "ms": 500_000, "tracks": here(&["s4", "s5"]), "added": 104 },
        ],
        "artists": [
            { "id": "n:low", "name": "The Low Tide Choir", "albums": 1, "tracks": here(&["s1", "s2", "s3"]) },
            { "id": "n:theo", "name": "Theo Brandt Trio", "albums": 1, "tracks": here(&["s4", "s5"]) },
        ],
        "playlists": LISTS.lock().unwrap_or_else(|e| e.into_inner()).0, "saved": SAVED.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|i| record(*i)).collect::<Vec<_>>(), "folders": LISTS.lock().unwrap_or_else(|e| e.into_inner()).1,
        "loose": [], "trash": gone.len(),
        "import": { "running": false, "done": 0, "total": 0, "added": 0, "failed": [] },
        "player": status(),
    })
}

fn status() -> Value {
    match PLAYER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        None => Value::Null,
        Some((queue, at, playing)) => json!({
            "podcast": queue.get(*at).and_then(|id| look(id)),
            "track": queue.get(*at), "at": at, "ms": PLACE.load(Ordering::SeqCst), "length": 232_000, "playing": playing, "speed": SOUND.lock().unwrap_or_else(|e| e.into_inner())["speed"].as_u64().unwrap_or(100), "locked": false, "radio": RADIO.load(Ordering::SeqCst), "from": *FROM.lock().unwrap_or_else(|e| e.into_inner()),
            "sleep": *SLEEP.lock().unwrap_or_else(|e| e.into_inner()),
            "shuffle": ORDER.lock().unwrap_or_else(|e| e.into_inner()).0, "repeat": ORDER.lock().unwrap_or_else(|e| e.into_inner()).1, "queue": queue, "order": (0..queue.len()).collect::<Vec<_>>(), "error": null,
        }),
    }
}

// a family's library, before and after it is started
static SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn family() -> Value {
    let on = STARTED.load(Ordering::SeqCst);
    let songs = if on { vec![json!({ "id": "f1", "title": "Kitchen Waltz", "artist": "Aunt Ida", "album": "Home tapes", "ms": 180_000, "art": null, "lyrics": false, "added": 90 })] } else { vec![] };
    json!({ "token": "walk", "songs": songs, "free": [], "albums": [], "artists": [], "playlists": [], "folders": [], "saved": [], "loose": [], "trash": 0,
        "import": { "running": false, "done": 0, "total": 0, "added": 0, "failed": [] }, "player": status(),
        "space": { "shared": true, "ready": on, "read": true, "write": on, "empties": on, "canSetUp": !on },
        "notSent": { "refused": if on && !SEEN.load(Ordering::SeqCst) { vec![json!({ "song": "Porch Light", "what": "trash" })] } else { vec![] }, "full": false } })
}

pub fn music(action: &Value) -> Result<Value, String> {
    if action["space"].is_string() {
        match action["do"].as_str() {
            Some("setUp") => { STARTED.store(true, Ordering::SeqCst); return Ok(family()); }
            Some("open") => return Ok(family()),
            Some("notSentSeen") => { SEEN.store(true, Ordering::SeqCst); return Ok(json!({ "ok": true })); }
            _ => {}
        }
    }
    if ["play", "cataloguePlay", "radio", "archivePlay", "serverPlay", "podcastPlay"].contains(&action["do"].as_str().unwrap_or("")) { *FROM.lock().unwrap_or_else(|e| e.into_inner()) = action["from"].clone(); }
    match action["do"].as_str().unwrap_or("") {
        "open" => Ok(library()),
        "refresh" => Ok(json!({ "ok": true })),
        "named" => Ok(json!([("s4", "01 First light.flac", 31_000_000u64), ("s5", "02 Small hours.flac", 999_960)].map(|(id, n, size)| json!({ "id": id, "album": "a2",
            "name": format!("Music/Theo Brandt Trio/Small Hours/{n}"), "size": size, "time": 1_764_000_000 })))),
        "remove" | "restore" => {
            let id = action["track"].as_str().ok_or("no track")?.to_string();
            let mut gone = TRASH.lock().unwrap_or_else(|e| e.into_inner());
            gone.retain(|g| *g != id);
            if action["do"] == "remove" { gone.push(id); }
            Ok(json!({ "ok": true }))
        }
        "emptyTrash" => {
            let ids: Vec<&str> = action["tracks"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).collect();
            TRASH.lock().unwrap_or_else(|e| e.into_inner()).retain(|g| !ids.contains(&g.as_str()));
            Ok(json!({ "gone": ids.len() }))
        }
        "trash" => {
            let gone = TRASH.lock().unwrap_or_else(|e| e.into_inner());
            Ok(json!({ "songs": SONGS.iter().filter(|s| gone.iter().any(|g| g == s.0)).map(|s| json!({ "id": s.0, "title": s.1, "artist": s.2, "art": null })).collect::<Vec<_>>() }))
        }
        "playlist" => change(action),
        // what was listened to: this month two of the library, over all a catalogue's song too
        "timesPlayed" => Ok(json!({ "s2": 4, "s1": 2 })),
        "listening" => {
            let ever = action["from"].is_null();
            let far = record_songs(0).remove(1);
            let id = format!("made/{}/{}", record(0)["id"].as_str().unwrap_or_default(), far["id"].as_str().unwrap_or_default());
            let named = json!({ "id": id, "title": far["title"], "artist": far["by"], "album": RECORDS[0].0, "ms": far["seconds"].as_u64().map(|s| s * 1000), "art": record(0)["art"], "song": far["id"], "record": record(0) });
            let mut tracks = vec![json!(["s2", 4]), json!(["s1", 2])];
            if ever { tracks.insert(0, json!([id, 9])); }
            Ok(json!({ "plays": if ever { 15 } else { 6 }, "minutes": if ever { 61 } else { 24 }, "days": 3, "tracks": tracks, "songs": if ever { vec![named] } else { vec![] },
                "artists": [["The Low Tide Choir", 6]], "albums": [["Night Ferry", 6]], "first": 1_700_000_000, "paused": false }))
        }
        "status" => Ok(status()),
        "importState" => Ok(library()["import"].clone()),
        // what was picked is in the library at once
        "importPick" => {
            EMPTY.store(false, Ordering::SeqCst);
            Ok(json!({ "running": true, "done": 0, "total": SONGS.len(), "added": 0, "failed": [] }))
        }
        "play" => {
            let queue: Vec<String> = action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(|t| t.as_str().map(|t| t.strip_prefix("made/").unwrap_or(t).to_string())).collect();
            let start = action["start"].as_u64().unwrap_or(0) as usize;
            if queue.is_empty() { return Err("nothing is queued".into()); }
            RADIO.store(false, Ordering::SeqCst);
            *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some((queue, start, true));
            Ok(status())
        }
        // the Internet Archive: two items, three files in the first; a picture and a warm-up answer at once
        "archiveSearch" => Ok(json!({ "items": [{ "id": "ferry-logs", "title": "Ferry logbooks", "creator": "Harbour archive" }, { "id": "tram-radio", "title": "Tram radio, 1962", "creator": "" }] })),
        "archiveItem" => {
            let files: Vec<Value> = FILES.iter().enumerate()
                .map(|(i, (n, t))| json!({ "name": n, "title": t, "track": i + 1, "seconds": 180, "format": "VBR MP3" })).collect();
            Ok(json!({ "item": { "id": action["id"], "title": "Ferry logbooks", "creator": "Harbour archive" }, "files": files }))
        }
        "archiveCover" => Ok(json!({ "name": format!("ia-{}", action["id"].as_str().unwrap_or_default()) })),
        // what was asked ahead, kept for a step to read (`tell`)
        "catalogueWarm" => {
            static ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
            let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
            if action["tell"] == true { return Ok(json!({ "asked": *asked, "shown": *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) })); }
            if action["shown"].is_array() { *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = action["shown"].clone(); return Ok(json!({ "ok": true })); }
            asked.push(if action["next"] == true { "next".into() } else { format!("{} {}", action["id"].as_str().unwrap_or_default(), action["song"].as_str().unwrap_or("first")) });
            Ok(json!({ "ok": true }))
        }
        "archiveWarm" => Ok(json!({ "ok": true })),
        "archivePlay" => {
            let (id, file) = (action["id"].as_str().unwrap_or_default(), action["file"].as_str().unwrap_or_default());
            let at = FILES.iter().position(|f| f.0 == file).ok_or("no such file")?;
            stream(FILES.iter().map(|(n, title)| json!({ "title": title, "show": "Harbour archive", "feed": "", "episode": "", "key": format!("archive\n{id}\n{n}"), "art": format!("ia-{id}") })).collect(), at)
        }
        "enqueue" => {
            let ids: Vec<String> = match action["id"].as_str() {
                Some(id) => (1..=3).map(|n| format!("{id}/{n}.mp3")).collect(),
                None => action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(|t| t.as_str().map(|t| t.strip_prefix("made/").unwrap_or(t).to_string())).collect(),
            };
            let mut player = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
            match player.as_mut() {
                Some(p) => { let at = if action["next"] == true { p.1 + 1 } else { p.0.len() }; p.0.splice(at..at, ids); }
                None => *player = Some((ids, 0, true)),
            }
            drop(player);
            Ok(status())
        }
        "control" if action["op"] == "volume" => Ok(json!({ "ok": true })),
        "control" => {
            PLACE.store(if action["op"] == "seek" { action["ms"].as_u64().unwrap_or(0) } else if action["op"] == "next" || action["op"] == "previous" { 41_000 } else { PLACE.load(Ordering::SeqCst) }, Ordering::SeqCst);
            if let Some(p) = PLAYER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                match action["op"].as_str() {
                    Some("toggle") => p.2 = !p.2,
                    Some("play") => p.2 = true,
                    Some("pause") => p.2 = false,
                    Some("next") => p.1 = (p.1 + 1).min(p.0.len() - 1),
                    Some("jump") => { p.1 = (action["at"].as_u64().unwrap_or(0) as usize).min(p.0.len() - 1); p.2 = true; }
                    Some("previous") => p.1 = p.1.saturating_sub(1),
                    Some(op @ ("take" | "move")) => {
                        let (at, id) = (action["at"].as_u64().unwrap_or(0) as usize, action["track"].as_str().unwrap_or_default());
                        if p.0.get(at).is_none_or(|x| x != id) { return Err(format!("{id} is not at {at}")); }
                        let song = p.0.remove(at);
                        if at < p.1 { p.1 -= 1; }
                        if op == "move" {
                            let to = action["to"].as_u64().unwrap_or(0) as usize;
                            p.0.insert(to, song);
                            if at == p.1 && to != at { p.1 = to; } else if to <= p.1 { p.1 += 1; }
                        }
                    }
                    _ => {}
                }
            }
            match action["op"].as_str() {
                Some("sleep") => *SLEEP.lock().unwrap_or_else(|e| e.into_inner()) = match (action["minutes"].as_u64(), action["at"].as_str()) {
                    (Some(m), _) => json!({ "left": m * 60_000 }),
                    (_, Some(at @ ("song" | "album"))) => json!({ "at": at }),
                    _ => Value::Null,
                },
                Some("shuffle") => ORDER.lock().unwrap_or_else(|e| e.into_inner()).0 = action["on"] == true,
                Some("repeat") => ORDER.lock().unwrap_or_else(|e| e.into_inner()).1 = action["mode"].as_str().unwrap_or("off").into(),
                _ => {}
            }
            Ok(status())
        }
        "lyrics" => Ok(json!({ "plain": null, "synced": [[0, "We left at dusk"], [30_000, "The ferry lights were low"]] })),
        // the server is off on the walk's device
        "subsonic" => Ok(json!({ "supported": true, "on": false, "trust": [], "hasCertificate": false })),
        "lookup" | "lookupState" => Ok(json!({ "running": false, "lyrics": 0, "covers": 0, "asked": 0 })),
        // a podcast and another server, each with its own picture
        "podcasts" => Ok(json!({ "feeds": if EMPTY.load(Ordering::SeqCst) || UNFOLLOWED.load(Ordering::SeqCst) { vec![] } else { vec![json!({ "feed": FEED, "title": "Field Notes" })] } })),
        "podcastShow" => Ok(json!({ "feed": FEED, "title": "Field Notes", "author": "Anna", "image": "https://field.example/a.png", "followed": !UNFOLLOWED.load(Ordering::SeqCst), "description": "Walks with a microphone.\n\nEvery other week Anna goes out before it is light.\nWhat she hears is here as it was, without a word over it, and at the end she says what sang.",
            "episodes": EPISODES.iter().map(|(id, title, at, seconds)| json!({ "id": id, "title": title, "published": at, "seconds": seconds, "about": "An hour at the edge of the reeds, from the first light on. Bitterns, a water rail, and the ferry's horn far off." })).collect::<Vec<_>>() })),
        "podcastEpisode" => {
            let (id, title, at, seconds) = EPISODES.iter().find(|e| action["episode"] == e.0).ok_or("no such episode")?;
            Ok(json!({ "feed": FEED, "title": "Field Notes", "image": "https://field.example/a.png", "episode": { "id": id, "title": title, "published": at, "seconds": seconds, "description": "An hour at the edge of the reeds.\n\n• Bitterns\n• A water rail" } }))
        }
        "podcastChapters" => Ok(json!({ "chapters": [{ "ms": 0, "title": "In the dark" }, { "ms": 60_000, "title": "The bitterns" }, { "ms": 150_000, "title": "What sang" }] })),
        "podcastFollow" | "podcastUnfollow" => { UNFOLLOWED.store(action["do"] == "podcastUnfollow", Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "podcastPlay" => {
            let (id, title, ..) = EPISODES.iter().find(|e| action["episode"] == e.0).ok_or("no such episode")?;
            stream(vec![json!({ "title": title, "show": "Field Notes", "feed": FEED, "episode": id, "key": "", "art": format!("pc:{FEED}") })], 0)
        }
        "podcastWarm" | "serverWarm" => Ok(json!({ "ok": true })),
        "serverPlay" => {
            let at = SERVED.iter().position(|s| action["song"] == s.0).ok_or("no such song")?;
            let all: Vec<Value> = SERVED.iter().map(|(id, title)| json!({ "title": title, "show": "The Estuary", "feed": "", "episode": "", "key": format!("v1\n{id}"), "art": "sv:v1\nal-a" })).collect();
            // one a search found is by itself
            if action["album"] == "" { stream(vec![all[at].clone()], 0) } else { stream(all, at) }
        }
        "podcastCover" => Ok(json!({ "name": "pc-field" })),
        "servers" => Ok(json!({ "servers": if EMPTY.load(Ordering::SeqCst) || NO_SERVER.load(Ordering::SeqCst) { vec![] } else { vec![json!({ "id": "v1", "name": "Attic", "http": false })] } })),
        "serverRemove" => { NO_SERVER.store(true, Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "serverBrowse" => Ok(json!({ "albums": [{ "id": "a", "name": "Low Water", "artist": "The Estuary", "cover": "al-a" }],
            "songs": if action["query"].as_str().unwrap_or("").is_empty() { vec![] } else { served() } })),
        "serverAlbum" => Ok(json!({ "album": { "id": "a", "name": "Low Water", "artist": "The Estuary", "cover": "al-a" }, "songs": served() })),
        "serverCover" => Ok(json!({ "name": format!("sv-{}", action["cover"].as_str().unwrap_or_default()) })),
        "catalogueHome" => {
            let row = |key: &str, title: &str, from: usize| json!({ "source": "made", "key": key, "title": title, "items": (0..RECORDS.len()).map(|i| record((i + from) % RECORDS.len())).collect::<Vec<_>>() });
            let come = COMING.load(Ordering::SeqCst);
            let mut songs: Vec<Value> = (0..if OFFLINE.load(Ordering::SeqCst) || come < 3 { 0 } else { 6 }).map(|i| { let mut s = record_songs(i).remove(1); s["found"] = record(i); s }).collect();
            let mut rows = if OFFLINE.load(Ordering::SeqCst) { vec![] } else { vec![row("popular", "Popular", 0), row("new", "New", 3), row("jazz", "Jazz", 5)] };
            if come > 4 { for r in &mut rows { if let Some(i) = r["items"].as_array_mut() { i.reverse(); } } }
            if come < 2 { rows.truncate(come as usize); }
            if come > 4 { songs.reverse(); }
            let played = if come > 3 { vec![record(4)] } else { vec![] };
            Ok(json!({ "played": played, "episodes": if EMPTY.load(Ordering::SeqCst) || UNFOLLOWED.load(Ordering::SeqCst) { vec![] } else { EPISODES.iter().map(|(id, title, at, seconds)| json!({ "feed": FEED, "show": "Field Notes", "image": "https://field.example/a.png", "id": id, "title": title, "published": at, "seconds": seconds })).collect::<Vec<_>>() }, "rows": rows, "songs": songs, "old": come < 3, "asking": come < 3, "again": OFFLINE.load(Ordering::SeqCst).then_some(1) }))
        }
        "catalogueSuggest" => {
            let words = action["words"].as_str().unwrap_or_default().trim().to_lowercase();
            if words.is_empty() { return Ok(json!({ "words": words, "recent": *RECENT.lock().unwrap_or_else(|e| e.into_inner()), "genres": [{ "source": "made", "key": "jazz", "title": "Jazz" }, { "source": "made", "key": "ambient", "title": "Ambient" }] })); }
            // a wrong letter forgiven, as the app does for every name
            let words = if words == "nigth" { "night".to_string() } else { words };
            let l = library();
            let name = |kind: &str, source: &str, v: &Value, by: &str| json!({ "kind": kind, "source": source, "id": v["id"], "title": v["title"], "by": v[by], "art": if source.is_empty() { &Value::Null } else { &v["art"] } });
            let mut names: Vec<Value> = l["albums"].as_array().into_iter().flatten().map(|a| name("album", "", a, "artist")).collect();
            names.extend(l["songs"].as_array().into_iter().flatten().map(|s| name("song", "", s, "artist")));
            names.extend((0..RECORDS.len()).map(|i| name("album", "made", &record(i), "by")));
            names.retain(|n| n["title"].as_str().is_some_and(|t| t.to_lowercase().contains(&words)));
            names.truncate(8);
            Ok(json!({ "words": words, "names": names }))
        }
        "catalogueSearch" => {
            let words = action["words"].as_str().unwrap_or_default().to_lowercase();
            let off = OFFLINE.load(Ordering::SeqCst);
            let items: Vec<Value> = (0..RECORDS.len()).map(record).filter(|r| !off && (r["title"].as_str().is_some_and(|t| t.to_lowercase().contains(&words)) || r["by"].as_str().is_some_and(|t| t.to_lowercase().contains(&words)))).collect();
            Ok(json!({ "source": "made", "words": action["words"], "turn": action["turn"], "items": items, "late": off }))
        }
        "catalogueRecent" => {
            let mut r = RECENT.lock().unwrap_or_else(|e| e.into_inner());
            let words = action["words"].as_str().unwrap_or_default().to_string();
            match action["op"].as_str() {
                Some("add") => { r.retain(|w| *w != words); r.insert(0, words); }
                Some("remove") => r.retain(|w| *w != words),
                Some("clear") => r.clear(),
                _ => return Err("not something Music does".into()),
            }
            Ok(json!({ "recent": *r }))
        }
        "catalogueRow" | "catalogueArtist" => Ok(json!({ "items": (0..RECORDS.len()).map(record).collect::<Vec<_>>(), "old": false })),
        "catalogueAlbum" => { let i = at(&action["id"])?; Ok(json!({ "found": record(i), "songs": record_songs(i), "old": false })) }
        "catalogueSave" => {
            let i = at(&action["id"])?;
            let mut s = SAVED.lock().unwrap_or_else(|e| e.into_inner());
            s.retain(|x| *x != i);
            if action["on"] == true { s.insert(0, i); }
            Ok(json!({ "ok": true }))
        }
        // the song pressed, then others of the library and of the records, as the app mixes them
        "radio" => {
            let first = match (action["track"].as_str(), action["id"].is_string()) {
                (Some(id), _) => id.to_string(),
                (_, true) => format!("{}/{}", action["id"].as_str().unwrap_or(""), action["song"].as_str().unwrap_or("1.mp3")),
                _ => "r4/2.mp3".into(),
            };
            RADIO.store(true, Ordering::SeqCst);
            *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some((vec![first, "r5/1.mp3".into(), "s4".into(), "r6/3.mp3".into()], 0, true));
            Ok(status())
        }
        "cataloguePlay" => {
            RADIO.store(false, Ordering::SeqCst);
            let i = at(&action["id"])?;
            let songs = record_songs(i);
            let start = songs.iter().position(|s| s["id"] == action["song"]).unwrap_or(0);
            *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some((songs.iter().map(|s| format!("r{i}/{}", s["id"].as_str().unwrap_or(""))).collect(), start, true));
            Ok(status())
        }
        "queued" => Ok(PLAYER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.0.iter().filter_map(|id| Some((id.clone(), look(id)?))).collect::<serde_json::Map<_, _>>()).unwrap_or_default().into()),
        "foldersView" => Ok(json!({ "folders": [{ "at": 0, "name": "Bandcamp" }, { "at": 1, "name": "CDs" }], "last": 1_797_000_000, "lastSent": 12, "running": false, "done": 12, "total": 12, "failed": [] })),
        "sound" => {
            let mut s = SOUND.lock().unwrap_or_else(|e| e.into_inner());
            if s.is_null() { *s = json!({ "fade": 0, "fadeMost": 12, "on": false, "bands": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], "hz": [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000], "most": 120 }); }
            for k in ["fade", "on", "bands", "speed"] { if !action[k].is_null() { s[k] = action[k].clone(); } }
            Ok(s.clone())
        }
        "prefs" => {
            if let Some(on) = action["lookups"].as_bool() { LOOKUPS.store(on, Ordering::SeqCst); }
            if let Some(on) = action["covers"].as_bool() { COVERS.store(1 + u64::from(on), Ordering::SeqCst); }
            Ok(json!({ "smallCopies": true, "lookups": LOOKUPS.load(Ordering::SeqCst), "covers": covers(), "folders": true, "songs": SONGS.len(), "trash": 3 }))
        }
        _ => Err("no such action".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_made_up_library_opens_and_plays() {
        let l = music(&json!({ "do": "open" })).unwrap();
        assert_eq!(l["songs"].as_array().unwrap().len(), 5);
        let s = music(&json!({ "do": "play", "tracks": ["s1", "s2"], "start": 1 })).unwrap();
        assert_eq!(s["track"], "s2");
        assert_eq!(music(&json!({ "do": "control", "op": "toggle" })).unwrap()["playing"], false);
        let s = music(&json!({ "do": "cataloguePlay", "source": "made", "id": "r3", "song": "2.mp3" })).unwrap();
        assert_eq!((s["podcast"]["record"]["id"].as_str(), s["at"].as_u64()), (Some("r3"), Some(1)));
        assert!(music(&json!({ "do": "catalogueAlbum", "id": "r99" })).is_err());
        assert!(music(&json!({ "do": "nonsense" })).is_err());
    }
}
