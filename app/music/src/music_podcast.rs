//! Podcasts in the app (docs/design/music.md, Sources beyond the library):
//! a feed fetched from this device, read (commonty_music_core::podcast),
//! followed in the person's own storage (store `Subscriptions`) and an
//! episode played by ranges straight from its server (music_remote.rs):
//! nothing of it is kept in the library or on a disk, and no service is
//! told anything but the address the person gave. A feed's text and its
//! addresses are somebody else's: only web addresses, never one of this
//! computer's own network, every answer bounded.
use crate::music_remote::{local_host, Remote};
use commonty_music_core::entry::{Track, TrackRef};
use commonty_music_core::podcast::{self, Episode, Show};
use commonty_music_core::tags::{Codec, Container, Read, Tags};
use commonty_music_play::{FileHandle, Item, RangeSource};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The space an episode's `TrackRef` is in: the web's, not a library's.
pub(crate) const SPACE: &str = "podcast";

/// How a feed is fetched: the app's is HTTP, a test's a table.
pub(crate) trait Feeds {
    fn text(&self, url: &str) -> Result<String, String>;
}

pub(crate) struct Web;
impl Feeds for Web {
    fn text(&self, url: &str) -> Result<String, String> {
        if !(url.starts_with("https://") || url.starts_with("http://")) { return Err("not a web address".into()); }
        if local_host(url) { return Err("an address on this computer's own network is not asked".into()); }
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).max_redirects(5).user_agent(commonty_music_core::lookup::USER_AGENT).build().into();
        let body = agent.get(url).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(podcast::MOST_FEED as u64).read_to_vec().map_err(|e| e.to_string())?;
        String::from_utf8(body).map_err(|_| "that feed is not text".to_string())
    }
}

/// An episode's id for the player: the feed and the episode's own id, hashed.
fn id_of(feed: &str, episode: &str) -> String {
    let h = blake3::hash(format!("{feed}\n{episode}").as_bytes());
    format!("p{}", &hex::encode(h.as_bytes())[..30])
}

/// What the player needs of an episode played: its address and its look.
pub(crate) struct Playing {
    pub feed: String,
    pub episode: String,
    pub title: String,
    pub show: String,
    pub seconds: Option<u64>,
    pub mime: Option<String>,
}

fn playing() -> &'static Mutex<HashMap<String, Arc<Playing>>> {
    static P: OnceLock<Mutex<HashMap<String, Arc<Playing>>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// The episode as the window lists it.
fn episode_json(feed: &str, e: &Episode, place: Option<&commonty_music_store::mine::Played>) -> Value {
    json!({ "id": e.id, "title": e.title, "description": e.description, "published": e.published, "seconds": e.seconds, "bytes": e.bytes,
        "play": id_of(feed, &e.id), "ms": place.map(|p| p.ms), "done": place.is_some_and(|p| p.done) })
}

pub(crate) fn show_json(feed: &str, s: &Show, played: &std::collections::BTreeMap<String, commonty_music_store::mine::Played>) -> Value {
    let mut s = s.clone();
    podcast::newest_first(&mut s);
    json!({ "feed": feed, "title": s.title, "author": s.author, "description": s.description, "image": s.image,
        "episodes": s.episodes.iter().map(|e| episode_json(feed, e, played.get(&e.id))).collect::<Vec<_>>() })
}

/// The feed fetched and read, and (for `follow`) taken into the person's podcasts.
pub(crate) fn read(feeds: &dyn Feeds, url: &str) -> Result<Show, String> {
    podcast::read_feed(&feeds.text(url)?)
}

/// An episode made ready to play: its server asked for its size (and refused
/// if it does not do ranges), and registered under the id the queue holds.
pub(crate) fn prepare(feed: &str, show: &Show, episode: &str, open: &dyn Fn(&str) -> std::io::Result<Remote>) -> Result<(TrackRef, Arc<Remote>), String> {
    let e = show.episodes.iter().find(|e| e.id == episode).ok_or("no such episode")?;
    let remote = Arc::new(open(&e.audio).map_err(|x| x.to_string())?);
    let id = id_of(feed, episode);
    playing().lock().unwrap_or_else(|x| x.into_inner()).insert(id.clone(), Arc::new(Playing {
        feed: feed.into(), episode: episode.into(), title: e.title.clone(), show: show.title.clone(), seconds: e.seconds, mime: e.mime.clone(),
    }));
    // the opened source is the one the queue's item reads
    sources().lock().unwrap_or_else(|x| x.into_inner()).insert(id.clone(), remote.clone());
    Ok((TrackRef::new(SPACE, &id), remote))
}

/// A song of another server made ready to play: its look and its opened stream, registered under an id the queue holds.
pub(crate) fn register_stream(key: &str, title: &str, show: &str, mime: Option<&str>, seconds: Option<u64>, remote: Arc<Remote>) -> String {
    let id = id_of("server", key);
    playing().lock().unwrap_or_else(|x| x.into_inner()).insert(id.clone(), Arc::new(Playing {
        feed: String::new(), episode: String::new(), title: title.into(), show: show.into(), seconds, mime: mime.map(str::to_string),
    }));
    sources().lock().unwrap_or_else(|x| x.into_inner()).insert(id.clone(), remote);
    id
}

