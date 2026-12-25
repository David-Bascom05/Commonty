// The walk's Music library, made up: two albums, a playlist and five songs,
// no covers (every picture is the drawn card), a player that plays nothing
// and says where it is (what the real player says, music.rs `status_json`)
use serde_json::{json, Value};
use std::sync::Mutex;

const SONGS: [(&str, &str, &str, &str, u64, bool); 5] = [
    ("s1", "Harbour Lights", "The Low Tide Choir", "Night Ferry", 232_000, true),
    ("s2", "Rope and Rail", "The Low Tide Choir", "Night Ferry", 250_000, false),
    ("s3", "The Fog Rolls In", "The Low Tide Choir", "Night Ferry", 211_000, false),
    ("s4", "Small Hours", "Theo Brandt Trio", "Small Hours", 301_000, false),
    ("s5", "Late Tram", "Theo Brandt Trio", "Small Hours", 199_000, false),
];

// the player: its queue, where it is, whether it plays
static PLAYER: Mutex<Option<(Vec<String>, usize, bool)>> = Mutex::new(None);

// what the person did by hand: the songs in Trash, the playlists (id, name,
// songs; deleted ones kept as such), the stars, how loud
type Lists = Vec<(String, String, Vec<String>, bool)>;
static TRASH: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LISTS: Mutex<Option<Lists>> = Mutex::new(None);
static STARS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static VOLUME: Mutex<u64> = Mutex::new(100);

fn lists() -> std::sync::MutexGuard<'static, Option<Lists>> {
    let mut g = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| vec![("p1".into(), "Sunday morning".into(), vec!["s1".into(), "s4".into()], false)]);
    g
}

fn library() -> Value {
    let trash = TRASH.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let here = |id: &str| !trash.iter().any(|t| t == id);
    let songs: Vec<Value> = SONGS.iter().enumerate().filter(|(_, s)| here(s.0)).map(|(i, (id, title, artist, album, ms, lyrics))|
        json!({ "id": id, "title": title, "artist": artist, "album": album, "ms": ms, "art": null, "lyrics": lyrics, "added": 100 + i })).collect();
    let ms = |ids: &[&str]| -> u64 { SONGS.iter().filter(|s| ids.contains(&s.0)).map(|s| s.4).sum() };
    let kept = |ids: &[&'static str]| -> Vec<&'static str> { ids.iter().copied().filter(|i| here(i)).collect() };
    let (a1, a2) = (kept(&["s1", "s2", "s3"]), kept(&["s4", "s5"]));
    let albums: Vec<Value> = [("a1", "Night Ferry", "The Low Tide Choir", 2019, a1.clone(), 102), ("a2", "Small Hours", "Theo Brandt Trio", 2021, a2.clone(), 104)].into_iter()
        .filter(|a| !a.4.is_empty()).map(|(id, title, artist, year, tracks, added)| json!({ "id": id, "title": title, "artist": artist, "year": year, "art": null, "ms": ms(&tracks), "tracks": tracks, "added": added })).collect();
    let artists: Vec<Value> = [("n:low", "The Low Tide Choir", a1), ("n:theo", "Theo Brandt Trio", a2)].into_iter()
        .filter(|a| !a.2.is_empty()).map(|(id, name, tracks)| json!({ "id": id, "name": name, "albums": 1, "tracks": tracks })).collect();
    let playlists: Vec<Value> = lists().as_ref().unwrap().iter().filter(|p| !p.3).map(|p| json!({ "id": p.0, "name": p.1, "tracks": p.2 })).collect();
    json!({
        "token": "walk",
        "songs": songs,
        "albums": albums,
        "artists": artists,
        "playlists": playlists,
        "stars": STARS.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        "loose": [], "trash": trash.len(),
        "import": { "running": false, "done": 0, "total": 0, "added": 0, "failed": [] },
        "player": status(),
    })
}

fn status() -> Value {
    match PLAYER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        None => Value::Null,
        Some((queue, at, playing)) => json!({
            "track": queue.get(*at), "at": at, "ms": 41_000, "length": 232_000, "playing": playing, "locked": false,
            "shuffle": false, "repeat": "off", "queue": queue, "order": (0..queue.len()).collect::<Vec<_>>(), "error": null,
            "volume": *VOLUME.lock().unwrap_or_else(|e| e.into_inner()),
        }),
    }
}

