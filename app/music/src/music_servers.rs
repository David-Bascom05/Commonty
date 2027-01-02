//! Other OpenSubsonic servers as sources (music.md, Sources beyond the
//! library): the ones the person added (kept with their own records), their
//! albums browsed and searched, and a song played by ranges straight from
//! the server through the same range source podcasts use. Nothing of it
//! enters the library. The password is never sent (salted token), the
//! person named the server so an address on their own network is allowed,
//! and only ids the server gave are asked for, on that server.
use crate::music_podcast;
use crate::music_remote::Remote;
use commonty_music_core::entry::TrackRef;
use commonty_music_store::mine::Source;
use commonty_music_subsonic::client::{self, Album, Server, Song};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// How a server is asked: the app's is HTTP, a test's a table.
pub(crate) trait Ask {
    /// The answer to a request.
    fn get(&self, url: &str) -> Result<String, String>;
    /// A picture's bytes; not every table has them
    fn picture(&self, _url: &str) -> Result<Vec<u8>, String> { Err("no pictures here".into()) }
}

pub(crate) struct Web;
impl Ask for Web {
    fn get(&self, url: &str) -> Result<String, String> {
        String::from_utf8(self.picture(url)?).map_err(|_| "that server did not answer in text".to_string())
    }
    fn picture(&self, url: &str) -> Result<Vec<u8>, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).max_redirects(0).user_agent("Commonty").build().into();
        agent.get(url).call().map_err(|e| redact(&e.to_string())).and_then(|mut r| r.body_mut().with_config().limit(4 << 20).read_to_vec().map_err(|e| e.to_string()))
    }
}

/// An error text without the signed address it may quote: the token is not secret from the server
/// but is not for the screen either.
fn redact(e: &str) -> String {
    e.split_whitespace().map(|w| if w.contains("&t=") || w.contains("?u=") { "<the server's address>" } else { w }).collect::<Vec<_>>().join(" ")
}

fn salt() -> Result<String, String> { Ok(hex::encode(commonty_storage::crypto::random_bytes::<8>().map_err(|e| e.to_string())?)) }

pub(crate) fn server_of(s: &Source) -> Result<Server, String> { Server::new(&s.base, &s.user, &s.password) }

pub(crate) fn album_json(a: &Album) -> Value { json!({ "id": a.id, "name": a.name, "artist": a.artist, "year": a.year, "cover": a.cover }) }
pub(crate) fn song_json(s: &Song) -> Value { json!({ "id": s.id, "title": s.title, "artist": s.artist, "album": s.album, "track": s.track, "seconds": s.seconds, "suffix": s.suffix, "cover": s.cover }) }

/// A page of albums (newest first) or a search's.
pub(crate) fn browse(ask: &dyn Ask, srv: &Server, query: Option<&str>) -> Result<Value, String> {
    match query.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => {
            let (albums, songs) = client::search(&ask.get(&srv.url("search3", &salt()?, &[("query", &q.chars().take(100).collect::<String>()), ("albumCount", "40"), ("songCount", "40"), ("artistCount", "0")]))?)?;
            Ok(json!({ "albums": albums.iter().map(album_json).collect::<Vec<_>>(), "songs": songs.iter().map(song_json).collect::<Vec<_>>() }))
        }
        None => {
            let albums = client::albums(&ask.get(&srv.url("getAlbumList2", &salt()?, &[("type", "newest"), ("size", "60")]))?)?;
            Ok(json!({ "albums": albums.iter().map(album_json).collect::<Vec<_>>(), "songs": [] }))
        }
    }
}

pub(crate) fn album(ask: &dyn Ask, srv: &Server, id: &str) -> Result<Value, String> {
    let (a, songs) = client::album_songs(&ask.get(&srv.url("getAlbum", &salt()?, &[("id", id)]))?)?;
    Ok(json!({ "album": album_json(&a), "songs": songs.iter().map(song_json).collect::<Vec<_>>() }))
}

