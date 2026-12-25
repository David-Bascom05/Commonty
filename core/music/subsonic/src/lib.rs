//! Music's OpenSubsonic API (music.md, The in-app Subsonic server): what a
//! Subsonic client asks under `/rest/`, answered from the library the app
//! has open. The walls (the secret in the address, the owner of the other
//! end, `Host`, `Origin`, the slowing of guesses) are `commonty-loopback`'s;
//! this is what stands behind them: the login (token, plain, `enc:`,
//! `apiKey`), JSON and XML, and the endpoints a client needs to browse,
//! search and play.
//!
//! The library comes through `Library`, which says nothing of storage or
//! keys. A locked device answers 401 to everything but `stream` of what
//! the player has queued (`Library::may_stream_locked`).

mod xml;

pub mod client;
use commonty_loopback::http::{Request, Response};
use commonty_loopback::md5::md5;
use commonty_loopback::server::{Ctx, Handler};
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// The API version spoken.
pub const VERSION: &str = "1.16.1";
/// Most a `stream` answer carries at once; a client asks again for more.
pub const MOST_STREAM: u64 = 4 << 20;
/// Most a list asks for.
pub const MOST_LIST: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub album: String,
    pub album_id: String,
    pub track: Option<u32>,
    pub disc: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub ms: u64,
    pub size: u64,
    /// "audio/flac"
    pub content_type: String,
    /// "flac"
    pub suffix: String,
    pub art: Option<String>,
    /// seconds since 1970
    pub added: i64,
    pub starred: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub songs: Vec<String>,
    pub changed: i64,
}

/// The open library, as the server needs it. Every call answers from the
/// device's own copy: a client never waits on a box.
pub trait Library: Send + Sync + 'static {
    /// whether the library can be read now (false: Commonty is locked)
    fn available(&self) -> bool;
    /// whether `stream` of this song may be answered while locked: only what
    /// the player has queued
    fn may_stream_locked(&self, song: &str) -> bool;
    fn songs(&self) -> Vec<Song>;
    /// one song by id: what `stream` needs, which a locked device answers
    /// for the queued songs alone
    fn song(&self, id: &str) -> Option<Song> { self.songs().into_iter().find(|s| s.id == id) }
    fn playlists(&self) -> Vec<Playlist>;
    /// part of the song's audio (at most `len`) and its whole length
    fn read(&self, song: &str, start: u64, len: u64) -> Result<(Vec<u8>, u64), String>;
    /// a picture by its name
    fn art(&self, name: &str) -> Option<(Vec<u8>, String)>;
}

/// Who may log in, and how.
#[derive(Clone)]
pub struct Login {
    pub user: String,
    pub password: String,
    /// for clients that send `apiKey` (OpenSubsonic)
    pub api_key: Option<String>,
}

pub struct Subsonic {
    login: Login,
    library: Arc<dyn Library>,
}

impl Subsonic {
    pub fn new(login: Login, library: Arc<dyn Library>) -> Subsonic { Subsonic { login, library } }
}

// Subsonic's error codes
const E_GENERIC: u32 = 0;
const E_MISSING: u32 = 10;
const E_BAD_LOGIN: u32 = 40;
const E_NOT_FOUND: u32 = 70;

struct Fail(u32, String);

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

// equal in time that does not depend on where they differ
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn from_hex(s: &str) -> Option<String> {
    if s.len() % 2 != 0 { return None; }
    let bytes: Option<Vec<u8>> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect();
    String::from_utf8(bytes?).ok()
}