pub fn music(action: &Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or("") {
        "open" => Ok(library()),
        "refresh" => Ok(json!({ "ok": true })),
        "remove" | "restore" => {
            let ids: Vec<String> = action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
            let mut t = TRASH.lock().unwrap_or_else(|e| e.into_inner());
            t.retain(|x| !ids.contains(x));
            if action["do"] == "remove" { t.extend(ids); }
            Ok(json!({ "ok": true, "failed": [] }))
        }
        "playlistSet" => {
            let id = action["id"].as_str().ok_or("no id")?.to_string();
            let tracks: Vec<String> = action["tracks"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let name = action["name"].as_str().unwrap_or_default().trim().to_string();
            if name.is_empty() { return Err("name the playlist".into()); }
            let mut l = lists();
            let l = l.as_mut().unwrap();
            let entry = (id.clone(), name, tracks, action["deleted"].as_bool().unwrap_or(false));
            match l.iter_mut().find(|p| p.0 == id) { Some(p) => *p = entry, None => l.push(entry) }
            Ok(json!({ "id": id }))
        }
        "star" => {
            let key = format!("{}:{}", match action["kind"].as_str() { Some("track") => "t", Some("album") => "al", Some("artist") => "ar", _ => return Err("not something to star".into()) }, action["id"].as_str().ok_or("no id")?);
            let mut s = STARS.lock().unwrap_or_else(|e| e.into_inner());
            s.retain(|x| *x != key);
            if action["on"].as_bool().unwrap_or(false) { s.push(key); }
            Ok(json!({ "ok": true }))
        }
        "status" => Ok(status()),
        "importState" => Ok(library()["import"].clone()),
        "importPick" => Ok(library()["import"].clone()),
        "play" => {
            let queue: Vec<String> = action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
            let start = action["start"].as_u64().unwrap_or(0) as usize;
            if queue.is_empty() { return Err("nothing is queued".into()); }
            *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some((queue, start, true));
            Ok(status())
        }
        "control" => {
            if action["op"] == "volume" { *VOLUME.lock().unwrap_or_else(|e| e.into_inner()) = action["value"].as_u64().unwrap_or(100).min(100); }
            if let Some(p) = PLAYER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                match action["op"].as_str() {
                    Some("toggle") => p.2 = !p.2,
                    Some("play") => p.2 = true,
                    Some("pause") => p.2 = false,
                    Some("next") => p.1 = (p.1 + 1).min(p.0.len() - 1),
                    Some("previous") => p.1 = p.1.saturating_sub(1),
                    _ => {}
                }
            }
            Ok(status())
        }
        // what is kept here for offline: nothing, on the walk's device
        "downloads" => Ok(json!({ "groups": [], "bytes": 0, "cap": 10_737_418_240u64, "doing": null })),
        // what was listened to: one song played, and the year's recap of it
        "history" => Ok(json!({
            "paused": false,
            "recent": [{ "id": "s1", "title": "Harbour Lights", "artist": "The Low Tide Choir", "album": "Night Ferry", "ms": 232_000, "art": null, "lyrics": true, "added": 100 }],
            "most": [{ "id": "s1", "title": "Harbour Lights", "artist": "The Low Tide Choir", "album": "Night Ferry", "ms": 232_000, "art": null, "lyrics": true, "added": 100, "plays": 3 }],
            "recap": { "year": 2026, "plays": 3, "minutes": 11, "days": 2, "tracks": [], "artists": [{ "name": "The Low Tide Choir", "plays": 3 }], "albums": [{ "name": "Night Ferry", "plays": 3 }], "genres": [] },
        })),
        "lyrics" => Ok(json!({ "plain": null, "synced": [[0, "We left at dusk"], [30_000, "The ferry lights were low"]] })),
        // the server is off on the walk's device
        "subsonic" => Ok(json!({ "supported": true, "on": false, "trust": [], "hasCertificate": false })),
        "lookup" | "lookupState" => Ok(json!({ "running": false, "lyrics": 0, "covers": 0, "asked": 0 })),
        "podcasts" => Ok(json!({ "feeds": [] })),
        "prefs" => Ok(json!({ "smallCopies": true, "lookups": action["lookups"].as_bool().unwrap_or(false), "songs": SONGS.len(), "trash": 0 })),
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
        assert!(music(&json!({ "do": "nonsense" })).is_err());
    }
}