/// A cover of a server's, asked for at a card's size, fetched once and kept in
/// the sitting's memory: the name the window asks for it under.
pub(crate) fn cover(ask: &dyn Ask, hold: &dyn music_podcast::Ready, srv_id: &str, srv: &Server, id: &str) -> Result<String, String> {
    let name = format!("sv-{}", music_podcast::id_of(srv_id, id));
    if hold.picture(&name).is_some() { return Ok(name); }
    let bytes = ask.picture(&srv.cover(id, 500, &salt()?))?;
    if !crate::music_archive::is_picture(&bytes) { return Err("that is not a picture".into()); }
    hold.keep_picture(&name, Arc::new(bytes));
    Ok(name)
}

/// A song of a server made ready to play: its stream opened by ranges (the
/// server must do ranges), registered under an id the queue holds.
pub(crate) fn prepare(srv_id: &str, srv: &Server, song: &Song, show: &str, open: &dyn Fn(&str) -> std::io::Result<Remote>, ready: &dyn music_podcast::Ready) -> Result<(TrackRef, Arc<Remote>), String> {
    let remote = Arc::new(open(&srv.stream(&song.id, &salt()?)).map_err(|e| redact(&e.to_string()))?);
    let mime = match song.suffix.as_str() { "flac" => "audio/flac", "m4a" | "mp4" | "aac" => "audio/mp4", "ogg" | "opus" => "audio/ogg", "wav" => "audio/wav", _ => "audio/mpeg" };
    let id = music_podcast::register_stream(music_podcast::Playing {
        key: format!("{srv_id}\n{}", song.id), title: song.title.clone(), show: if song.artist.is_empty() { show } else { &song.artist }.into(), seconds: song.seconds, mime: Some(mime.into()), art: song.cover.as_ref().map(|c| format!("sv:{srv_id}\n{c}")), ..Default::default()
    }, remote.clone(), ready);
    Ok((TrackRef::new(music_podcast::SPACE, &id), remote))
}