/// A radio station's stream: endless, with no size, read forward only.
struct Station(String, bool);
struct Forward<R>(std::sync::Mutex<R>);
impl<R: std::io::Read> std::io::Read for Forward<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> { self.0.get_mut().unwrap_or_else(|e| e.into_inner()).read(buf) }
}
impl FileHandle for Station {
    fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> { Err(std::io::Error::other("a live stream is not opened by range")) }
    fn live(&self) -> Option<std::io::Result<Box<dyn std::io::Read + Send + Sync>>> {
        let (url, allow_local) = (self.0.as_str(), self.1);
        Some((|| {
            if !(url.starts_with("https://") || url.starts_with("http://")) { return Err(std::io::Error::other("not a web address")); }
            if !allow_local && local_host(url) { return Err(std::io::Error::other("an address on this computer's own network is not asked")); }
            // no timeout over the whole answer: it does not end; a stall of the connection does
            let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_recv_body(Some(Duration::from_secs(30)))
                .http_status_as_error(true).max_redirects(5).user_agent("Commonty").build().into();
            // the stream's own words (titles inside it) are not asked for
            let resp = agent.get(url).header("Icy-MetaData", "0").call().map_err(std::io::Error::other)?;
            let reader = resp.into_body().into_reader();
            Ok(Box::new(Forward(std::sync::Mutex::new(reader))) as Box<dyn std::io::Read + Send + Sync>)
        })())
    }
}

type Stations = Mutex<HashMap<String, (Arc<Playing>, Arc<Station>)>>;
fn stations() -> &'static Stations {
    static S: OnceLock<Stations> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// A station made ready to play: registered under an id the queue holds. Nothing is asked of it until it plays.
pub(crate) fn register_station(name: &str, mime: Option<&str>, url: &str, allow_local: bool) -> Result<TrackRef, String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) { return Err("not a web address".into()); }
    let id = id_of("station", url);
    let p = Arc::new(Playing { feed: String::new(), episode: String::new(), title: name.into(), show: "Radio".into(), seconds: None, mime: mime.map(str::to_string) });
    stations().lock().unwrap_or_else(|x| x.into_inner()).insert(id.clone(), (p.clone(), Arc::new(Station(url.into(), allow_local))));
    playing().lock().unwrap_or_else(|x| x.into_inner()).insert(id.clone(), p);
    Ok(TrackRef::new(SPACE, &id))
}

