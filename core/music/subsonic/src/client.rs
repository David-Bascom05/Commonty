//! Another OpenSubsonic server as a source (music.md, Sources beyond the
//! library): the addresses to ask and what is read of its answers. No I/O.
//! The password is never sent: each address carries the salted token
//! (`t` = md5(password + salt), `s` = the salt), the way every server since
//! API 1.13 accepts. What a server says is somebody else's text: lengths
//! are bounded, lists are cut, and an address it gives is never followed
//! (only ids it gave are asked for, on the server the person named).

use commonty_loopback::md5::md5;
use serde_json::Value;

pub const MOST_ITEMS: usize = 500;
const MOST_TEXT: usize = 300;
const API: &str = "1.16.1";

/// A server the person added: its address, the account and its password.
#[derive(Clone)]
pub struct Server {
    base: String,
    user: String,
    password: String,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Server({})", self.base) }
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl Server {
    /// `base` is the server's address ("https://music.example/", with or
    /// without the trailing slash); only http and https, no login in it.
    pub fn new(base: &str, user: &str, password: &str) -> Result<Server, String> {
        let base = base.trim().trim_end_matches('/');
        let rest = base.strip_prefix("https://").or_else(|| base.strip_prefix("http://")).ok_or("a server's address starts with https:// or http://")?;
        if rest.is_empty() || rest.contains('@') || base.chars().any(|c| c.is_control() || c == ' ' || c == '?' || c == '#') || base.len() > 300 {
            return Err("that is not a server address".into());
        }
        if user.is_empty() || user.len() > 100 || password.len() > 300 { return Err("the account or password is not usable".into()); }
        Ok(Server { base: base.into(), user: user.into(), password: password.into() })
    }

    /// Whether the address is plain http: said to the person, since what is
    /// played and asked travels in the open (the password does not).
    pub fn is_plain_http(&self) -> bool { self.base.starts_with("http://") }

    /// The address of `method` with `params`, signed with `salt` (random, from the caller).
    pub fn url(&self, method: &str, salt: &str, params: &[(&str, &str)]) -> String {
        let token = hex(&md5(format!("{}{}", self.password, salt).as_bytes()));
        let mut u = format!("{}/rest/{}?u={}&t={}&s={}&v={API}&c=Commonty&f=json", self.base, method, encode(&self.user), token, encode(salt));
        for (k, v) in params { u.push_str(&format!("&{}={}", encode(k), encode(v))); }
        u
    }

    pub fn stream(&self, id: &str, salt: &str) -> String { self.url("stream", salt, &[("id", id)]) }
    pub fn cover(&self, id: &str, size: u32, salt: &str) -> String { self.url("getCoverArt", salt, &[("id", id), ("size", &size.to_string())]) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// its album's id there, when the server says it
    pub album_id: Option<String>,
    pub track: Option<u32>,
    pub seconds: Option<u64>,
    pub bytes: Option<u64>,
    pub suffix: String,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub year: Option<u32>,
    pub cover: Option<String>,
}

fn text(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).take(MOST_TEXT).collect() }
fn id(v: &Value) -> Option<String> {
    let s = v["id"].as_str().map(str::to_string).or_else(|| v["id"].as_u64().map(|n| n.to_string()))?;
    (!s.is_empty() && s.len() <= 200).then_some(s)
}

/// The `subsonic-response` of an answer, or the server's own reason it failed.
pub fn response(answer: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(answer).map_err(|_| "that server did not answer in the Subsonic way".to_string())?;
    let r = &v["subsonic-response"];
    match r["status"].as_str() {
        Some("ok") => Ok(r.clone()),
        Some(_) => Err(match r["error"]["code"].as_u64() { Some(40) | Some(41) => "the account or password was refused".to_string(), _ => text(&r["error"], "message") }),
        None => Err("that server did not answer in the Subsonic way".into()),
    }
}

fn song(v: &Value) -> Option<Song> {
    if v["isDir"].as_bool() == Some(true) { return None; }
    Some(Song { id: id(v)?, title: text(v, "title"), artist: text(v, "artist"), album: text(v, "album"), album_id: v["albumId"].as_str().filter(|a| a.len() <= 200).map(str::to_string), track: v["track"].as_u64().map(|n| n as u32),
        seconds: v["duration"].as_u64(), bytes: v["size"].as_u64(), suffix: text(v, "suffix"), cover: v["coverArt"].as_str().filter(|c| c.len() <= 200).map(str::to_string) })
}

fn album(v: &Value) -> Option<Album> {
    Some(Album { id: id(v)?, name: { let n = text(v, "name"); if n.is_empty() { text(v, "title") } else { n } }, artist: text(v, "artist"),
        year: v["year"].as_u64().map(|n| n as u32), cover: v["coverArt"].as_str().filter(|c| c.len() <= 200).map(str::to_string) })
}

/// `getAlbumList2` (a page of albums).
pub fn albums(answer: &str) -> Result<Vec<Album>, String> {
    let r = response(answer)?;
    Ok(r["albumList2"]["album"].as_array().map(|a| a.iter().filter_map(album).take(MOST_ITEMS).collect()).unwrap_or_default())
}

/// `getAlbum`: the album and its songs in play order.
pub fn album_songs(answer: &str) -> Result<(Album, Vec<Song>), String> {
    let r = response(answer)?;
    let a = album(&r["album"]).ok_or("no such album")?;
    let mut songs: Vec<Song> = r["album"]["song"].as_array().map(|s| s.iter().filter_map(song).take(MOST_ITEMS).collect()).unwrap_or_default();
    songs.sort_by_key(|s| s.track.unwrap_or(u32::MAX));
    Ok((a, songs))
}

/// `getSong`: one song by its id.
pub fn one_song(answer: &str) -> Result<Song, String> {
    song(&response(answer)?["song"]).ok_or_else(|| "no such song".into())
}

/// `search3`: albums and songs.
pub fn search(answer: &str) -> Result<(Vec<Album>, Vec<Song>), String> {
    let r = response(answer)?;
    let s = &r["searchResult3"];
    Ok((s["album"].as_array().map(|a| a.iter().filter_map(album).take(MOST_ITEMS).collect()).unwrap_or_default(),
        s["song"].as_array().map(|a| a.iter().filter_map(song).take(MOST_ITEMS).collect()).unwrap_or_default()))
}
