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
use commonty_music_play::{FileHandle, Item, Of, Player, RangeSource};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// What is ready to play from the web, by the id the queue holds: its look
/// and its opened stream. The app keeps them in the sitting's memory, so a
/// lock lets them go; a test in a table
pub(crate) trait Ready {
    fn put(&self, id: &str, playing: Arc<Playing>, source: Arc<Remote>);
    fn get(&self, id: &str) -> Option<Pair>;
    /// Its start is here before a press: those longest ago let theirs go
    fn ahead(&self, _: &Arc<Remote>) {}
    /// This one was pressed: what is on its way for the others stops, and leaves it the line
    fn pressed(&self, _id: &str) {}
    /// An item of the Internet Archive as it last said its files (and when), and its pictures: also of the sitting
    fn files(&self, id: &str) -> Option<(std::time::Instant, ArchiveFiles)>;
    fn keep_files(&self, id: &str, l: ArchiveFiles);
    /// A feed as it was last read, and a server's album as it last said it: of the sitting, for `KEEP_FOR`
    fn show(&self, url: &str) -> Option<Arc<Show>>;
    fn keep_show(&self, url: &str, s: Arc<Show>);
    fn album(&self, key: &str) -> Option<ServerAlbum>;
    fn keep_album(&self, key: &str, a: ServerAlbum);
    /// Whose turn it is to open the file `id`: a press while it is being opened ahead waits for that, and opens no second
    fn turn(&self, id: &str) -> Arc<std::sync::Mutex<()>>;
    fn picture(&self, name: &str) -> Option<Arc<Vec<u8>>>;
    fn keep_picture(&self, name: &str, bytes: Arc<Vec<u8>>);
}

/// An Archive item and its audio files
pub(crate) type ArchiveFiles = (commonty_music_core::archive::Item, Vec<commonty_music_core::archive::File>);

/// An album of another server and its songs
pub(crate) type ServerAlbum = Arc<(commonty_music_subsonic::client::Album, Vec<commonty_music_subsonic::client::Song>)>;

/// How long what a page showed is what a press on it goes by, and its source is not asked again.
pub(crate) const KEEP_FOR: Duration = Duration::from_secs(15 * 60);

/// Answers kept for `KEEP_FOR`, some of them.
pub(crate) struct Lately<T>(HashMap<String, (std::time::Instant, T)>);
impl<T> Default for Lately<T> { fn default() -> Self { Lately(HashMap::new()) } }
impl<T: Clone> Lately<T> {
    pub(crate) fn get(&self, key: &str) -> Option<T> { self.0.get(key).filter(|(at, _)| at.elapsed() < KEEP_FOR).map(|(_, x)| x.clone()) }
    pub(crate) fn put(&mut self, key: &str, x: T) { if self.0.len() >= 64 { self.0.clear(); } self.0.insert(key.into(), (std::time::Instant::now(), x)); }
}
#[derive(Default)]
struct Told(Lately<Arc<Show>>, Lately<ServerAlbum>, Lately<Turn>);
type Turn = Arc<std::sync::Mutex<()>>;
impl Told { fn turn(&mut self, id: &str) -> Turn { self.2.get(id).unwrap_or_else(|| { let t = Turn::default(); self.2.put(id, t.clone()); t }) } }
impl commonty_app_device::sitting::OfSitting for Told {
    const APP: &'static str = "music";
}

/// What is ready of one: its look and its stream
pub(crate) type Pair = (Arc<Playing>, Arc<Remote>);