/// Song `id` of album `album_id`, found by asking the server for the album; with no
/// `album_id` (a search found the song), by asking for the song.
pub(crate) fn song_of(ask: &dyn Ask, srv: &Server, album_id: &str, id: &str) -> Result<(Album, Song), String> {
    if album_id.is_empty() {
        let s = client::one_song(&ask.get(&srv.url("getSong", &salt()?, &[("id", id)]))?)?;
        if s.id != id { return Err("no such song".into()); }
        return Ok((Album { id: String::new(), name: s.album.clone(), artist: s.artist.clone(), year: None, cover: s.cover.clone() }, s));
    }
    let (a, songs) = client::album_songs(&ask.get(&srv.url("getAlbum", &salt()?, &[("id", album_id)]))?)?;
    let s = songs.into_iter().find(|s| s.id == id).ok_or("no such song")?;
    Ok((a, s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    struct Table { answers: BTreeMap<&'static str, String>, asked: Mutex<Vec<String>> }
    impl Ask for Table {
        fn get(&self, url: &str) -> Result<String, String> {
            self.asked.lock().unwrap().push(url.to_string());
            let m = url.split("/rest/").nth(1).and_then(|r| r.split('?').next()).unwrap_or("");
            if m == "getAlbum" && !url.contains("&id=a1") { return Ok(r#"{"subsonic-response":{"status":"failed","error":{"code":70,"message":"not found"}}}"#.into()); }
            self.answers.get(m).cloned().ok_or_else(|| "404".into())
        }
        fn picture(&self, url: &str) -> Result<Vec<u8>, String> { self.get(url).map(String::into_bytes) }
    }
    fn srv() -> Server { Server::new("http://192.168.1.5:4533", "anna", "sesame").unwrap() }
    fn table() -> Table {
        Table { asked: Default::default(), answers: [
            ("getAlbumList2", r#"{"subsonic-response":{"status":"ok","albumList2":{"album":[{"id":"a1","name":"Night Ferry","artist":"Low Tide","year":2019}]}}}"#.to_string()),
            ("search3", r#"{"subsonic-response":{"status":"ok","searchResult3":{"album":[],"song":[{"id":"s1","title":"Rope","artist":"Low Tide","album":"Night Ferry"}]}}}"#.to_string()),
            // as a server does: no album without its id, and the song asked for by its own
            ("getSong", r#"{"subsonic-response":{"status":"ok","song":{"id":"s1","title":"Rope","artist":"Low Tide","album":"Night Ferry","track":1,"duration":250,"suffix":"flac"}}}"#.to_string()),
            ("getAlbum", r#"{"subsonic-response":{"status":"ok","album":{"id":"a1","name":"Night Ferry","artist":"Low Tide","song":[{"id":"s1","title":"Rope","track":1,"duration":250,"suffix":"flac"}]}}}"#.to_string()),
        ].into() }
    }

    #[test]
    fn albums_are_browsed_searched_and_opened_asking_only_the_server_named_and_never_with_the_password() {
        let t = table();
        let v = browse(&t, &srv(), None).unwrap();
        assert_eq!(v["albums"][0]["name"], "Night Ferry");
        let v = browse(&t, &srv(), Some("  rope ")).unwrap();
        assert_eq!((v["songs"][0]["title"].as_str(), v["albums"].as_array().unwrap().len()), (Some("Rope"), 0));
        let v = album(&t, &srv(), "a1").unwrap();
        assert_eq!((v["album"]["artist"].as_str(), v["songs"][0]["seconds"].as_u64()), (Some("Low Tide"), Some(250)));
        let (a, s) = song_of(&t, &srv(), "a1", "s1").unwrap();
        assert_eq!((a.id.as_str(), s.suffix.as_str()), ("a1", "flac"));
        assert!(song_of(&t, &srv(), "a1", "zzz").is_err());
        // one a search found, whose album nobody opened: the server is asked for the song itself
        let (a, s) = song_of(&t, &srv(), "", "s1").unwrap();
        assert_eq!((a.name.as_str(), s.title.as_str(), s.suffix.as_str()), ("Night Ferry", "Rope", "flac"));
        assert!(song_of(&t, &srv(), "", "zzz").is_err(), "another song than the one asked for is not played");
        let asked = t.asked.lock().unwrap();
        assert!(asked.iter().all(|u| u.starts_with("http://192.168.1.5:4533/rest/") && !u.contains("sesame")), "{asked:?}");
        assert!(asked.iter().any(|u| u.contains("query=rope")), "the query is trimmed");
        // a server that fails says so; an error never quotes the signed address
        assert!(browse(&Table { answers: Default::default(), asked: Default::default() }, &srv(), None).is_err());
        assert_eq!(redact("GET http://h/rest/x?u=a&t=abc failed"), "GET <the server's address> failed");
    }

    #[test]
    fn a_cover_is_asked_of_its_server_once_and_a_page_is_not_a_picture() {
        use crate::music_podcast::{tests::Kept, Ready};
        let t = Table { asked: Default::default(), answers: [("getCoverArt", "GIF89a".to_string())].into() };
        let kept = Kept::default();
        let name = cover(&t, &kept, "sv1", &srv(), "al-1").unwrap();
        assert_eq!(cover(&t, &kept, "sv1", &srv(), "al-1").unwrap(), name);
        assert!(kept.picture(&name).is_some() && !name.contains('/'));
        let asked = t.asked.lock().unwrap().clone();
        assert!(asked.len() == 1 && asked[0].contains("id=al-1") && !asked[0].contains("sesame"), "{asked:?}");
        assert_ne!(cover(&t, &kept, "sv2", &srv(), "al-1").unwrap(), name, "another server's is its own");
        let page = Table { asked: Default::default(), answers: [("getCoverArt", "<html>".to_string())].into() };
        assert!(cover(&page, &kept, "sv1", &srv(), "al-2").is_err());
    }

    #[test]
    fn a_song_is_prepared_by_asking_its_stream_for_ranges_and_a_server_without_ranges_is_refused() {
        let song = Song { id: "s1".into(), title: "Rope".into(), artist: "Low Tide".into(), album: "Night Ferry".into(), track: Some(1), seconds: Some(250), bytes: None, suffix: "flac".into(), cover: None };
        let open = |u: &str| Remote::open_with(u, true);
        // a port nothing listens on: refused, and the error does not carry the token
        let e = prepare("sv", &Server::new("http://127.0.0.1:9", "a", "b").unwrap(), &song, "Night Ferry", &open, &crate::music_podcast::tests::Kept::default()).err().unwrap();
        assert!(!e.contains("&t="), "{e}");
    }
}
