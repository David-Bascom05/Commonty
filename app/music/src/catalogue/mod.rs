//! Music's catalogues (docs/design/music.md, The catalogue): what may be
//! streamed from outside, behind one interface a source plugs into. A source
//! says what to ask and reads the answer (`Catalogue`); asking, waiting,
//! keeping and leaving out what is down is done once for all of them
//! (`shelf`). A source is sent the words typed or an item's id, never the
//! person's name, account or box.
pub(crate) mod archive;
pub(crate) mod keep;
pub(crate) mod mix;
pub(crate) mod radio;
pub(crate) mod shelf;
pub(crate) mod suggest;

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Longest a source is waited for, and the most of one answer that is read.
const WAIT: Duration = Duration::from_secs(8);
pub(crate) const MOST_ANSWER: u64 = 2 << 20;
pub(crate) const MOST_COVER: u64 = 2 << 20;
/// Whether Music may play what is licensed for noncommercial use alone. The
/// Internet Archive counts access only subscribers have as commercial: false
/// until David says Music is open to everyone (docs/design/music.md, Open).
pub(crate) const NONCOMMERCIAL: bool = false;
/// Whether the player takes a stream with no end. Until it does, stations are left out.
pub(crate) const PLAYS_LIVE: bool = false;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind { Album, Station }

/// One thing a source has: what a cover card or a line of results shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Found {
    pub source: String,
    pub kind: Kind,
    pub id: String,
    pub title: String,
    /// who made it; empty when the source does not say
    pub by: String,
    /// whether the source has a cover to ask for
    pub cover: bool,
    /// the licence it is given under, and the page that says so
    pub licence: String,
    pub link: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Song {
    pub id: String,
    pub title: String,
    pub by: String,
    pub seconds: Option<u64>,
    pub bytes: u64,
    pub mime: String,
}

/// An album opened: what it is and its songs in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Page {
    pub found: Found,
    pub songs: Vec<Song>,
    /// the folder its files are in on the source's own server, when it said so with the record
    #[serde(default)]
    pub near: Option<String>,
}

/// Where a song is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stream {
    /// `near`: the same file on the server the source names for it, a hop less than `url`
    File { url: String, near: Option<String>, bytes: u64 },
    /// no end and no size: a station
    Live { url: String },
}

/// Why there is no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// it did not answer, or not as expected
    Down(String),
    /// it asked not to be asked for this long
    Wait(Duration),
    /// it has no such thing
    Missing,
    /// nobody waits for this answer any more: a newer one was asked for, or Commonty was locked
    Old,
}

pub(crate) struct Answer { pub bytes: Vec<u8>, /** where it came from in the end, after redirects */ pub url: String }

/// How a source is asked: HTTPS in the app, a table in a test.
pub(crate) trait Ask: Send + Sync {
    fn get(&self, url: &str, most: u64) -> Result<Answer, Trouble>;
}

/// A row of Home, or a genre before typing: its key and its title.
pub(crate) type RowName = (&'static str, &'static str);

/// A source. It keeps nothing and asks only through `ask`.
pub(crate) trait Catalogue: Send + Sync {
    /// its name in addresses and kept files: short, lower case
    fn key(&self) -> &'static str;
    /// the rows it gives Home, in order
    fn rows(&self) -> &'static [RowName];
    /// the genres it can list, by the key `row` takes
    fn genres(&self) -> &'static [RowName];
    /// a row or a genre, best first. `now` is seconds since 1970
    fn row(&self, ask: &dyn Ask, key: &str, now: u64) -> Result<Vec<Found>, Trouble>;
    /// what matches `words`, the last of them perhaps half typed
    fn search(&self, ask: &dyn Ask, words: &str) -> Result<Vec<Found>, Trouble>;
    fn album(&self, ask: &dyn Ask, id: &str) -> Result<Page, Trouble>;
    /// everything it has by one maker
    fn artist(&self, ask: &dyn Ask, name: &str) -> Result<Vec<Found>, Trouble>;
    fn stream(&self, page: &Page, song: &Song) -> Option<Stream>;
    fn cover(&self, id: &str) -> Option<String>;
}