/// Locked: no episode stays open for the player, which was told to drop its queue
pub(crate) fn forget() {
    playing().lock().unwrap_or_else(|e| e.into_inner()).clear();
    sources().lock().unwrap_or_else(|e| e.into_inner()).clear();
    stations().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

fn sources() -> &'static Mutex<HashMap<String, Arc<Remote>>> {
    static S: OnceLock<Mutex<HashMap<String, Arc<Remote>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

struct Web1(Arc<Remote>);
impl FileHandle for Web1 {
    fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> { Ok(self.0.clone()) }
}

/// The player's item for an episode prepared: its look made up from the feed,
/// its audio the server's, read by ranges.
pub(crate) fn item(r: &TrackRef) -> Option<Item> {
    if let Some((p, st)) = stations().lock().unwrap_or_else(|e| e.into_inner()).get(&r.id).cloned() {
        let (container, codec) = match p.mime.as_deref() {
            Some(m) if m.contains("aac") || m.contains("mp4") => (Container::Mp4, Codec::Aac),
            Some(m) if m.contains("ogg") => (Container::Ogg, Codec::Vorbis),
            _ => (Container::Mp3, Codec::Mp3),
        };
        let read = Read { container, codec, rate: 44_100, channels: 2, depth: None, length_ms: None, bitrate: None, delay: 0, padding: 0,
            tags: Tags { title: Some(p.title.clone()), artists: vec!["Radio".into()], album: Some("Radio".into()), ..Default::default() }, pictures: vec![], lyrics: Default::default() };
        let track = Track::from_read(&r.id, "00000000000000000000000000000000", 0, &read, 0);
        return Some(Item { track_ref: r.clone(), original: st, small: None, track });
    }
    let p = playing().lock().unwrap_or_else(|e| e.into_inner()).get(&r.id).cloned()?;
    let src = sources().lock().unwrap_or_else(|e| e.into_inner()).get(&r.id).cloned()?;
    let (container, codec) = match p.mime.as_deref().or(Some("audio/mpeg")) {
        Some(m) if m.contains("mp4") || m.contains("m4a") || m.contains("aac") => (Container::Mp4, Codec::Aac),
        Some(m) if m.contains("ogg") || m.contains("opus") => (Container::Ogg, Codec::Vorbis),
        Some(m) if m.contains("flac") => (Container::Flac, Codec::Flac),
        Some(m) if m.contains("wav") => (Container::Wav, Codec::Pcm),
        _ => (Container::Mp3, Codec::Mp3),
    };
    let read = Read { container, codec, rate: 44_100, channels: 2, depth: None, length_ms: p.seconds.map(|s| s * 1000), bitrate: None, delay: 0, padding: 0,
        tags: Tags { title: Some(p.title.clone()), artists: vec![p.show.clone()], album: Some(p.show.clone()), ..Default::default() }, pictures: vec![], lyrics: Default::default() };
    let track = Track::from_read(&r.id, "00000000000000000000000000000000", src.size(), &read, 0);
    Some(Item { track_ref: r.clone(), original: Arc::new(Web1(src)), small: None, track })
}

/// Who is playing, for the place to be kept.
pub(crate) fn who(id: &str) -> Option<Arc<Playing>> { playing().lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned() }

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Table(BTreeMap<&'static str, String>);
    impl Feeds for Table {
        fn text(&self, url: &str) -> Result<String, String> { self.0.get(url).cloned().ok_or_else(|| "404".to_string()) }
    }

    const FEED: &str = "<rss><channel><title>Field Notes</title><itunes:author>Anna</itunes:author>\
        <item><title>One</title><guid>g1</guid><pubDate>Mon, 02 Jun 2025 12:00:00 GMT</pubDate><enclosure url=\"https://cdn.example.test/1.mp3\" type=\"audio/mpeg\"/><itunes:duration>61</itunes:duration></item>\
        <item><title>Two</title><guid>g2</guid><pubDate>Tue, 10 Jun 2025 12:00:00 GMT</pubDate><enclosure url=\"https://cdn.example.test/2.mp3\"/></item></channel></rss>";

    #[test]
    fn a_feed_is_read_and_listed_newest_first_with_where_the_person_got_to() {
        let feeds = Table([("https://f.test/a.xml", FEED.to_string())].into());
        let show = read(&feeds, "https://f.test/a.xml").unwrap();
        let mut played = BTreeMap::new();
        played.insert("g1".to_string(), commonty_music_store::mine::Played { ms: 30_000, done: false, at: 5 });
        let v = show_json("https://f.test/a.xml", &show, &played);
        let eps = v["episodes"].as_array().unwrap();
        assert_eq!((eps[0]["title"].as_str(), eps[1]["title"].as_str()), (Some("Two"), Some("One")));
        assert_eq!((eps[1]["ms"].as_u64(), eps[1]["done"].as_bool(), eps[0]["ms"].is_null()), (Some(30_000), Some(false), true));
        // the id the player holds is the same for the same episode, and differs between feeds
        assert_eq!(eps[0]["play"], json!(id_of("https://f.test/a.xml", "g2")));
        assert_ne!(id_of("https://f.test/a.xml", "g2"), id_of("https://f.test/b.xml", "g2"));
        assert!(read(&feeds, "https://f.test/missing.xml").is_err());
        assert!(read(&Table([("x", "<html/>".into())].into()), "x").is_err());
    }

    #[test]
    fn an_episode_on_this_computers_own_network_or_a_server_without_ranges_is_not_played() {
        let show = podcast::read_feed(&FEED.replace("https://cdn.example.test/1.mp3", "http://127.0.0.1:9/1.mp3")).unwrap();
        let open = |u: &str| Remote::open(u);
        assert!(prepare("f", &show, "g1", &open).is_err());
        assert!(prepare("f", &show, "none", &open).is_err());
        // an episode that was prepared is playable as an item; one that was not, is not
        assert!(item(&TrackRef::new(SPACE, "pnothing")).is_none());
        assert!(Web.text("http://localhost/feed").is_err() && Web.text("file:///etc/passwd").is_err());
    }

    #[test]
    fn a_station_is_read_forward_from_its_own_stream_asking_for_no_inline_titles() {
        use std::io::{BufRead, BufReader, Read as _, Write as _};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(String::new()));
        let seen = asked.clone();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = l.accept() {
                let mut r = BufReader::new(c.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    seen.lock().unwrap().push_str(&line.to_lowercase());
                }
                let _ = write!(c, "HTTP/1.0 200 OK\r\ncontent-type: audio/mpeg\r\n\r\nENDLESS-BYTES");
            }
        });
        let r = register_station("Test FM", Some("audio/mpeg"), &format!("http://127.0.0.1:{port}/live"), true).unwrap();
        let item = item(&r).unwrap();
        assert_eq!(item.track.size, 0, "a station has no size");
        assert!(item.original.open().is_err(), "never opened by range");
        let mut stream = item.original.live().unwrap().unwrap();
        let mut got = String::new();
        stream.read_to_string(&mut got).unwrap();
        assert_eq!(got, "ENDLESS-BYTES");
        assert!(asked.lock().unwrap().contains("icy-metadata: 0"), "{}", asked.lock().unwrap());
        // a station that is not a web address is not registered
        assert!(register_station("x", None, "file:///etc/passwd", true).is_err());
    }
}
