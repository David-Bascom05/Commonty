// The walk's Music library, made up: two albums, a playlist and five songs,
// no covers (every picture is the drawn card), a player that plays nothing
// and says where it is (what the real player says, music.rs `status_json`)
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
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

// a file of the Archive playing: its title, the key it was made ready under, whose, its picture
static ARCHIVE: Mutex<Option<(String, String, String, String)>> = Mutex::new(None);

// a library with nothing in it, until songs are added (`musicEmpty`)
static EMPTY: AtomicBool = AtomicBool::new(false);
static LOOKUPS: AtomicBool = AtomicBool::new(false);

pub fn set(value: &Value) {
    if let Some(on) = value["musicEmpty"].as_bool() {
        EMPTY.store(on, Ordering::SeqCst);
        // nothing plays in a library with nothing in it
        if on { *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = None; *ARCHIVE.lock().unwrap_or_else(|e| e.into_inner()) = None; }
    }
}

fn library() -> Value {
    if EMPTY.load(Ordering::SeqCst) {
        return json!({ "token": "walk", "songs": [], "albums": [], "artists": [], "playlists": [], "loose": [], "trash": 0,
            "import": { "running": false, "done": 0, "total": 0, "added": 0, "failed": [] }, "player": null });
    }
    let songs: Vec<Value> = SONGS.iter().enumerate().map(|(i, (id, title, artist, album, ms, lyrics))|
        json!({ "id": id, "title": title, "artist": artist, "album": album, "ms": ms, "art": null, "lyrics": lyrics, "added": 100 + i })).collect();
    json!({
        "token": "walk",
        "songs": songs,
        "albums": [
            { "id": "a1", "title": "Night Ferry", "artist": "The Low Tide Choir", "year": 2019, "art": null, "ms": 693_000, "tracks": ["s1", "s2", "s3"], "added": 102 },
            { "id": "a2", "title": "Small Hours", "artist": "Theo Brandt Trio", "year": 2021, "art": null, "ms": 500_000, "tracks": ["s4", "s5"], "added": 104 },
        ],
        "artists": [
            { "id": "n:low", "name": "The Low Tide Choir", "albums": 1, "tracks": ["s1", "s2", "s3"] },
            { "id": "n:theo", "name": "Theo Brandt Trio", "albums": 1, "tracks": ["s4", "s5"] },
        ],
        "playlists": [{ "id": "p1", "name": "Sunday morning", "tracks": ["s1", "s4"] }],
        "loose": [], "trash": 0,
        "import": { "running": false, "done": 0, "total": 0, "added": 0, "failed": [] },
        "player": status(),
    })
}

fn status() -> Value {
    match PLAYER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        None => Value::Null,
        Some((queue, at, playing)) => json!({
            "podcast": ARCHIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(title, key, show, art)| json!({ "title": title, "show": show, "feed": "", "episode": "", "key": key, "art": art })),
            "track": queue.get(*at), "at": at, "ms": 41_000, "length": 232_000, "playing": playing, "locked": false,
            "shuffle": false, "repeat": "off", "queue": queue, "order": (0..queue.len()).collect::<Vec<_>>(), "error": null,
        }),
    }
}

pub fn music(action: &Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or("") {
        "open" => Ok(library()),
        "refresh" | "remove" => Ok(json!({ "ok": true })),
        "status" => Ok(status()),
        "importState" => Ok(library()["import"].clone()),
        // what was picked is in the library at once
        "importPick" => {
            EMPTY.store(false, Ordering::SeqCst);
            Ok(json!({ "running": true, "done": 0, "total": SONGS.len(), "added": 0, "failed": [] }))
        }
        "play" => {
            let queue: Vec<String> = action["tracks"].as_array().ok_or("no tracks")?.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
            let start = action["start"].as_u64().unwrap_or(0) as usize;
            if queue.is_empty() { return Err("nothing is queued".into()); }
            *ARCHIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some((queue, start, true));
            Ok(status())
        }
        // the Internet Archive: two items, three files in the first; a picture and a warm-up answer at once
        "archiveSearch" => Ok(json!({ "items": [{ "id": "ferry-logs", "title": "Ferry logbooks", "creator": "Harbour archive" }, { "id": "tram-radio", "title": "Tram radio, 1962", "creator": "" }] })),
        "archiveItem" => {
            let files: Vec<Value> = [("t1.mp3", "Morning crossing"), ("t2.mp3", "Fog at the pier"), ("t3.mp3", "Last boat")].iter().enumerate()
                .map(|(i, (n, t))| json!({ "name": n, "title": t, "track": i + 1, "seconds": 180, "format": "VBR MP3" })).collect();
            Ok(json!({ "item": { "id": action["id"], "title": "Ferry logbooks", "creator": "Harbour archive" }, "files": files }))
        }
        "archiveCover" => Ok(json!({ "name": format!("ia-{}", action["id"].as_str().unwrap_or_default()) })),
        "archiveWarm" => Ok(json!({ "ok": true })),
        "archivePlay" => {
            let (id, file) = (action["id"].as_str().unwrap_or_default(), action["file"].as_str().unwrap_or_default());
            let title = match file { "t1.mp3" => "Morning crossing", "t2.mp3" => "Fog at the pier", _ => "Last boat" };
            *ARCHIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some((title.into(), format!("archive\n{id}\n{file}"), "Harbour archive".into(), format!("ia-{id}")));
            *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some((vec!["pending".into()], 0, true));
            Ok(status())
        }
        "control" => {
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
        "lyrics" => Ok(json!({ "plain": null, "synced": [[0, "We left at dusk"], [30_000, "The ferry lights were low"]] })),
        // the server is off on the walk's device
        "subsonic" => Ok(json!({ "supported": true, "on": false, "trust": [], "hasCertificate": false })),
        "lookup" | "lookupState" => Ok(json!({ "running": false, "lyrics": 0, "covers": 0, "asked": 0 })),
        "podcasts" => Ok(json!({ "feeds": [] })),
        "prefs" => {
            if let Some(on) = action["lookups"].as_bool() { LOOKUPS.store(on, Ordering::SeqCst); }
            Ok(json!({ "smallCopies": true, "lookups": LOOKUPS.load(Ordering::SeqCst), "songs": SONGS.len(), "trash": 0 }))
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
        assert!(music(&json!({ "do": "nonsense" })).is_err());
    }
}
