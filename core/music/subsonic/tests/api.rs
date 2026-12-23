use commonty_loopback::http::{Request, Response};
use commonty_loopback::md5::md5;
use commonty_loopback::server::{Ctx, Handler, State};
use commonty_music_subsonic::{Library, Login, Playlist, Song, Subsonic};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct Fake {
    on: AtomicBool,
    queued: &'static str,
    audio: Vec<u8>,
}

fn song(id: &str, title: &str, artist: &str, artist_id: &str, album: &str, album_id: &str, track: u32) -> Song {
    Song {
        id: id.into(), title: title.into(), artist: artist.into(), artist_id: artist_id.into(), album: album.into(), album_id: album_id.into(),
        track: Some(track), disc: Some(1), year: Some(2019), genre: None, ms: 200_000 + track as u64 * 1000, size: 5_000_000,
        content_type: "audio/flac".into(), suffix: "flac".into(), art: Some("cover1".into()), added: 1_766_000_000, starred: false,
    }
}

impl Library for Fake {
    fn available(&self) -> bool { self.on.load(Ordering::SeqCst) }
    fn may_stream_locked(&self, id: &str) -> bool { id == self.queued }
    fn songs(&self) -> Vec<Song> {
        vec![
            song("s2", "Rope & Rail", "The Low Tide Choir", "ar1", "Night Ferry", "al1", 2),
            song("s1", "Harbour Lights", "The Low Tide Choir", "ar1", "Night Ferry", "al1", 1),
            song("s3", "Small Hours", "Theo Brandt Trio", "ar2", "Small Hours", "al2", 1),
        ]
    }
    fn playlists(&self) -> Vec<Playlist> { vec![Playlist { id: "p1".into(), name: "Sunday".into(), songs: vec!["s3".into(), "s1".into(), "gone".into()], changed: 1_766_000_000 }] }
    fn read(&self, id: &str, start: u64, len: u64) -> Result<(Vec<u8>, u64), String> {
        if !["s1", "s2", "s3"].contains(&id) { return Err("no".into()); }
        let total = self.audio.len() as u64;
        if start >= total { return Ok((Vec::new(), total)); }
        let end = (start + len).min(total);
        Ok((self.audio[start as usize..end as usize].to_vec(), total))
    }
    fn art(&self, name: &str) -> Option<(Vec<u8>, String)> { (name == "cover1").then(|| (b"\xff\xd8jpeg".to_vec(), "image/jpeg".into())) }
}

fn server(on: bool) -> Subsonic {
    let audio: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    Subsonic::new(
        Login { user: "ann".into(), password: "sesame".into(), api_key: Some("key-123".into()) },
        Arc::new(Fake { on: AtomicBool::new(on), queued: "s1", audio }),
    )
}

fn call(s: &Subsonic, path: &str, query: &str, headers: &[(&str, &str)]) -> Response {
    let req = Request {
        method: "GET".into(), path: format!("/abc/rest/{path}"), query: query.into(),
        headers: headers.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), body: Vec::new(), close: false,
    };
    let ctx = Ctx { state: State::Closed, path: format!("/rest/{path}"), base: "https://127.0.0.1:1/abc".into() };
    s.handle(&req, &ctx)
}

const AUTH: &str = "u=ann&p=sesame&f=json";

fn json(r: &Response) -> Value {
    assert_eq!(r.status, 200);
    serde_json::from_slice::<Value>(&r.body).unwrap()["subsonic-response"].clone()
}