#[derive(Default)]
pub(crate) struct Readied(HashMap<String, Pair>, HashMap<String, (std::time::Instant, ArchiveFiles)>, HashMap<String, Arc<Vec<u8>>>, std::collections::VecDeque<std::sync::Weak<Remote>>);
/// What the pictures of a sitting may weigh together
const PICTURES: usize = 64 << 20;
/// How many songs keep a start asked for ahead, some 128 KB each
const AHEAD: usize = 40;
impl Readied {
    fn leave_all_but(&mut self, id: &str) {
        let this = self.0.get(id).map(|p| p.1.clone());
        for (_, r) in self.0.values() { if !this.as_ref().is_some_and(|t| Arc::ptr_eq(t, r)) { r.ahead(false); } }
    }
}
impl commonty_app_device::sitting::OfSitting for Readied {
    const APP: &'static str = "music";
}
impl Ready for commonty_app_device::sitting::Sitting {
    fn put(&self, id: &str, playing: Arc<Playing>, source: Arc<Remote>) {
        self.memory(|r: &mut Readied| r.0.insert(id.to_string(), (playing, source)));
    }
    fn get(&self, id: &str) -> Option<Pair> { self.memory(|r: &mut Readied| r.0.get(id).cloned()).flatten() }
    fn ahead(&self, r: &Arc<Remote>) {
        self.memory(|m: &mut Readied| {
            m.3.retain(|x| x.upgrade().is_some_and(|x| !Arc::ptr_eq(&x, r)));
            m.3.push_back(Arc::downgrade(r));
            r.ahead(true);
            while m.3.len() > AHEAD { if let Some(old) = m.3.pop_front().and_then(|w| w.upgrade()) { old.forget(); } }
        });
    }
    fn pressed(&self, id: &str) { self.memory(|m: &mut Readied| m.leave_all_but(id)); }
    fn files(&self, id: &str) -> Option<(std::time::Instant, ArchiveFiles)> { self.memory(|r: &mut Readied| r.1.get(id).cloned()).flatten() }
    fn keep_files(&self, id: &str, l: ArchiveFiles) {
        self.memory(|r: &mut Readied| { if r.1.len() >= 64 { r.1.clear(); } r.1.insert(id.to_string(), (std::time::Instant::now(), l)); });
    }
    fn show(&self, url: &str) -> Option<Arc<Show>> { self.memory(|t: &mut Told| t.0.get(url)).flatten() }
    fn keep_show(&self, url: &str, s: Arc<Show>) { self.memory(|t: &mut Told| t.0.put(url, s)); }
    fn album(&self, key: &str) -> Option<ServerAlbum> { self.memory(|t: &mut Told| t.1.get(key)).flatten() }
    fn keep_album(&self, key: &str, a: ServerAlbum) { self.memory(|t: &mut Told| t.1.put(key, a)); }
    fn turn(&self, id: &str) -> Turn { self.memory(|t: &mut Told| t.turn(id)).unwrap_or_default() }
    fn picture(&self, name: &str) -> Option<Arc<Vec<u8>>> { self.memory(|r: &mut Readied| r.2.get(name).cloned()).flatten() }
    fn keep_picture(&self, name: &str, bytes: Arc<Vec<u8>>) {
        self.memory(|r: &mut Readied| { if r.2.len() >= 300 || r.2.values().map(|p| p.len()).sum::<usize>() + bytes.len() > PICTURES { r.2.clear(); } r.2.insert(name.to_string(), bytes); });
    }
}

/// The space an episode's `TrackRef` is in: the web's, not a library's.
pub(crate) const SPACE: &str = "podcast";

/// How a feed is fetched: the app's is HTTP, a test's a table.
pub(crate) trait Feeds {
    fn text(&self, url: &str) -> Result<String, String>;
    /// A picture's bytes, at most `most`; not every table has them
    fn picture(&self, _url: &str, _most: u64) -> Result<Vec<u8>, String> { Err("no pictures here".into()) }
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
    fn picture(&self, url: &str, most: u64) -> Result<Vec<u8>, String> {
        if !url.starts_with("https://") { return Err("not a web address".into()); }
        if local_host(url) { return Err("an address on this computer's own network is not asked".into()); }
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).max_redirects(3).user_agent(commonty_music_core::lookup::USER_AGENT).build().into();
        agent.get(url).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(most).read_to_vec().map_err(|e| e.to_string())
    }
}

/// An episode's id for the player: the feed and the episode's own id, hashed.
pub(crate) fn id_of(feed: &str, episode: &str) -> String {
    let h = blake3::hash(format!("{feed}\n{episode}").as_bytes());
    format!("p{}", &hex::encode(h.as_bytes())[..30])
}