/// The sources in the order Home shows them.
pub(crate) fn sources() -> Vec<Box<dyn Catalogue>> {
    let mut all: Vec<Box<dyn Catalogue>> = vec![Box::new(archive::Archive { noncommercial: NONCOMMERCIAL })];
    if PLAYS_LIVE { all.push(Box::new(radio::Radio)); }
    all
}

/// An album's songs made ready to play, each under an id the queue holds, and
/// where in them `song` is. Nothing is asked: the source has said their sizes.
pub(crate) fn ready(page: &Page, songs: &[(Song, Stream)], song: Option<&str>, ready: &dyn crate::music_podcast::Ready) -> Result<(Vec<commonty_music_core::entry::TrackRef>, usize), String> {
    ready_by(&crate::music_remote::new_agent(true), page, songs, song, ready)
}
/// The same for many records at once: what asks for their songs is made once.
pub(crate) fn ready_by(agent: &ureq::Agent, page: &Page, songs: &[(Song, Stream)], song: Option<&str>, ready: &dyn crate::music_podcast::Ready) -> Result<(Vec<commonty_music_core::entry::TrackRef>, usize), String> {
    use crate::music_podcast::{self, Playing, Record};
    use commonty_music_core::entry::TrackRef;
    use std::sync::Arc;
    let start = match song { Some(id) => songs.iter().position(|(s, _)| s.id == id).ok_or("that song is not there any more")?, None => 0 };
    let refs = songs.iter().map(|(s, stream)| {
        let Stream::File { url, near, bytes } = stream else { return Err("a station does not play here yet".to_string()) };
        let by = if s.by.is_empty() { &page.found.title } else { &s.by };
        let id = music_podcast::id_of("catalogue", &format!("{}\n{}\n{}", page.found.source, page.found.id, s.id));
        // asked for ahead, or played before: what is here of it is used
        let remote = match ready.get(&id) {
            Some((_, r)) => r,
            None => Arc::new(crate::music_remote::Remote::listed(url, near.as_deref(), *bytes, agent).map_err(|e| e.to_string())?),
        };
        ready.put(&id, Arc::new(Playing {
            feed: String::new(), episode: String::new(), key: String::new(), art: shelf::art(&page.found), title: s.title.clone(), show: by.clone(), seconds: s.seconds, mime: Some(s.mime.clone()),
            record: Some(Record { source: page.found.source.clone(), id: page.found.id.clone(), song: s.id.clone(), title: page.found.title.clone(), by: page.found.by.clone() }),
        }), remote);
        Ok(TrackRef::new(music_podcast::SPACE, &id))
    }).collect::<Result<Vec<_>, String>>()?;
    if refs.is_empty() { return Err("nothing in it plays here".into()); }
    Ok((refs, start))
}

/// What the page shows and a press would play: a record's source and id, and a song of it (none: its first).
pub(crate) type Shown = (String, String, Option<String>);
/// Reads a record, by its source and id, with the songs of it that play.
pub(crate) type Opens<'a> = &'a dyn Fn(&str, &str) -> Result<(Page, Vec<(Song, Stream)>), String>;
/// The most of them made ready for one look at a page.
pub(crate) const MOST_SHOWN: usize = 8;
/// The starts of what is on the screen, one after the other and behind what plays; `still`: the person
/// still looks at them. One that does not come is asked for by its press.
pub(crate) fn warm_shown(shown: &[Shown], record: Opens, made: &dyn crate::music_podcast::Ready, still: &dyn Fn() -> bool) {
    for (source, id, song) in shown.iter().take(MOST_SHOWN) {
        if !still() { return; }
        let Ok((page, songs)) = record(source, id) else { continue };
        let Some(remote) = ready(&page, &songs, song.as_deref(), made).ok().and_then(|(refs, at)| Some(made.get(&refs[at].id)?.1)) else { continue };
        if !still() { return; }
        made.ahead(&remote);
        let _ = remote.warm_behind();
    }
}

/// The start of the song that would play, fetched before it is pressed.
pub(crate) fn warm(page: &Page, songs: &[(Song, Stream)], song: Option<&str>, made: &dyn crate::music_podcast::Ready) -> Result<(), String> {
    let (refs, at) = ready(page, songs, song, made)?;
    let (_, remote) = made.get(&refs[at].id).ok_or("not ready")?;
    made.ahead(&remote);
    remote.warm().map_err(|e| e.to_string())
}

