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

/// Over one server's connections (`line`).
pub(crate) struct Web(pub(crate) ureq::Agent);
impl Ask for Web {
    fn get(&self, url: &str) -> Result<String, String> {
        String::from_utf8(self.picture(url)?).map_err(|_| "that server did not answer in text".to_string())
    }
    fn picture(&self, url: &str) -> Result<Vec<u8>, String> {
        self.0.get(url).config().timeout_global(Some(Duration::from_secs(20))).max_redirects(0).http_status_as_error(true).user_agent("Commonty").build().call().map_err(|e| redact(&e.to_string())).and_then(|mut r| r.body_mut().with_config().limit(4 << 20).read_to_vec().map_err(|e| e.to_string()))
    }
}

/// The connections to each server, for a sitting: what is pressed on a page of a server's goes
/// over the one the page came by.
#[derive(Default)]
struct Lines(std::collections::HashMap<String, ureq::Agent>);
impl commonty_app_device::sitting::OfSitting for Lines {
    const APP: &'static str = "music";
}
pub(crate) fn line(sitting: &commonty_app_device::sitting::Sitting, srv_id: &str) -> ureq::Agent {
    let new = || crate::music_remote::new_agent(false);
    sitting.memory(|l: &mut Lines| l.0.entry(srv_id.into()).or_insert_with(new).clone()).unwrap_or_else(new)
}

/// An error text without the signed address it may quote: the token is not secret from the server
/// but is not for the screen either.
fn redact(e: &str) -> String {
    e.split_whitespace().map(|w| if w.contains("&t=") || w.contains("?u=") { "<the server's address>" } else { w }).collect::<Vec<_>>().join(" ")
}

fn salt() -> Result<String, String> { Ok(hex::encode(commonty_storage::crypto::random_bytes::<8>().map_err(|e| e.to_string())?)) }

pub(crate) fn server_of(s: &Source) -> Result<Server, String> { Server::new(&s.base, &s.user, &s.password) }

pub(crate) fn album_json(a: &Album) -> Value { json!({ "id": a.id, "name": a.name, "artist": a.artist, "year": a.year, "cover": a.cover }) }
pub(crate) fn song_json(s: &Song) -> Value { json!({ "id": s.id, "title": s.title, "artist": s.artist, "album": s.album, "albumId": s.album_id, "track": s.track, "seconds": s.seconds, "suffix": s.suffix, "cover": s.cover }) }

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

/// An album asked of its server, and kept for what is pressed on its page.
pub(crate) fn album(ask: &dyn Ask, hold: &dyn music_podcast::Ready, srv_id: &str, srv: &Server, id: &str) -> Result<Value, String> {
    let all = album_anew(ask, hold, srv_id, srv, id)?;
    Ok(json!({ "album": album_json(&all.0), "songs": all.1.iter().map(song_json).collect::<Vec<_>>() }))
}
fn album_anew(ask: &dyn Ask, hold: &dyn music_podcast::Ready, srv_id: &str, srv: &Server, id: &str) -> Result<music_podcast::ServerAlbum, String> {
    let all = Arc::new(client::album_songs(&ask.get(&srv.url("getAlbum", &salt()?, &[("id", id)]))?)?);
    hold.keep_album(&format!("{srv_id}\n{id}"), all.clone());
    Ok(all)
}

/// Song `id` made ready to play, with the whole of its album (`album_id`) when it is from one: the songs
/// under ids the queue holds, and where among them it is. Nothing is asked of the server for a song whose size it
/// has said; where one of them has none, only the song pressed is opened, and queued.
pub(crate) fn ready(ask: &dyn Ask, agent: &ureq::Agent, srv_id: &str, srv: &Server, album_id: &str, id: &str, hold: &dyn music_podcast::Ready) -> Result<(Vec<TrackRef>, usize), String> {
    let (show, songs, at) = if album_id.is_empty() {
        let (a, s) = song_of(ask, srv, id)?;
        (a, vec![s], 0)
    } else {
        let all = match hold.album(&format!("{srv_id}\n{album_id}")) { Some(a) => a, None => album_anew(ask, hold, srv_id, srv, album_id)? };
        let at = all.1.iter().position(|s| s.id == id).ok_or("no such song")?;
        (all.0.name.clone(), all.1.clone(), at)
    };
    let mut refs = Vec::new();
    for s in &songs {
        let p = look(srv_id, s, &show);
        let rid = music_podcast::stream_id(&p.key);
        if hold.get(&rid).is_none() {
            let listed = match s.bytes { Some(n) => Remote::of_server(&srv.stream(&s.id, &salt()?), n, agent).ok(), None => None };
            let Some(r) = listed else {
                return Ok((vec![prepare(srv_id, srv, &songs[at], &show, &|u| Remote::open_by(agent, u, true), hold)?.0], 0));
            };
            music_podcast::register_stream(p, Arc::new(r), hold);
        }
        refs.push(TrackRef::new(music_podcast::SPACE, &rid));
    }
    Ok((refs, at))
}

/// The start of a song, fetched before it is pressed.
pub(crate) fn warm(ask: &dyn Ask, agent: &ureq::Agent, srv_id: &str, srv: &Server, album_id: &str, id: &str, hold: &dyn music_podcast::Ready) -> Result<(), String> {
    let (refs, at) = ready(ask, agent, srv_id, srv, album_id, id, hold)?;
    let (_, remote) = hold.get(&refs[at].id).ok_or("not ready")?;
    hold.ahead(&remote);
    remote.warm().map_err(|e| redact(&e.to_string()))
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
    let id = music_podcast::register_stream(look(srv_id, song, show), remote.clone(), ready);
    Ok((TrackRef::new(music_podcast::SPACE, &id), remote))
}
fn look(srv_id: &str, song: &Song, show: &str) -> music_podcast::Playing {
    let mime = match song.suffix.as_str() { "flac" => "audio/flac", "m4a" | "mp4" | "aac" => "audio/mp4", "ogg" | "opus" => "audio/ogg", "wav" => "audio/wav", _ => "audio/mpeg" };
    music_podcast::Playing {
        key: format!("{srv_id}\n{}", song.id), title: song.title.clone(), show: if song.artist.is_empty() { show } else { &song.artist }.into(), seconds: song.seconds, mime: Some(mime.into()), art: song.cover.as_ref().map(|c| format!("sv:{srv_id}\n{c}")), ..Default::default()
    }
}