/// What the player needs of an episode played: its address and its look.
#[derive(Default)]
pub(crate) struct Playing {
    pub feed: String,
    pub episode: String,
    /// what a stream of the Archive or another server was made ready under (empty for an episode)
    pub key: String,
    /// its own picture, as the window asks for it (`mu/<name>`)
    pub art: Option<String>,
    pub title: String,
    pub show: String,
    pub seconds: Option<u64>,
    pub mime: Option<String>,
    /// a catalogue's song: its source, record and song
    pub record: Option<Record>,
}
pub(crate) struct Record { pub source: String, pub id: String, pub song: String, /** its name and maker, as the player leads to them */ pub title: String, pub by: String }

/// What the window shows of one that plays or is queued.
pub(crate) fn look(p: &Playing) -> Value {
    let r = p.record.as_ref();
    json!({ "title": p.title, "show": p.show, "feed": p.feed, "episode": p.episode, "key": p.key, "art": p.art,
        "record": r.map(|r| json!({ "source": r.source, "id": r.id, "song": r.song, "title": r.title, "by": r.by })) })
}


/// How much of a description a list shows
const ABOUT: usize = 300;

/// An episode's chapters, from the feed or the file it names; none is no fault.
pub(crate) fn chapters(feeds: &dyn Feeds, s: &Show, id: &str) -> Result<Value, String> {
    let e = s.episodes.iter().find(|e| e.id == id).ok_or("that episode is not in its feed any more")?;
    let all = match &e.chapters_at { Some(at) if e.chapters.is_empty() => podcast::read_chapters(&feeds.text(at)?)?, _ => e.chapters.clone() };
    Ok(json!({ "chapters": all.iter().map(|c| json!({ "ms": c.ms, "title": c.title })).collect::<Vec<_>>() }))
}

/// One episode's page.
pub(crate) fn episode(feed: &str, s: &Show, id: &str, place: Option<&commonty_music_store::mine::Played>) -> Result<Value, String> {
    let e = s.episodes.iter().find(|e| e.id == id).ok_or("that episode is not in its feed any more")?;
    let mut v = episode_json(feed, e, place);
    v["description"] = json!(e.description);
    Ok(json!({ "feed": feed, "title": s.title, "image": s.image, "episode": v }))
}