/// The app's way of asking: one agent for a sitting, so its connections are used again.
pub(crate) struct Https(ureq::Agent);
impl Default for Https {
    fn default() -> Https {
        Https(ureq::Agent::config_builder().timeout_global(Some(WAIT)).https_only(true).max_redirects(3)
            .http_status_as_error(false).user_agent(commonty_music_core::lookup::USER_AGENT).build().into())
    }
}
impl Ask for Https {
    fn get(&self, url: &str, most: u64) -> Result<Answer, Trouble> {
        use ureq::ResponseExt;
        let mut r = self.0.get(url).call().map_err(|e| Trouble::Down(e.to_string()))?;
        match r.status().as_u16() {
            200 => {}
            404 | 410 => return Err(Trouble::Missing),
            429 | 503 => {
                let after = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok()).unwrap_or(60u64);
                return Err(Trouble::Wait(Duration::from_secs(after.clamp(1, 3600))));
            }
            s => return Err(Trouble::Down(format!("status {s}"))),
        }
        let url = r.get_uri().to_string();
        let bytes = r.body_mut().with_config().limit(most).read_to_vec().map_err(|e| Trouble::Down(e.to_string()))?;
        Ok(Answer { bytes, url })
    }
}

pub(crate) fn json(a: Answer) -> Result<serde_json::Value, Trouble> {
    serde_json::from_slice(&a.bytes).map_err(|_| Trouble::Down("not the answer expected".into()))
}