impl Subsonic {
    fn check(&self, req: &Request) -> Result<(), Fail> {
        let l = &self.login;
        if let Some(k) = req.param("apiKey") {
            if req.param("u").is_some() || req.param("p").is_some() || req.param("t").is_some() {
                return Err(Fail(43, "an apiKey and a user are two ways in; send one".into()));
            }
            return match &l.api_key {
                Some(mine) if same(&k, mine) => Ok(()),
                _ => Err(Fail(44, "wrong API key".into())),
            };
        }
        let user = req.param("u").ok_or_else(|| Fail(E_MISSING, "no user".into()))?;
        let ok = if let (Some(t), Some(s)) = (req.param("t"), req.param("s")) {
            same(&t.to_lowercase(), &hex(&md5(format!("{}{}", l.password, s).as_bytes())))
        } else if let Some(p) = req.param("p") {
            // plain, or `enc:` and the password in hex
            let p = match p.strip_prefix("enc:") { Some(h) => from_hex(h).unwrap_or_default(), None => p };
            same(&p, &l.password)
        } else {
            return Err(Fail(E_MISSING, "no password or token".into()));
        };
        // both checked, so a wrong name and a wrong password look the same
        if same(&user, &l.user) & ok { Ok(()) } else { Err(Fail(E_BAD_LOGIN, "wrong username or password".into())) }
    }
}

fn song_json(s: &Song) -> Value {
    let mut o = Map::new();
    o.insert("id".into(), json!(s.id));
    o.insert("parent".into(), json!(s.album_id));
    o.insert("isDir".into(), json!(false));
    o.insert("title".into(), json!(s.title));
    o.insert("album".into(), json!(s.album));
    o.insert("artist".into(), json!(s.artist));
    if let Some(t) = s.track { o.insert("track".into(), json!(t)); }
    if let Some(d) = s.disc { o.insert("discNumber".into(), json!(d)); }
    if let Some(y) = s.year { o.insert("year".into(), json!(y)); }
    if let Some(g) = &s.genre { o.insert("genre".into(), json!(g)); }
    if let Some(a) = &s.art { o.insert("coverArt".into(), json!(a)); }
    o.insert("size".into(), json!(s.size));
    o.insert("contentType".into(), json!(s.content_type));
    o.insert("suffix".into(), json!(s.suffix));
    o.insert("duration".into(), json!(s.ms / 1000));
    o.insert("albumId".into(), json!(s.album_id));
    o.insert("artistId".into(), json!(s.artist_id));
    o.insert("type".into(), json!("music"));
    o.insert("isVideo".into(), json!(false));
    o.insert("created".into(), json!(iso(s.added)));
    if s.starred { o.insert("starred".into(), json!(iso(s.added))); }
    Value::Object(o)
}

