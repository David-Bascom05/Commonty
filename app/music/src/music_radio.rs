//! Internet radio (music.md, Sources beyond the library): stations from the
//! Radio Browser directory, searched by the words typed (only those are
//! sent) and played from the station's own stream, forward only. The
//! stations of the last search are kept so a station is played by its id,
//! never by an address the window sends.
use crate::music_podcast::{self, Feeds};
use commonty_music_core::entry::TrackRef;
use commonty_music_core::radio::{self, Station};
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};

/// The directory's servers (it is spread over several; the first that answers is used).
pub(crate) const SERVERS: [&str; 3] = ["https://de1.api.radio-browser.info", "https://nl1.api.radio-browser.info", "https://at1.api.radio-browser.info"];

/// Locked: the stations of the last search are let go with the rest
pub(crate) fn forget() {
    found().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

fn found() -> &'static Mutex<Vec<Station>> {
    static F: OnceLock<Mutex<Vec<Station>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

fn station_json(s: &Station) -> Value { json!({ "id": s.id, "name": s.name, "codec": s.codec, "kbps": s.kbps, "country": s.country, "tags": s.tags }) }

pub(crate) fn search(web: &dyn Feeds, servers: &[&str], name: &str, tag: Option<&str>) -> Result<Value, String> {
    if name.trim().is_empty() && tag.is_none_or(|t| t.trim().is_empty()) { return Err("say what to search for".into()); }
    let mut last = "no directory server answered".to_string();
    for s in servers {
        match web.text(&radio::search_url(s, name, tag, 60)) {
            Ok(text) => {
                let v: Value = serde_json::from_str(&text).map_err(|_| "the directory did not answer as expected".to_string())?;
                let list = radio::take_stations(&v);
                let out = json!({ "stations": list.iter().map(station_json).collect::<Vec<_>>() });
                *found().lock().unwrap_or_else(|e| e.into_inner()) = list;
                return Ok(out);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// A station of the last search made ready to play. Nothing is asked of it until it plays.
pub(crate) fn prepare(id: &str, allow_local: bool) -> Result<TrackRef, String> {
    let st = found().lock().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.id == id).cloned().ok_or("that station is not in the last search")?;
    let mime = match st.codec.as_str() { "aac" | "aac+" => "audio/aac", "ogg" | "vorbis" => "audio/ogg", _ => "audio/mpeg" };
    music_podcast::register_station(&st.name, Some(mime), &st.stream, allow_local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Table(BTreeMap<&'static str, String>);
    impl Feeds for Table {
        fn text(&self, url: &str) -> Result<String, String> { self.0.iter().find(|(k, _)| url.starts_with(*k)).map(|(_, v)| v.clone()).ok_or_else(|| "down".into()) }
    }

    #[test]
    fn stations_are_searched_by_the_words_the_first_server_that_answers_and_played_by_id_only() {
        let answer = r#"[{"stationuuid":"u1","name":"Harbour FM","url_resolved":"https://s.example/h.mp3","codec":"MP3","bitrate":128,"lastcheckok":1},
            {"stationuuid":"u2","name":"Dead","url_resolved":"https://s.example/d.mp3","lastcheckok":0},
            {"stationuuid":"u3","name":"Local","url_resolved":"http://127.0.0.1:9/x.mp3","lastcheckok":1}]"#;
        let web = Table([("https://nl1.api.radio-browser.info", answer.to_string())].into());
        let v = search(&web, &SERVERS, " harbour ", None).unwrap();
        assert_eq!(v["stations"].as_array().unwrap().len(), 2, "the broken one is left out");
        assert_eq!(v["stations"][0]["name"], "Harbour FM");
        assert!(search(&web, &SERVERS, "", None).is_err());
        assert!(search(&Table(Default::default()), &SERVERS, "x", None).is_err(), "no server answered");
        // an id from the last search plays; an address is not an id
        assert!(prepare("u1", false).is_ok());
        assert!(prepare("https://evil.example/x.mp3", false).is_err());
        // a station on this computer's network is registered but refused when it is opened
        let r = prepare("u3", false).unwrap();
        let item = music_podcast::item(&r).expect("a registered station has an item");
        let e = item.original.live().expect("live").err().expect("refused");
        assert!(e.to_string().contains("own network"), "{e}");
    }
}