/// What the picture is, by its first bytes: only these are shown (never an SVG, which can carry a script).
pub(crate) fn picture(b: &[u8]) -> bool {
    b.starts_with(b"\xff\xd8\xff") || b.starts_with(b"\x89PNG\r\n\x1a\n") || b.starts_with(b"GIF8") || (b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    type Said = Result<String, Trouble>;
    type During = (String, Box<dyn Fn() + Send>);
    /// A network of made-up answers, by a part of the address; what is not in it is down.
    #[derive(Default)]
    pub(crate) struct Table { said: Mutex<Vec<(String, Said)>>, asked: Mutex<Vec<String>>, during: Mutex<Option<During>> }
    impl Table {
        pub fn new<'a>(said: impl IntoIterator<Item = (&'a str, String)>) -> Table {
            Table { said: Mutex::new(said.into_iter().map(|(k, v)| (k.to_string(), Ok(v))).collect()), ..Default::default() }
        }
        pub fn set(&self, part: &str, said: Said) {
            let mut all = self.said.lock().unwrap();
            all.retain(|(k, _)| k != part);
            all.push((part.into(), said));
        }
        /// done while the answer to `part` is on its way
        pub fn during(&self, part: &str, f: impl Fn() + Send + 'static) { *self.during.lock().unwrap() = Some((part.into(), Box::new(f))); }
        pub fn asked(&self) -> Vec<String> { self.asked.lock().unwrap().clone() }
    }
    impl Ask for Table {
        fn get(&self, url: &str, _most: u64) -> Result<Answer, Trouble> {
            self.asked.lock().unwrap().push(url.into());
            if let Some((part, f)) = self.during.lock().unwrap().as_ref() { if url.contains(part.as_str()) { f(); } }
            let said = self.said.lock().unwrap().iter().find(|(k, _)| url.contains(k.as_str())).map_or(Err(Trouble::Down("off".into())), |(_, s)| s.clone());
            said.map(|s| Answer { bytes: s.into_bytes(), url: url.into() })
        }
    }
    impl Ask for Arc<Table> { fn get(&self, url: &str, most: u64) -> Result<Answer, Trouble> { (**self).get(url, most) } }

    #[test]
    fn a_picture_is_told_by_its_first_bytes_and_a_drawing_with_a_script_is_none() {
        assert!(picture(b"\xff\xd8\xff\xe0..") && picture(b"\x89PNG\r\n\x1a\n") && picture(b"GIF89a") && picture(b"RIFF\0\0\0\0WEBPVP8"));
        for b in [&b"<svg onload=\"x()\"/>"[..], b"<html>", b"", b"RIFF\0\0\0\0WAVE"] { assert!(!picture(b)); }
    }

    #[test]
    fn an_album_is_queued_whole_from_the_song_pressed_and_a_station_is_not_yet() {
        use crate::music_podcast::Ready;
        let song = |id: &str| Song { id: id.into(), title: format!("T{id}"), by: String::new(), seconds: Some(61), bytes: 9, mime: "audio/ogg".into() };
        let found = Found { source: "archive".into(), kind: Kind::Album, id: "a1".into(), title: "One".into(), by: "Anna".into(), cover: false, licence: String::new(), link: String::new() };
        let page = Page { found, songs: vec![song("1"), song("2")], near: None };
        let at = |id: &str| Stream::File { url: format!("https://archive.org/download/a1/{id}"), near: None, bytes: 9 };
        let songs: Vec<_> = page.songs.iter().map(|s| (s.clone(), at(&s.id))).collect();
        let kept = crate::music_podcast::tests::Kept::default();
        let (refs, start) = ready(&page, &songs, Some("2"), &kept).unwrap();
        assert_eq!((refs.len(), start), (2, 1));
        let (look, source) = kept.get(&refs[1].id).unwrap();
        assert_eq!((look.title.as_str(), look.show.as_str(), commonty_music_core::source::RangeSource::size(&*source)), ("T2", "One", 9));
        assert!(crate::music_podcast::item(&refs[0], &kept, &crate::music_remote::tests::there()).is_some());
        assert_eq!(crate::music_podcast::look(&look)["record"], serde_json::json!({ "source": "archive", "id": "a1", "song": "2", "title": "One", "by": "Anna" }));
        assert!(ready(&page, &songs, Some("3"), &kept).is_err() && ready(&page, &[], None, &kept).is_err());
        assert!(ready(&page, &[(song("1"), Stream::Live { url: "https://a.test/s".into() })], None, &kept).is_err());
    }

    // Two tests ask the real Internet Archive. `--ignored` alone must not begin them: only this word does
    fn asked_for_live() { assert_eq!(std::env::var("COMMONTY_ASK_REAL_ARCHIVE").as_deref(), Ok("yes"), "this asks the real Internet Archive: only by hand, with COMMONTY_ASK_REAL_ARCHIVE=yes"); }

    // by hand, with the network: COMMONTY_ASK_REAL_ARCHIVE=yes cargo test -p commonty-app-music --lib live -- --ignored --nocapture
    #[test]
    #[ignore = "asks the Internet Archive and Radio Browser"]
    fn live_answers_still_read() {
        asked_for_live();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let archive = archive::Archive { noncommercial: false };
        let https = Https::default();
        let show = |what: &str, t: std::time::Instant, f: &[Found]| {
            eprintln!("== {what}: {} in {:?}", f.len(), t.elapsed());
            for x in f.iter().take(14) { eprintln!("   {} | {} | {}", x.title, x.by, x.licence); }
        };
        for (key, _) in archive.rows() { let t = std::time::Instant::now(); show(key, t, &archive.row(&https, key, now).unwrap()); }
        for w in ["bethoven", "night", "ambient collective"] { let t = std::time::Instant::now(); show(w, t, &archive.search(&https, w).unwrap()); }
        let t = std::time::Instant::now();
        let popular = archive.row(&https, "popular", now).unwrap();
        let p = archive.album(&https, &popular[0].id).unwrap();
        eprintln!("== {} in {:?}: {:?}", p.found.title, t.elapsed(), p.songs.iter().take(4).collect::<Vec<_>>());
        let Some(Stream::File { url, near, bytes }) = archive.stream(&p, &p.songs[0]) else { panic!("no file") };
        assert_eq!(commonty_music_core::source::RangeSource::size(&crate::music_remote::Remote::open(&url).unwrap()), bytes, "the size listed is the file's");
        // as it plays: over https alone, wherever the Archive sends it on to
        let mut start = [0u8; 4096];
        let song = crate::music_remote::Remote::listed(&url, near.as_deref(), bytes, &crate::music_remote::new_agent(true)).unwrap();
        assert!(commonty_music_core::source::RangeSource::read_at(&song, 0, &mut start).unwrap() > 0 && start.iter().any(|b| *b != 0));
        assert!(picture(&https.get(&archive.cover(&popular[0].id).unwrap(), MOST_COVER).unwrap().bytes));
        assert!(matches!(https.get("https://archive.org/services/img/commonty-no-such-item-0", MOST_COVER), Ok(Answer { url, .. }) if url.contains("notfound")));
        let t = std::time::Instant::now();
        show("stations", t, &radio::Radio.row(&https, "stations", now).unwrap());
    }

    use std::sync::atomic::Ordering::SeqCst;

    // from a press or a jump to the first sound decoded and waiting for the device, through the player itself
    struct Heard { player: commonty_music_play::Player, kept: std::sync::Arc<crate::music_podcast::tests::Kept> }
    impl Heard {
        fn new() -> Heard {
            use commonty_music_play::{NullOutput, OutFormat, Player};
            // the clock is let go: nothing is taken, so nothing waits on the decoder but this, which has an end
            Heard { player: Player::new(Box::new(NullOutput::new(OutFormat { rate: 44_100, channels: 2 }).0), 7).unwrap(), kept: Default::default() }
        }
        fn sound(&self, since: std::time::Instant) -> u128 {
            while self.player.status().buffered_ms == 0 {
                if since.elapsed().as_secs() >= 20 { return 99_999; }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            since.elapsed().as_millis()
        }
        fn press(&self, page: &Page, songs: &[(Song, Stream)], song: Option<&str>) -> u128 {
            use commonty_music_play::{Error, Item, Library as Items, LockedQueue};
            struct From(std::sync::Arc<crate::music_podcast::tests::Kept>);
            impl Items for From {
                fn item(&self, r: &commonty_music_core::entry::TrackRef) -> Result<Item, Error> { crate::music_podcast::item(r, &*self.0, &crate::music_remote::tests::there()).ok_or_else(|| Error::Broken("not ready".into())) }
            }
            let t = std::time::Instant::now();
            let (refs, at) = ready(page, songs, song, &*self.kept).unwrap();
            self.player.set_queue(LockedQueue::build(&From(self.kept.clone()), &refs).unwrap(), at).unwrap();
            self.sound(t)
        }
        fn jump(&self, ms: u64) -> u128 { let t = std::time::Instant::now(); self.player.seek(ms).unwrap(); self.sound(t) }
    }

    // four minutes of silence as an MP3 of even frames, behind a tag of `tag` bytes
    fn four_minutes(tag: usize) -> Vec<u8> {
        let mut out = Vec::new();
        if tag > 0 {
            let n = tag - 10;
            out.extend([b'I', b'D', b'3', 4, 0, 0, (n >> 21 & 127) as u8, (n >> 14 & 127) as u8, (n >> 7 & 127) as u8, (n & 127) as u8]);
            out.resize(tag, 7);
        }
        let mut frame = vec![0u8; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
        for _ in 0..9188 { out.extend(&frame); }
        out
    }

    // from, to, and of which file
    type Asked = std::sync::Arc<std::sync::Mutex<Vec<(usize, usize, usize)>>>;
    // a server far away: `connect` ms before a connection's first answer, `answer` ms before each, then
    // `speed` bytes a ms; with `stuck` on, a new request gets no answer at all. A test that fails shows what was asked for, and when
    fn far_away(files: Vec<Vec<u8>>, connect: u64, answer: u64, speed: usize) -> (String, Asked, std::sync::Arc<std::sync::atomic::AtomicBool>) {
        use std::io::{BufRead, Write};
        use std::time::Duration;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let (asked, stuck) = (Asked::default(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let (a, k, files, began) = (asked.clone(), stuck.clone(), std::sync::Arc::new(files), std::time::Instant::now());
        std::thread::spawn(move || for c in l.incoming().flatten() {
            let (a, k, files) = (a.clone(), k.clone(), files.clone());
            std::thread::spawn(move || -> std::io::Result<()> {
                c.set_nodelay(true)?;
                let (mut r, mut c) = (std::io::BufReader::new(c.try_clone()?), c);
                std::thread::sleep(Duration::from_millis(connect));
                loop {
                    let (mut file, mut want) = (0, (0, 0));
                    loop {
                        let mut line = String::new();
                        if r.read_line(&mut line)? == 0 { return Ok(()); }
                        if line == "\r\n" { break; }
                        if let Some(n) = line.strip_prefix("GET /") { file = n.split(' ').next().unwrap().parse().unwrap(); }
                        if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") { let (x, y) = v.trim().split_once('-').unwrap(); want = (x.parse().unwrap(), y.parse().unwrap()); }
                    }
                    let f = &files[file];
                    eprintln!("asked at {} ms: file {file}, {}-{}", began.elapsed().as_millis(), want.0, want.1);
                    a.lock().unwrap().push((want.0, want.1, file));
                    if k.load(SeqCst) { std::thread::sleep(Duration::from_secs(60)); return Ok(()); }
                    std::thread::sleep(Duration::from_millis(answer));
                    write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {}-{}/{}\r\ncontent-length: {}\r\n\r\n", want.0, want.1, f.len(), want.1 - want.0 + 1)?;
                    for part in f[want.0..=want.1].chunks(16 * 1024) { std::thread::sleep(Duration::from_millis((part.len() / speed) as u64)); c.write_all(part)?; }
                }
            });
        });
        (url, asked, stuck)
    }

    // a record of the files at `url`, its songs made ready there
    fn record_at(url: &str, sizes: &[usize], h: &Heard) -> (Page, Vec<(Song, Stream)>) {
        use crate::music_podcast::Ready;
        let found = Found { source: "archive".into(), kind: Kind::Album, id: "a1".into(), title: "One".into(), by: "Anna".into(), cover: false, licence: String::new(), link: String::new() };
        let songs: Vec<_> = sizes.iter().enumerate().map(|(i, n)| (Song { id: i.to_string(), title: "T".into(), by: String::new(), seconds: Some(240), bytes: *n as u64, mime: "audio/mpeg".into() },
            Stream::File { url: format!("https://archive.org/download/a1/{i}"), near: None, bytes: *n as u64 })).collect();
        let agent = crate::music_remote::new_agent(false);
        for (i, n) in sizes.iter().enumerate() {
            let id = crate::music_podcast::id_of("catalogue", &format!("archive\na1\n{i}"));
            h.kept.put(&id, Default::default(), std::sync::Arc::new(crate::music_remote::Remote::listed_here(&format!("{url}/{i}"), *n as u64, &agent)));
        }
        (Page { found, songs: songs.iter().map(|s| s.0.clone()).collect(), near: None }, songs)
    }

    // a song whose start is here: a jump in it goes over the connection the start came by, and does not
    // wait for a new one (a second and a half here)
    #[test]
    fn a_jump_goes_over_the_connection_the_start_came_by() {
        use commonty_music_core::source::RangeSource as _;
        let file = vec![7u8; 2_000_000];
        let (url, asked, _) = far_away(vec![file.clone()], 1_500, 10, 10_000);
        let r = crate::music_remote::Remote::listed_here(&format!("{url}/0"), file.len() as u64, &crate::music_remote::new_agent(false));
        r.warm().unwrap();
        let began = std::time::Instant::now();
        assert_eq!(r.read_at(1_500_000, &mut [0u8; 100]).unwrap(), 100);
        assert!(began.elapsed() < std::time::Duration::from_millis(1_400), "{:?}", began.elapsed());
        assert_eq!(asked.lock().unwrap().len(), 2);
    }

    // what the first sound waits for, counted: one short request for a press, one for a jump anywhere, and
    // none for a song asked for ahead, though a picture stands before its sound
    #[test]
    fn a_press_and_a_jump_wait_for_one_short_request_and_a_song_asked_ahead_for_none() {
        let files = vec![four_minutes(0), four_minutes(300_000)];
        let sizes: Vec<usize> = files.iter().map(Vec::len).collect();
        let (url, asked, _) = far_away(files, 0, 0, 1 << 20);
        let h = Heard::new();
        let (page, songs) = record_at(&url, &sizes, &h);
        // what is read before the sound is waiting, and what goes on behind it, end apart
        let settled = || { let mut n = usize::MAX; loop { let now = asked.lock().unwrap().len(); if now == n { break; } n = now; std::thread::sleep(std::time::Duration::from_millis(150)); } std::mem::take(&mut *asked.lock().unwrap()) };
        assert!(h.press(&page, &songs, None) < 20_000);
        let first = settled();
        // the first 256 KB in one answer, played from its first 64 KB on (music_remote's own test holds the rest back)
        assert_eq!(first[0], (0, 262_143, 0), "{first:?}");
        assert!(first[1..].iter().all(|g| g.0 >= 262_144), "nothing of it is asked for twice: {first:?}");
        for part in [70, 20, 90, 49] {
            assert!(h.jump(240_000 * part / 100) < 20_000);
            let got = settled();
            let place = sizes[0] * part as usize / 100;
            // (the last place's reading ahead may end only now)
            assert!(got.is_empty() || got.iter().any(|g| g.0 <= place + 4096 && g.1 > place && g.1 - g.0 < 131_072), "{part} %, near {place}: {got:?}");
            assert!(got.iter().map(|g| g.1 - g.0).sum::<usize>() < 600_000, "{part} %: {got:?}");
        }
        warm(&page, &songs, Some("1"), &*h.kept).unwrap();
        // (the first song may still be reading ahead)
        let got = settled();
        assert_eq!(got.iter().filter(|g| g.2 == 1).count(), 2, "its head, and where its sound begins: {got:?}");
        assert!(h.press(&page, &songs, Some("1")) < 20_000);
        assert!(settled().iter().all(|g| g.2 == 0 || g.0 >= 327_680), "only what follows is asked for");
    }

    // the song that plays waits for an answer that does not come: another press or a jump does not wait with it
    #[test]
    fn a_jump_does_not_wait_for_the_answer_the_song_was_waiting_for() {
        let file = four_minutes(0);
        let size = file.len();
        let (url, asked, stuck) = far_away(vec![file.clone(), file], 0, 0, 1 << 20);
        let h = Heard::new();
        let (page, songs) = record_at(&url, &[size, size], &h);
        warm(&page, &songs, Some("1"), &*h.kept).unwrap();
        assert!(h.press(&page, &songs, None) < 20_000);
        stuck.store(true, SeqCst);
        let before = asked.lock().unwrap().len();
        let t = std::time::Instant::now();
        h.player.seek(168_000).unwrap();
        while asked.lock().unwrap().len() == before { assert!(t.elapsed().as_secs() < 20); std::thread::sleep(std::time::Duration::from_millis(2)); }
        // that one is not answered; the next jump's is
        stuck.store(false, SeqCst);
        let ms = h.jump(48_000);
        assert!(ms < 10_000, "a jump: {ms} ms");
        let ms = h.press(&page, &songs, Some("1"));
        assert!(ms < 10_000, "another song: {ms} ms");
    }

    // what is on the screen is ready without being pointed at: a press asks for nothing of the start, and
    // what is no longer looked at is not asked for
    #[test]
    fn the_songs_on_the_screen_are_ready_before_a_press() {
        let files = vec![four_minutes(0), four_minutes(300_000), four_minutes(0)];
        let sizes: Vec<usize> = files.iter().map(Vec::len).collect();
        let (url, asked, _) = far_away(files, 0, 0, 1 << 20);
        let h = Heard::new();
        let (page, songs) = record_at(&url, &sizes, &h);
        let shown: Vec<Shown> = ["0", "1", "2"].map(|s| ("archive".to_string(), "a1".to_string(), Some(s.to_string()))).into();
        let looks = std::cell::Cell::new(0);
        warm_shown(&shown, &|source, id| { assert_eq!((source, id), ("archive", "a1")); Ok((page.clone(), songs.clone())) }, &*h.kept, &|| { looks.set(looks.get() + 1); looks.get() <= 4 });
        // the first, and the second with the place behind its picture; the page was left before the third
        let n = |from: usize| asked.lock().unwrap().iter().skip(from).copied().collect::<Vec<_>>();
        assert_eq!(n(0).iter().map(|g| g.0).collect::<Vec<_>>(), [0, 0, 262_144], "{:?}", n(0));
        for (song, from) in [("1", 327_680), ("0", 262_144)] {
            let before = n(0).len();
            assert!(h.press(&page, &songs, Some(song)) < 20_000);
            assert!(n(before).iter().all(|g| g.0 >= from), "only what follows is asked for: {:?}", n(before));
        }
    }

    // pressed while it is still being asked for ahead: that answer serves both
    #[test]
    fn a_press_while_the_song_is_asked_ahead_waits_for_that_answer_and_asks_no_second_time() {
        // the second one's sound begins behind a picture larger than the first answer
        for (picture, begins) in [(0, vec![0]), (300_000, vec![0, 262_144])] {
            let file = four_minutes(picture);
            let size = file.len();
            let (url, asked, _) = far_away(vec![file], 0, 300, 1 << 20);
            let h = Heard::new();
            let (page, songs) = record_at(&url, &[size], &h);
            std::thread::scope(|s| {
                s.spawn(|| warm(&page, &songs, None, &*h.kept).unwrap());
                while asked.lock().unwrap().len() < begins.len() { std::thread::sleep(std::time::Duration::from_millis(2)); }
                assert!(h.press(&page, &songs, None) < 20_000);
            });
            let asked = asked.lock().unwrap();
            for at in begins { assert_eq!(asked.iter().filter(|g| g.0 == at).count(), 1, "{asked:?}"); }
        }
    }

    fn tell(h: &Heard, page: &Page, songs: &[(Song, Stream)]) {
        let long = page.songs[0].seconds.unwrap_or(200) * 1000;
        eprintln!("{} ({} s, {} KB, {})", page.found.title, long / 1000, page.songs[0].bytes / 1024, page.songs[0].mime);
        eprintln!("  press, nothing asked ahead: {} ms", h.press(page, songs, None));
        for part in [70, 20, 90, 45] { eprintln!("  jump to {part} %: {} ms", h.jump(long * part / 100)); }
        if let Some(s) = page.songs.get(1) {
            match warm(page, songs, Some(&s.id), &*h.kept) { Ok(()) => eprintln!("  press, asked ahead: {} ms", h.press(page, songs, Some(&s.id))), Err(e) => eprintln!("  not asked ahead: {e}") }
        }
    }

    // by hand: the times with a server as far as another continent (a connection 450 ms, an answer 250 ms,
    // 8 Mbit/s), without a network: cargo test -p commonty-app-music --lib far_press -- --ignored --nocapture
    #[test]
    #[ignore = "measures time"]
    fn far_press_and_jump_to_sound() {
        let files = vec![four_minutes(0), four_minutes(300_000)];
        let sizes: Vec<usize> = files.iter().map(Vec::len).collect();
        let (url, _, _) = far_away(files, 450, 250, 1000);
        let h = Heard::new();
        let (page, songs) = record_at(&url, &sizes, &h);
        tell(&h, &page, &songs);
        for speed in [1000, 250, 100] {
            let file = four_minutes(300_000);
            let size = file.len();
            let (url, _, _) = far_away(vec![file], 450, 250, speed);
            let h = Heard::new();
            let (page, songs) = record_at(&url, &[size], &h);
            eprintln!("  {speed} KB/s, behind a picture, nothing asked ahead: {} ms", h.press(&page, &songs, None));
        }
    }

    // the same from the Internet Archive, each number as it comes:
    // COMMONTY_ASK_REAL_ARCHIVE=yes cargo test -p commonty-app-music --lib live_press -- --ignored --nocapture
    #[test]
    #[ignore = "plays from the Internet Archive"]
    fn live_press_and_jump_to_sound() {
        asked_for_live();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let archive = archive::Archive { noncommercial: false };
        let https = Https::default();
        for f in archive.row(&https, "popular", now).unwrap().iter().take(8) {
            let t = std::time::Instant::now();
            let p = match archive.album(&https, &f.id) { Ok(p) => p, Err(e) => { eprintln!("{}: {e:?}", f.title); continue } };
            eprintln!("what it holds: {} ms", t.elapsed().as_millis());
            let songs: Vec<_> = p.songs.iter().filter_map(|x| Some((x.clone(), archive.stream(&p, x)?))).collect();
            tell(&Heard::new(), &p, &songs);
        }
    }
}