// seconds since 1970 as 2006-01-02T15:04:05Z
fn iso(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

struct Album {
    id: String,
    name: String,
    artist: String,
    artist_id: String,
    year: Option<i32>,
    art: Option<String>,
    added: i64,
    songs: Vec<Song>,
}

fn albums(songs: &[Song]) -> Vec<Album> {
    let mut by: std::collections::BTreeMap<String, Album> = Default::default();
    for s in songs {
        let a = by.entry(s.album_id.clone()).or_insert_with(|| Album {
            id: s.album_id.clone(), name: s.album.clone(), artist: s.artist.clone(), artist_id: s.artist_id.clone(),
            year: s.year, art: s.art.clone(), added: s.added, songs: Vec::new(),
        });
        a.added = a.added.max(s.added);
        if a.art.is_none() { a.art = s.art.clone(); }
        a.songs.push(s.clone());
    }
    let mut out: Vec<Album> = by.into_values().collect();
    for a in &mut out { a.songs.sort_by(|x, y| (x.disc, x.track, &x.title).cmp(&(y.disc, y.track, &y.title))); }
    out
}

fn album_json(a: &Album, with_songs: bool) -> Value {
    let mut o = json!({
        "id": a.id, "name": a.name, "title": a.name, "artist": a.artist, "artistId": a.artist_id,
        "songCount": a.songs.len(), "duration": a.songs.iter().map(|s| s.ms).sum::<u64>() / 1000,
        "created": iso(a.added), "isDir": true,
    });
    if let Some(y) = a.year { o["year"] = json!(y); }
    if let Some(c) = &a.art { o["coverArt"] = json!(c); }
    if with_songs { o["song"] = Value::Array(a.songs.iter().map(song_json).collect()); }
    o
}

fn limit(req: &Request, name: &str, default: usize) -> usize {
    req.param(name).and_then(|v| v.parse::<usize>().ok()).unwrap_or(default).min(MOST_LIST)
}

fn plain(s: &str) -> String { s.to_lowercase() }

// the leading article a client's index skips
fn index_key(name: &str) -> String {
    let n = name.trim();
    let n = ["The ", "A ", "An "].iter().find_map(|a| n.strip_prefix(a)).unwrap_or(n);
    n.chars().next().map_or("#".to_string(), |c| if c.is_alphabetic() { c.to_uppercase().collect() } else { "#".into() })
}

impl Subsonic {
    fn answer(&self, name: &str, req: &Request) -> Result<Value, Fail> {
        let songs = self.library.songs();
        let not_found = |what: &str| Fail(E_NOT_FOUND, format!("no such {what}"));
        let id = || req.param("id").ok_or_else(|| Fail(E_MISSING, "no id".into()));
        match name {
            "ping" => Ok(json!({})),
            "getLicense" => Ok(json!({ "license": { "valid": true, "email": "", "licenseExpires": "2099-12-31T00:00:00Z" } })),
            "getOpenSubsonicExtensions" => Ok(json!({ "openSubsonicExtensions": [{ "name": "apiKeyAuthentication", "versions": [1] }] })),
            "getMusicFolders" => Ok(json!({ "musicFolders": { "musicFolder": [{ "id": "1", "name": "Music" }] } })),
            "getArtists" | "getIndexes" => {
                let mut artists: std::collections::BTreeMap<String, (String, std::collections::BTreeSet<String>)> = Default::default();
                for s in &songs {
                    artists.entry(s.artist_id.clone()).or_insert_with(|| (s.artist.clone(), Default::default())).1.insert(s.album_id.clone());
                }
                let mut index: std::collections::BTreeMap<String, Vec<Value>> = Default::default();
                let mut sorted: Vec<(&String, &(String, std::collections::BTreeSet<String>))> = artists.iter().collect();
                sorted.sort_by_key(|(_, (n, _))| plain(n));
                for (id, (n, a)) in sorted {
                    index.entry(index_key(n)).or_default().push(json!({ "id": id, "name": n, "albumCount": a.len() }));
                }
                let key = if name == "getArtists" { "artists" } else { "indexes" };
                let idx: Vec<Value> = index.into_iter().map(|(k, v)| json!({ "name": k, "artist": v })).collect();
                Ok(json!({ key: { "ignoredArticles": "The A An", "index": idx } }))
            }
            "getArtist" => {
                let id = id()?;
                let mine: Vec<Song> = songs.iter().filter(|s| s.artist_id == id).cloned().collect();
                let first = mine.first().ok_or_else(|| not_found("artist"))?;
                let al: Vec<Album> = albums(&mine);
                Ok(json!({ "artist": { "id": id, "name": first.artist, "albumCount": al.len(), "album": al.iter().map(|a| album_json(a, false)).collect::<Vec<_>>() } }))
            }
            "getAlbum" => {
                let id = id()?;
                let a = albums(&songs).into_iter().find(|a| a.id == id).ok_or_else(|| not_found("album"))?;
                Ok(json!({ "album": album_json(&a, true) }))
            }
            "getSong" => {
                let id = id()?;
                let s = songs.iter().find(|s| s.id == id).ok_or_else(|| not_found("song"))?;
                Ok(json!({ "song": song_json(s) }))
            }
            "getAlbumList2" | "getAlbumList" => {
                let mut al = albums(&songs);
                match req.param("type").as_deref().unwrap_or("alphabeticalByName") {
                    "newest" | "recent" => al.sort_by_key(|a| std::cmp::Reverse(a.added)),
                    "alphabeticalByArtist" => al.sort_by_key(|a| (plain(&a.artist), plain(&a.name))),
                    "byYear" => al.sort_by_key(|a| a.year),
                    "alphabeticalByName" | "random" | "frequent" | "highest" | "starred" => al.sort_by_key(|a| plain(&a.name)),
                    other => return Err(Fail(E_GENERIC, format!("no list of type {other}"))),
                }
                let (size, offset) = (limit(req, "size", 10), limit(req, "offset", 0));
                let list: Vec<Value> = al.iter().skip(offset).take(size).map(|a| album_json(a, false)).collect();
                let key = if name == "getAlbumList2" { "albumList2" } else { "albumList" };
                Ok(json!({ key: { "album": list } }))
            }
            "getPlaylists" => {
                let p: Vec<Value> = self.library.playlists().iter().map(|p| json!({
                    "id": p.id, "name": p.name, "songCount": p.songs.len(), "owner": self.login.user, "public": false,
                    "created": iso(p.changed), "changed": iso(p.changed),
                })).collect();
                Ok(json!({ "playlists": { "playlist": p } }))
            }
            "getPlaylist" => {
                let id = id()?;
                let p = self.library.playlists().into_iter().find(|p| p.id == id).ok_or_else(|| not_found("playlist"))?;
                let entries: Vec<Value> = p.songs.iter().filter_map(|i| songs.iter().find(|s| &s.id == i)).map(song_json).collect();
                Ok(json!({ "playlist": { "id": p.id, "name": p.name, "songCount": entries.len(), "owner": self.login.user, "public": false,
                    "created": iso(p.changed), "changed": iso(p.changed), "entry": entries } }))
            }
            "search3" | "search2" => {
                let q = plain(req.param("query").unwrap_or_default().trim_matches('"'));
                let has = |t: &str| q.is_empty() || plain(t).contains(&q);
                let (ac, al, sc) = (limit(req, "artistCount", 20), limit(req, "albumCount", 20), limit(req, "songCount", 20));
                let (ao, lo, so) = (limit(req, "artistOffset", 0), limit(req, "albumOffset", 0), limit(req, "songOffset", 0));
                let mut seen = std::collections::BTreeSet::new();
                let artists: Vec<Value> = songs.iter().filter(|s| has(&s.artist) && seen.insert(s.artist_id.clone()))
                    .skip(ao).take(ac).map(|s| json!({ "id": s.artist_id, "name": s.artist })).collect();
                let a: Vec<Value> = albums(&songs).iter().filter(|a| has(&a.name)).skip(lo).take(al).map(|a| album_json(a, false)).collect();
                let s: Vec<Value> = songs.iter().filter(|s| has(&s.title)).skip(so).take(sc).map(song_json).collect();
                let key = if name == "search3" { "searchResult3" } else { "searchResult2" };
                Ok(json!({ key: { "artist": artists, "album": a, "song": s } }))
            }
            "getUser" => Ok(json!({ "user": { "username": self.login.user, "scrobblingEnabled": false, "adminRole": false, "settingsRole": false,
                "downloadRole": true, "uploadRole": false, "playlistRole": false, "coverArtRole": false, "commentRole": false,
                "podcastRole": false, "streamRole": true, "jukeboxRole": false, "shareRole": false, "videoConversionRole": false } })),
            // nothing is kept of a play from here: history is Commonty's own
            "scrobble" | "star" | "unstar" | "setRating" | "updatePlaylist" | "createPlaylist" | "deletePlaylist" =>
                Err(Fail(E_GENERIC, "this server only reads: change it in Commonty".into())),
            _ => Err(Fail(E_GENERIC, format!("{name} is not served"))),
        }
    }

    fn stream(&self, req: &Request) -> Response {
        let Some(id) = req.param("id") else { return Response::bare(400) };
        let Some(song) = self.library.song(&id) else { return Response::bare(404) };
        // Range: bytes=a-b
        let (start, end) = match req.header("range").and_then(|r| r.strip_prefix("bytes=")) {
            Some(r) => {
                let (a, b) = r.split_once('-').unwrap_or((r, ""));
                match (a.parse::<u64>(), b.parse::<u64>()) {
                    (Ok(a), Ok(b)) => (a, Some(b)),
                    (Ok(a), Err(_)) if b.is_empty() => (a, None),
                    _ => return Response::bare(416),
                }
            }
            None => (0, None),
        };
        let ranged = req.header("range").is_some();
        let want = end.map_or(MOST_STREAM, |e| e.saturating_sub(start).saturating_add(1)).min(MOST_STREAM);
        match self.library.read(&id, start, want) {
            Ok((bytes, total)) if !bytes.is_empty() => {
                let last = start + bytes.len() as u64 - 1;
                let r = Response::new(if ranged { 206 } else { 200 })
                    .with("content-type", &song.content_type)
                    .with("accept-ranges", "bytes")
                    .with("cache-control", "no-store");
                if ranged { r.with("content-range", &format!("bytes {start}-{last}/{total}")).body(bytes) }
                else { r.with("content-length", &total.to_string()).body(bytes) }
            }
            Ok(_) => Response::bare(416),
            Err(_) => Response::bare(503),
        }
    }

    fn cover(&self, req: &Request) -> Response {
        let Some(id) = req.param("id") else { return Response::bare(400) };
        // a client asks by an album's or a song's cover name
        match self.library.art(&id) {
            Some((bytes, kind)) => Response::new(200).with("content-type", &kind).with("cache-control", "no-store").body(bytes),
            None => Response::bare(404),
        }
    }
}

fn envelope(ok: bool, body: Value, error: Option<(u32, &str)>) -> Value {
    let mut o = Map::new();
    o.insert("status".into(), json!(if ok { "ok" } else { "failed" }));
    o.insert("version".into(), json!(VERSION));
    o.insert("type".into(), json!("commonty"));
    o.insert("serverVersion".into(), json!(env!("CARGO_PKG_VERSION")));
    o.insert("openSubsonic".into(), json!(true));
    if let Value::Object(m) = body { o.extend(m); }
    if let Some((code, message)) = error { o.insert("error".into(), json!({ "code": code, "message": message })); }
    json!({ "subsonic-response": Value::Object(o) })
}

/// The answer in the format asked for (`f=json`, else XML as Subsonic's default).
fn render(req: &Request, v: &Value) -> Response {
    match req.param("f").as_deref() {
        Some("json") => Response::json(200, v),
        Some("jsonp") => Response::json(200, v),
        _ => Response::text(200, "text/xml; charset=utf-8", xml::document(&v["subsonic-response"])),
    }
}

impl Handler for Subsonic {
    fn handle(&self, req: &Request, ctx: &Ctx) -> Response {
        // /rest/<name> or /rest/<name>.view
        let Some(rest) = ctx.path.strip_prefix("/rest/") else { return Response::bare(404) };
        let name = rest.strip_suffix(".view").unwrap_or(rest);
        if req.method != "GET" && req.method != "POST" { return Response::bare(405); }
        if let Err(Fail(code, m)) = self.check(req) {
            return render(req, &envelope(false, json!({}), Some((code, &m))));
        }
        let streaming = matches!(name, "stream" | "download");
        if !self.library.available() {
            let queued = streaming && req.param("id").is_some_and(|id| self.library.may_stream_locked(&id));
            if !queued { return Response::bare(401); }
        }
        match name {
            "stream" | "download" => self.stream(req),
            "getCoverArt" => self.cover(req),
            _ => match self.answer(name, req) {
                Ok(body) => render(req, &envelope(true, body, None)),
                Err(Fail(code, m)) => render(req, &envelope(false, json!({}), Some((code, &m)))),
            },
        }
    }
}