fn hex(b: [u8; 16]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

#[test]
fn ping_answers_in_json_and_in_xml_by_default() {
    let s = server(true);
    let j = json(&call(&s, "ping.view", AUTH, &[]));
    assert_eq!((j["status"].as_str(), j["version"].as_str(), j["openSubsonic"].as_bool()), (Some("ok"), Some("1.16.1"), Some(true)));
    // the same without ".view", and XML when no format is asked
    let r = call(&s, "ping", "u=ann&p=sesame", &[]);
    assert_eq!(r.status, 200);
    assert!(r.header("content-type").unwrap().starts_with("text/xml"));
    let x = String::from_utf8(r.body).unwrap();
    assert!(x.starts_with("<?xml") && x.contains("<subsonic-response") && x.contains("status=\"ok\"") && x.contains("xmlns=\"http://subsonic.org/restapi\""), "{x}");
}

#[test]
fn every_way_in_works_and_a_wrong_one_is_error_40_alike_for_name_and_password() {
    let s = server(true);
    let salt = "c19b2d";
    let token = hex(md5(format!("sesame{salt}").as_bytes()));
    let hexpw: String = "sesame".bytes().map(|b| format!("{b:02x}")).collect();
    for q in [format!("u=ann&t={token}&s={salt}&f=json"), format!("u=ann&t={}&s={salt}&f=json", token.to_uppercase()), "u=ann&p=sesame&f=json".into(),
        format!("u=ann&p=enc:{hexpw}&f=json"), "apiKey=key-123&f=json".into()] {
        assert_eq!(json(&call(&s, "ping", &q, &[]))["status"], "ok", "{q}");
    }
    let code = |q: &str| json(&call(&s, "ping", q, &[]))["error"]["code"].as_u64();
    assert_eq!(code("u=ann&p=nope&f=json"), Some(40));
    assert_eq!(code("u=bob&p=sesame&f=json"), Some(40));
    assert_eq!(code(&format!("u=ann&t={token}&s=other&f=json")), Some(40));
    assert_eq!(code("u=ann&p=enc:zz&f=json"), Some(40));
    assert_eq!(code("apiKey=wrong&f=json"), Some(44));
    // a key and a user together are refused, and no credentials at all is "missing"
    assert_eq!(code("apiKey=key-123&u=ann&p=sesame&f=json"), Some(43));
    assert_eq!(code("f=json"), Some(10));
    assert_eq!(code("u=ann&f=json"), Some(10));
}

#[test]
fn artists_albums_songs_and_search_come_from_the_library() {
    let s = server(true);
    let a = json(&call(&s, "getArtists", AUTH, &[]));
    let idx = a["artists"]["index"].as_array().unwrap();
    // "The Low Tide Choir" files under L, not T
    assert_eq!(idx.iter().map(|i| i["name"].as_str().unwrap()).collect::<Vec<_>>(), ["L", "T"]);
    assert_eq!(idx[0]["artist"][0]["albumCount"], 1);
    let al = json(&call(&s, "getAlbum", &format!("{AUTH}&id=al1"), &[]));
    let songs = al["album"]["song"].as_array().unwrap();
    // in track order whatever order the library lists them in
    assert_eq!(songs.iter().map(|x| x["id"].as_str().unwrap()).collect::<Vec<_>>(), ["s1", "s2"]);
    assert_eq!(al["album"]["songCount"], 2);
    assert_eq!(al["album"]["coverArt"], "cover1");
    let ar = json(&call(&s, "getArtist", &format!("{AUTH}&id=ar2"), &[]));
    assert_eq!(ar["artist"]["name"], "Theo Brandt Trio");
    assert_eq!(json(&call(&s, "getSong", &format!("{AUTH}&id=s3"), &[]))["song"]["title"], "Small Hours");
    // a list: newest first, paged
    let l = json(&call(&s, "getAlbumList2", &format!("{AUTH}&type=alphabeticalByName&size=1&offset=1"), &[]));
    assert_eq!(l["albumList2"]["album"][0]["name"], "Small Hours");
    // search by a part of a name, any case, across kinds
    let f = json(&call(&s, "search3", &format!("{AUTH}&query=LIGHTS"), &[]));
    assert_eq!(f["searchResult3"]["song"].as_array().unwrap().len(), 1);
    let f = json(&call(&s, "search3", &format!("{AUTH}&query=tide"), &[]));
    assert_eq!((f["searchResult3"]["artist"].as_array().unwrap().len(), f["searchResult3"]["song"].as_array().unwrap().len()), (1, 0));
    // what is not there is error 70, and a missing id is 10
    assert_eq!(json(&call(&s, "getAlbum", &format!("{AUTH}&id=nope"), &[]))["error"]["code"], 70);
    assert_eq!(json(&call(&s, "getSong", AUTH, &[]))["error"]["code"], 10);
    // playlists name only the songs the library still has
    let p = json(&call(&s, "getPlaylist", &format!("{AUTH}&id=p1"), &[]));
    assert_eq!(p["playlist"]["entry"].as_array().unwrap().len(), 2);
    assert_eq!(json(&call(&s, "getPlaylists", AUTH, &[]))["playlists"]["playlist"][0]["name"], "Sunday");
}

#[test]
fn xml_escapes_what_a_title_holds() {
    let s = server(true);
    let r = call(&s, "getAlbum", "u=ann&p=sesame&id=al1", &[]);
    let x = String::from_utf8(r.body).unwrap();
    assert!(x.contains("title=\"Rope &amp; Rail\"") && !x.contains("Rope & Rail"), "{x}");
    assert!(x.contains("<song ") && x.contains("</album>"));
}

#[test]
fn stream_answers_ranges_whole_blocks_never_more_than_asked_and_never_past_the_end() {
    let s = server(true);
    let whole = call(&s, "stream", "u=ann&p=sesame&id=s1", &[]);
    assert_eq!((whole.status, whole.header("content-length")), (200, Some("10000")));
    assert_eq!(whole.header("content-type"), Some("audio/flac"));
    let part = call(&s, "stream", "u=ann&p=sesame&id=s1", &[("range", "bytes=100-199")]);
    assert_eq!(part.status, 206);
    assert_eq!(part.header("content-range"), Some("bytes 100-199/10000"));
    assert_eq!(part.body, (100..200u32).map(|i| (i % 251) as u8).collect::<Vec<_>>());
    // open-ended from the middle, and the end clipped to the file
    let tail = call(&s, "stream", "u=ann&p=sesame&id=s1", &[("range", "bytes=9990-")]);
    assert_eq!((tail.status, tail.body.len(), tail.header("content-range")), (206, 10, Some("bytes 9990-9999/10000")));
    let over = call(&s, "stream", "u=ann&p=sesame&id=s1", &[("range", "bytes=9990-99999")]);
    assert_eq!(over.body.len(), 10);
    // past the end, a bad range, an unknown song
    assert_eq!(call(&s, "stream", "u=ann&p=sesame&id=s1", &[("range", "bytes=20000-")]).status, 416);
    assert_eq!(call(&s, "stream", "u=ann&p=sesame&id=s1", &[("range", "bytes=x-y")]).status, 416);
    assert_eq!(call(&s, "stream", "u=ann&p=sesame&id=none", &[]).status, 404);
    // no stream without a login
    let r = call(&s, "stream", "id=s1&f=json", &[]);
    assert_eq!(json(&r)["error"]["code"], 10);
    assert_eq!(call(&s, "download", "u=ann&p=sesame&id=s2", &[]).status, 200);
}

#[test]
fn cover_art_is_served_by_name_and_only_what_the_library_has() {
    let s = server(true);
    let r = call(&s, "getCoverArt", "u=ann&p=sesame&id=cover1", &[]);
    assert_eq!((r.status, r.header("content-type")), (200, Some("image/jpeg")));
    assert_eq!(call(&s, "getCoverArt", "u=ann&p=sesame&id=../secret", &[]).status, 404);
}

#[test]
fn locked_it_answers_401_to_all_but_a_stream_of_the_queue() {
    let s = server(false);
    assert_eq!(call(&s, "ping", AUTH, &[]).status, 401);
    assert_eq!(call(&s, "getArtists", AUTH, &[]).status, 401);
    assert_eq!(call(&s, "getCoverArt", "u=ann&p=sesame&id=cover1", &[]).status, 401);
    // the queued song streams, any other does not, and the login still counts
    assert_eq!(call(&s, "stream", "u=ann&p=sesame&id=s1", &[("range", "bytes=0-9")]).status, 206);
    assert_eq!(call(&s, "stream", "u=ann&p=sesame&id=s2", &[]).status, 401);
    assert_eq!(json(&call(&s, "stream", "u=ann&p=wrong&id=s1&f=json", &[]))["error"]["code"], 40);
}

#[test]
fn a_server_that_only_reads_says_so_and_unknown_calls_fail_plainly() {
    let s = server(true);
    for name in ["scrobble", "star", "createPlaylist", "deletePlaylist"] {
        let e = json(&call(&s, name, &format!("{AUTH}&id=s1"), &[]));
        assert_eq!((e["status"].as_str(), e["error"]["code"].as_u64()), (Some("failed"), Some(0)), "{name}");
    }
    assert_eq!(json(&call(&s, "jukeboxControl", AUTH, &[]))["error"]["code"], 0);
    // not under /rest/, and not a verb a client uses
    let req = Request { method: "DELETE".into(), path: "/x/rest/ping".into(), query: AUTH.into(), headers: vec![], body: vec![], close: false };
    let ctx = Ctx { state: State::Closed, path: "/rest/ping".into(), base: String::new() };
    assert_eq!(s.handle(&req, &ctx).status, 405);
    let ctx = Ctx { state: State::Closed, path: "/other".into(), base: String::new() };
    assert_eq!(s.handle(&Request { method: "GET".into(), ..req }, &ctx).status, 404);
}

#[test]
fn the_extensions_and_user_calls_clients_open_with() {
    let s = server(true);
    assert_eq!(json(&call(&s, "getOpenSubsonicExtensions", AUTH, &[]))["openSubsonicExtensions"][0]["name"], "apiKeyAuthentication");
    assert_eq!(json(&call(&s, "getLicense", AUTH, &[]))["license"]["valid"], true);
    assert_eq!(json(&call(&s, "getMusicFolders", AUTH, &[]))["musicFolders"]["musicFolder"][0]["name"], "Music");
    let u = json(&call(&s, "getUser", AUTH, &[]));
    assert_eq!((u["user"]["username"].as_str(), u["user"]["streamRole"].as_bool(), u["user"]["adminRole"].as_bool()), (Some("ann"), Some(true), Some(false)));
}

mod client {
    use commonty_music_subsonic::client::*;

    #[test]
    fn an_address_carries_the_salted_token_and_never_the_password_and_only_a_web_server_is_accepted() {
        let s = Server::new("https://music.example.net/", "anna", "sesame").unwrap();
        let u = s.url("getAlbum", "c19f", &[("id", "al 1&x=2")]);
        // md5("sesame" + "c19f")
        let t = commonty_loopback::md5::md5(b"sesamec19f").iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert!(u.starts_with("https://music.example.net/rest/getAlbum?u=anna&t=") && u.contains(&format!("t={t}&s=c19f&v=1.16.1&c=Commonty&f=json")), "{u}");
        assert!(u.ends_with("&id=al%201%26x%3D2"), "{u}");
        assert!(!u.contains("sesame"));
        assert!(s.stream("s9", "ab").contains("/rest/stream?") && s.cover("c1", 300, "ab").contains("&size=300"));
        assert!(!s.is_plain_http() && Server::new("http://192.168.1.5:4533", "a", "b").unwrap().is_plain_http());
        for bad in ["ftp://x", "music.example.net", "https://", "https://a@b.example", "https://x.example/?a=b", "https://x.example/#f", "https://x .example", ""] {
            assert!(Server::new(bad, "a", "b").is_err(), "{bad}");
        }
        assert!(Server::new("https://x.example", "", "b").is_err());
    }

    #[test]
    fn a_servers_answers_are_read_bounded_and_its_refusals_said_in_words() {
        let ok = r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[{"id":"a1","name":"Night Ferry","artist":"Low Tide","year":2019,"coverArt":"al-a1"},{"id":7,"title":"Numbered","artist":"X"},{"name":"no id"}]}}}"#;
        let a = albums(ok).unwrap();
        assert_eq!(a.len(), 2, "an item without an id is dropped");
        assert_eq!((a[0].name.as_str(), a[0].year, a[0].cover.as_deref()), ("Night Ferry", Some(2019), Some("al-a1")));
        assert_eq!((a[1].id.as_str(), a[1].name.as_str()), ("7", "Numbered"));
        let al = r#"{"subsonic-response":{"status":"ok","album":{"id":"a1","name":"Night Ferry","artist":"Low Tide","song":[
            {"id":"s2","title":"Rope","track":2,"duration":250,"suffix":"flac","size":30000000},{"id":"s1","title":"Lights\u0007","track":1,"isDir":false},{"id":"d","isDir":true,"title":"folder"}]}}}"#;
        let (album, songs) = album_songs(al).unwrap();
        assert_eq!(album.id, "a1");
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s1", "s2"], "in track order, folders dropped");
        assert_eq!(songs[0].title, "Lights", "control characters dropped");
        let (al2, so2) = search(r#"{"subsonic-response":{"status":"ok","searchResult3":{"album":[{"id":"a1","name":"N"}],"song":[{"id":"s1","title":"T"}]}}}"#).unwrap();
        assert_eq!((al2.len(), so2.len()), (1, 1));
        assert_eq!(albums(r#"{"subsonic-response":{"status":"ok"}}"#).unwrap().len(), 0);
        // refusals
        let bad = r#"{"subsonic-response":{"status":"failed","error":{"code":40,"message":"Wrong username or password"}}}"#;
        assert_eq!(albums(bad), Err("the account or password was refused".to_string()));
        let other = r#"{"subsonic-response":{"status":"failed","error":{"code":70,"message":"Album not found"}}}"#;
        assert_eq!(album_songs(other).unwrap_err(), "Album not found");
        assert!(albums("<html>nope</html>").is_err() && albums("{}").is_err());
        // a hostile server: a huge list is cut, long text is cut
        let many = format!(r#"{{"subsonic-response":{{"status":"ok","albumList2":{{"album":[{}]}}}}}}"#, (0..2000).map(|i| format!(r#"{{"id":"{i}","name":"{}"}}"#, "x".repeat(5000))).collect::<Vec<_>>().join(","));
        let big = albums(&many).unwrap();
        assert!(big.len() == MOST_ITEMS && big[0].name.len() <= 300);
    }
}