/// The song `id` a search found, asked for by itself, and its album's name.
fn song_of(ask: &dyn Ask, srv: &Server, id: &str) -> Result<(String, Song), String> {
    let s = client::one_song(&ask.get(&srv.url("getSong", &salt()?, &[("id", id)]))?)?;
    if s.id != id { return Err("no such song".into()); }
    Ok((s.album.clone(), s))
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
        let kept = crate::music_podcast::tests::Kept::default();
        let v = browse(&t, &srv(), None).unwrap();
        assert_eq!(v["albums"][0]["name"], "Night Ferry");
        let v = browse(&t, &srv(), Some("  rope ")).unwrap();
        assert_eq!((v["songs"][0]["title"].as_str(), v["albums"].as_array().unwrap().len()), (Some("Rope"), 0));
        let v = album(&t, &kept, "sv", &srv(), "a1").unwrap();
        assert_eq!((v["album"]["artist"].as_str(), v["songs"][0]["seconds"].as_u64()), (Some("Low Tide"), Some(250)));
        let line = crate::music_remote::new_agent(false);
        let of_album = |album: &str, song: &str| ready(&t, &line, "sv", &srv(), album, song, &kept);
        assert_eq!(of_album("a1", "zzz").err().as_deref(), Some("no such song"));
        // one a search found, whose album nobody opened: the server is asked for the song itself
        let (a, s) = song_of(&t, &srv(), "s1").unwrap();
        assert_eq!((a.as_str(), s.title.as_str(), s.suffix.as_str()), ("Night Ferry", "Rope", "flac"));
        assert!(song_of(&t, &srv(), "zzz").is_err(), "another song than the one asked for is not played");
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
        let song = Song { id: "s1".into(), title: "Rope".into(), artist: "Low Tide".into(), album: "Night Ferry".into(), album_id: None, track: Some(1), seconds: Some(250), bytes: None, suffix: "flac".into(), cover: None };
        let open = |u: &str| Remote::open_with(u, true);
        // a port nothing listens on: refused, and the error does not carry the token
        let e = prepare("sv", &Server::new("http://127.0.0.1:9", "a", "b").unwrap(), &song, "Night Ferry", &open, &crate::music_podcast::tests::Kept::default()).err().unwrap();
        assert!(!e.contains("&t="), "{e}");
    }

    // an album's songs on a server of this computer: the press on one queues them all, asks nothing more
    // for the album its page showed, and a song asked for ahead is not asked for again
    #[test]
    fn a_song_of_an_album_brings_the_album_and_what_was_asked_ahead_is_not_asked_again() {
        use commonty_music_core::source::RangeSource as _;
        let file = crate::music_remote::tests::data(crate::music_remote::BLOCK as usize * 3 + 99);
        let whole = file.len() as u64;
        let (url, hits) = crate::music_remote::tests::serve(file.clone(), true);
        let hits = || hits.load(std::sync::atomic::Ordering::SeqCst);
        // the second is sent as another copy than the one listed: its answer says how long that is
        let songs = |sizes: [String; 3]| format!(r#"{{"subsonic-response":{{"status":"ok","album":{{"id":"a1","name":"Night Ferry","artist":"Low Tide","song":[{{"id":"s1","title":"Rope"{}}},{{"id":"s2","title":"Buoy"{}}},{{"id":"s3","title":"Quay"{}}}]}}}}}}"#, sizes[0], sizes[1], sizes[2]);
        let size = |n: u64| format!(r#","size":{n}"#);
        let t = Table { asked: Default::default(), answers: [("getAlbum", songs([size(whole), size(whole * 2), size(whole)]))].into() };
        let base = url.rsplit_once('/').map_or(url.as_str(), |(b, _)| b);
        let srv = Server::new(base, "anna", "sesame").unwrap();
        let (kept, line) = (crate::music_podcast::tests::Kept::default(), crate::music_remote::new_agent(false));
        let kept = &kept as &dyn music_podcast::Ready;
        album(&t, kept, "sv", &srv, "a1").unwrap();
        warm(&t, &line, "sv", &srv, "a1", "s2", kept).unwrap();
        let warmed = hits();
        let (refs, at) = ready(&t, &line, "sv", &srv, "a1", "s2", kept).unwrap();
        assert_eq!((refs.len(), at, t.asked.lock().unwrap().len()), (3, 1, 1), "the whole album, asked of the server once");
        let remote = kept.get(&refs[1].id).unwrap().1;
        assert_eq!(remote.size(), whole, "as the server's answer says");
        let mut got = vec![0u8; whole as usize];
        assert_eq!(commonty_music_play::source::read_full(&*remote, 0, &mut got).unwrap(), got.len());
        assert!(got == file, "the song's own bytes");
        assert_eq!(hits(), warmed, "the press asked nothing");
        // a server that does not say every size: the one pressed, as before
        let t = Table { asked: Default::default(), answers: [("getAlbum", songs([size(whole), size(whole), String::new()]))].into() };
        let (refs, at) = ready(&t, &line, "sv2", &srv, "a1", "s2", kept).unwrap();
        assert_eq!((refs.len(), at), (1, 0));
    }
}