/// The episode as the window lists it.
fn episode_json(feed: &str, e: &Episode, place: Option<&commonty_music_store::mine::Played>) -> Value {
    // its first words: the whole is on the episode's own page (`episode`)
    let about: String = e.description.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(ABOUT).collect();
    json!({ "id": e.id, "title": e.title, "about": about, "published": e.published, "seconds": e.seconds, "bytes": e.bytes,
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

/// The same, kept for what is pressed on the page that shows it.
pub(crate) fn read_anew(feeds: &dyn Feeds, hold: &dyn Ready, url: &str) -> Result<Arc<Show>, String> {
    let s = Arc::new(read(feeds, url)?);
    hold.keep_show(url, s.clone());
    Ok(s)
}
/// The feed as it was read a while ago, else read now.
pub(crate) fn lately(feeds: &dyn Feeds, hold: &dyn Ready, url: &str) -> Result<Arc<Show>, String> { hold.show(url).map_or_else(|| read_anew(feeds, hold, url), Ok) }

/// The most a podcast's picture may be: they are made for a shop's window
const MOST_PICTURE: u64 = 4 << 20;

/// A podcast's own picture, fetched once and kept in the sitting's memory: the
/// name the window asks for it under. `image` is its address when the feed
/// was just read, else the feed is asked.
pub(crate) fn cover(feeds: &dyn Feeds, hold: &dyn Ready, feed: &str, image: Option<&str>) -> Result<String, String> {
    let name = format!("pc-{}", id_of(feed, "cover"));
    if hold.picture(&name).is_some() { return Ok(name); }
    let url = match image { Some(u) => u.to_string(), None => lately(feeds, hold, feed)?.image.clone().ok_or("it has no picture")? };
    let bytes = feeds.picture(&url, MOST_PICTURE)?;
    if !crate::music_archive::is_picture(&bytes) { return Err("that is not a picture".into()); }
    hold.keep_picture(&name, Arc::new(bytes));
    Ok(name)
}

/// An episode made ready to play: its server asked for its size (and refused
/// if it does not do ranges), and registered under the id the queue holds.
pub(crate) fn prepare(feed: &str, show: &Show, episode: &str, open: &dyn Fn(&str) -> std::io::Result<Remote>, ready: &dyn Ready) -> Result<(TrackRef, Arc<Remote>), String> {
    let e = show.episodes.iter().find(|e| e.id == episode).ok_or("no such episode")?;
    let id = id_of(feed, episode);
    let turn = ready.turn(&id);
    let _mine = turn.lock().unwrap_or_else(|e| e.into_inner());
    // opened ahead, or played before: nothing is asked again
    if let Some((_, remote)) = ready.get(&id) { return Ok((TrackRef::new(SPACE, &id), remote)); }
    let remote = Arc::new(open(&e.audio).map_err(|x| x.to_string())?);
    // the opened source is the one the queue's item reads
    ready.put(&id, Arc::new(Playing {
        feed: feed.into(), episode: episode.into(), key: String::new(), art: show.image.as_ref().map(|_| format!("pc:{feed}")), title: e.title.clone(), show: show.title.clone(), seconds: e.seconds, mime: e.mime.clone(), record: None,
    }), remote.clone());
    Ok((TrackRef::new(SPACE, &id), remote))
}

/// An episode made ready before it is pressed: opened, and its first seconds fetched.
pub(crate) fn warm(feeds: &dyn Feeds, feed: &str, episode: &str, open: &dyn Fn(&str) -> std::io::Result<Remote>, ready: &dyn Ready) -> Result<(), String> {
    let (_, remote) = prepare(feed, &*lately(feeds, ready, feed)?, episode, open, ready)?;
    remote.prefetch(WARM_BYTES);
    Ok(())
}
/// What is fetched ahead of a file that was opened: enough for the player's first seconds.
pub(crate) const WARM_BYTES: u64 = 2 * crate::music_remote::BLOCK;

/// The id a stream made ready under `key` has.
pub(crate) fn stream_id(key: &str) -> String { id_of("server", key) }

/// A song of another server made ready to play: its look and its opened
/// stream, registered under an id the queue holds. `p` has its `key`.
pub(crate) fn register_stream(p: Playing, remote: Arc<Remote>, ready: &dyn Ready) -> String {
    let id = stream_id(&p.key);
    ready.put(&id, Arc::new(p), remote);
    id
}


struct Web1(Pair, crate::music_remote::Net);
impl FileHandle for Web1 {
    fn open(&self) -> std::io::Result<Arc<dyn RangeSource>> { Ok(Arc::new(crate::music_remote::Reading::new(self.0.1.for_playing(), self.1.clone()))) }
    // a public file, and nothing of the person's in its address
    fn plays_on(&self) -> bool { !self.0.1.is_own() }
    fn of(&self) -> Of { Of(Some(Arc::new(self.0.clone()))) }
}

/// Commonty is unlocked, and this queue played on: whose its episodes and songs are is known again, so that
/// the player shows it and an episode's place is kept.
pub(crate) fn back(ready: &dyn Ready, player: &Player) {
    for (track, of) in player.known() {
        if let Some(pair) = of.get::<Pair>() { ready.put(&track.id, pair.0.clone(), pair.1.clone()); }
    }
}

/// The player's item for an episode prepared: its look made up from the feed,
/// its audio the server's, read by ranges.
pub(crate) fn item(r: &TrackRef, ready: &dyn Ready, net: &crate::music_remote::Net) -> Option<Item> {
    let (p, src) = ready.get(&r.id)?;
    let (container, codec) = match p.mime.as_deref().or(Some("audio/mpeg")) {
        Some(m) if m.contains("mp4") || m.contains("m4a") || m.contains("aac") => (Container::Mp4, Codec::Aac),
        Some(m) if m.contains("ogg") || m.contains("opus") => (Container::Ogg, Codec::Vorbis),
        Some(m) if m.contains("flac") => (Container::Flac, Codec::Flac),
        Some(m) if m.contains("wav") => (Container::Wav, Codec::Pcm),
        _ => (Container::Mp3, Codec::Mp3),
    };
    let read = Read { container, codec, rate: 44_100, channels: 2, depth: None, length_ms: p.seconds.map(|s| s * 1000), bitrate: None, delay: 0, padding: 0,
        tags: Tags { title: Some(p.title.clone()), artists: vec![p.show.clone()], album: Some(p.record.as_ref().map_or(&p.show, |r| &r.title).clone()), album_artists: p.record.iter().map(|r| r.by.clone()).collect(), ..Default::default() }, pictures: vec![], lyrics: Default::default() };
    let track = Track::from_read(&r.id, "00000000000000000000000000000000", src.size(), &read, 0);
    Some(Item { track_ref: r.clone(), original: Arc::new(Web1((p, src), net.clone())), small: None, track })
}

/// Who is playing, for the place to be kept.
pub(crate) fn who(id: &str, ready: &dyn Ready) -> Option<Arc<Playing>> { ready.get(id).map(|(p, _)| p) }

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_press_leaves_the_line_to_its_own_song() {
        // nobody is at this address: one still wanted asks and finds nobody, one left does not ask
        let song = || Arc::new(Remote::listed_here("http://127.0.0.1:1/a.mp3", 500_000, &crate::music_remote::new_agent(false)));
        let mut m = Readied::default();
        let songs = [song(), song(), song()];
        for (i, r) in songs.iter().enumerate() { m.0.insert(i.to_string(), (Default::default(), r.clone())); }
        let asked = |m: &[Arc<Remote>; 3]| m.each_ref().map(|r| r.warm().unwrap_err().kind() == std::io::ErrorKind::NotConnected);
        assert_eq!(asked(&songs), [true; 3]);
        m.leave_all_but("1");
        assert_eq!(asked(&songs), [false, true, false]);
        songs[2].ahead(true);
        assert_eq!(asked(&songs), [false, true, true], "asked ahead for anew");
        m.leave_all_but("one of the person's own");
        assert_eq!(asked(&songs), [false; 3]);
    }

    struct Table(BTreeMap<&'static str, String>);
    #[derive(Default)]
    pub(crate) struct Kept(std::sync::Mutex<HashMap<String, Pair>>, std::sync::Mutex<HashMap<String, (std::time::Instant, ArchiveFiles)>>, std::sync::Mutex<HashMap<String, Arc<Vec<u8>>>>, std::sync::Mutex<Told>);
    impl Ready for Kept {
        fn show(&self, url: &str) -> Option<Arc<Show>> { self.3.lock().unwrap().0.get(url) }
        fn keep_show(&self, url: &str, s: Arc<Show>) { self.3.lock().unwrap().0.put(url, s); }
        fn album(&self, key: &str) -> Option<ServerAlbum> { self.3.lock().unwrap().1.get(key) }
        fn keep_album(&self, key: &str, a: ServerAlbum) { self.3.lock().unwrap().1.put(key, a); }
        fn turn(&self, id: &str) -> Turn { self.3.lock().unwrap().turn(id) }
        fn put(&self, id: &str, playing: Arc<Playing>, source: Arc<Remote>) { self.0.lock().unwrap().insert(id.into(), (playing, source)); }
        fn get(&self, id: &str) -> Option<Pair> { self.0.lock().unwrap().get(id).cloned() }
        fn files(&self, id: &str) -> Option<(std::time::Instant, ArchiveFiles)> { self.1.lock().unwrap().get(id).cloned() }
        fn keep_files(&self, id: &str, l: ArchiveFiles) { self.1.lock().unwrap().insert(id.into(), (std::time::Instant::now(), l)); }
        fn picture(&self, name: &str) -> Option<Arc<Vec<u8>>> { self.2.lock().unwrap().get(name).cloned() }
        fn keep_picture(&self, name: &str, b: Arc<Vec<u8>>) { self.2.lock().unwrap().insert(name.into(), b); }
    }
    impl Feeds for Table {
        fn text(&self, url: &str) -> Result<String, String> { self.0.get(url).cloned().ok_or_else(|| "404".to_string()) }
        fn picture(&self, url: &str, _: u64) -> Result<Vec<u8>, String> { self.text(url).map(String::into_bytes) }
    }

    #[test]
    fn a_podcast_has_its_own_picture_once_and_nothing_else_is_taken_for_one() {
        const F: &str = "https://feeds.example.test/a";
        let feed = |at: &str| format!("<rss><channel><title>A</title><itunes:image href=\"https://cdn.example.test/{at}\"/></channel></rss>");
        let t = Table([(F, feed("a.gif")), ("https://feeds.example.test/b", feed("b.html")), ("https://cdn.example.test/a.gif", "GIF89a".into()), ("https://cdn.example.test/b.html", "<script>".into())].into());
        let kept = Kept::default();
        let name = cover(&t, &kept, F, None).unwrap();
        assert!(name.starts_with("pc-") && !name.contains('/') && kept.picture(&name).unwrap().starts_with(b"GIF8"), "{name}");
        assert_eq!(cover(&Table(Default::default()), &kept, F, None).unwrap(), name, "asked once");
        assert!(cover(&t, &kept, "https://feeds.example.test/b", None).is_err());
        // the address the feed just gave: the feed is not asked again
        assert!(cover(&t, &kept, "https://feeds.example.test/c", Some("https://cdn.example.test/a.gif")).is_ok());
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

    // a press on an episode the page shows asks nothing for the feed; one while its file is being opened
    // ahead waits for that, and nothing is opened twice
    #[test]
    fn a_feed_shown_is_not_read_again_and_an_episode_is_opened_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Once(AtomicUsize);
        impl Feeds for Once { fn text(&self, _: &str) -> Result<String, String> { self.0.fetch_add(1, Ordering::SeqCst); Ok(FEED.into()) } }
        let (feeds, kept, opened) = (Once(AtomicUsize::new(0)), Kept::default(), AtomicUsize::new(0));
        let (url, _) = crate::music_remote::tests::serve(crate::music_remote::tests::data(200_000), true);
        let open = |_: &str| { opened.fetch_add(1, Ordering::SeqCst); std::thread::sleep(Duration::from_millis(100)); Remote::open_with(&url, true) };
        read_anew(&feeds, &kept, "https://f.test/a.xml").unwrap();
        std::thread::scope(|s| {
            s.spawn(|| warm(&feeds, "https://f.test/a.xml", "g1", &open, &kept).unwrap());
            std::thread::sleep(Duration::from_millis(30));
            let show = lately(&feeds, &kept, "https://f.test/a.xml").unwrap();
            prepare("https://f.test/a.xml", &show, "g1", &open, &kept).unwrap();
        });
        assert_eq!((feeds.0.load(Ordering::SeqCst), opened.load(Ordering::SeqCst)), (1, 1));
    }

    #[test]
    fn an_episode_on_this_computers_own_network_or_a_server_without_ranges_is_not_played() {
        let show = podcast::read_feed(&FEED.replace("https://cdn.example.test/1.mp3", "http://127.0.0.1:9/1.mp3")).unwrap();
        let open = |u: &str| Remote::open(u);
        let kept = Kept::default();
        assert!(prepare("f", &show, "g1", &open, &kept).is_err());
        assert!(prepare("f", &show, "none", &open, &kept).is_err());
        // an episode that was prepared is playable as an item; one that was not, is not
        assert!(item(&TrackRef::new(SPACE, "pnothing"), &kept, &crate::music_remote::tests::there()).is_none());
        assert!(Web.text("http://localhost/feed").is_err() && Web.text("file:///etc/passwd").is_err());
    }
}
