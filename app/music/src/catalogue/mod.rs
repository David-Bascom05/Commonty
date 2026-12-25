//! Music's catalogues (docs/design/music.md, The catalogue): what may be
//! streamed from outside, behind one interface a source plugs into. A source
//! says what to ask and reads the answer (`Catalogue`); asking, waiting,
//! keeping and leaving out what is down is done once for all of them
//! (`shelf`). A source is sent the words typed or an item's id, never the
//! person's name, account or box.
pub(crate) mod archive;
pub(crate) mod keep;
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
    use crate::music_podcast::{self, Playing, Record};
    use commonty_music_core::entry::TrackRef;
    use std::sync::Arc;
    let start = match song { Some(id) => songs.iter().position(|(s, _)| s.id == id).ok_or("that song is not there any more")?, None => 0 };
    let agent = crate::music_remote::new_agent(true);
    let refs = songs.iter().map(|(s, stream)| {
        let Stream::File { url, near, bytes } = stream else { return Err("a station does not play here yet".to_string()) };
        let by = if s.by.is_empty() { &page.found.title } else { &s.by };
        let id = music_podcast::id_of("catalogue", &format!("{}\n{}\n{}", page.found.source, page.found.id, s.id));
        // asked for ahead, or played before: what is here of it is used
        let remote = match ready.get(&id) {
            Some((_, r)) => r,
            None => Arc::new(crate::music_remote::Remote::listed(url, near.as_deref(), *bytes, &agent).map_err(|e| e.to_string())?),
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

/// The start of the song that would play, fetched before it is pressed.
pub(crate) fn warm(page: &Page, songs: &[(Song, Stream)], song: Option<&str>, made: &dyn crate::music_podcast::Ready) -> Result<(), String> {
    let (refs, at) = ready(page, songs, song, made)?;
    let (_, remote) = made.get(&refs[at].id).ok_or("not ready")?;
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
        assert!(crate::music_podcast::item(&refs[0], &kept).is_some());
        assert_eq!(crate::music_podcast::look(&look)["record"], serde_json::json!({ "source": "archive", "id": "a1", "song": "2", "title": "One", "by": "Anna" }));
        assert!(ready(&page, &songs, Some("3"), &kept).is_err() && ready(&page, &[], None, &kept).is_err());
        assert!(ready(&page, &[(song("1"), Stream::Live { url: "https://a.test/s".into() })], None, &kept).is_err());
    }

    // by hand, with the network: cargo test -p commonty-app-music --lib live -- --ignored --nocapture
    #[test]
    #[ignore = "asks the Internet Archive and Radio Browser"]
    fn live_answers_still_read() {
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

    // by hand, with the network: from the press on a record's play button to the first sound, and from a
    // jump to the sound there, through the player itself:
    // cargo test -p commonty-app-music --lib live_press -- --ignored --nocapture
    #[test]
    #[ignore = "plays from the Internet Archive"]
    fn live_press_and_jump_to_sound() {
        use commonty_music_play::{Error, Item, Library as Items, LockedQueue, NullOutput, OutFormat, Player};
        struct From(std::sync::Arc<crate::music_podcast::tests::Kept>);
        impl Items for From {
            fn item(&self, r: &commonty_music_core::entry::TrackRef) -> Result<Item, Error> { crate::music_podcast::item(r, &*self.0).ok_or_else(|| Error::Broken("not ready".into())) }
        }
        use std::time::{Duration, Instant};
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let archive = archive::Archive { noncommercial: false };
        let https = Https::default();
        for f in archive.row(&https, "popular", now).unwrap().iter().take(8) {
            let Ok(p) = archive.album(&https, &f.id) else { continue };
            let songs: Vec<_> = p.songs.iter().filter_map(|x| Some((x.clone(), archive.stream(&p, x)?))).collect();
            let kept = std::sync::Arc::new(crate::music_podcast::tests::Kept::default());
            let (out, clock) = NullOutput::new(OutFormat { rate: 44_100, channels: 2 });
            let player = Player::new(Box::new(out), 7).unwrap();
            let sound = |t: Instant| loop {
                if clock.take(441).iter().any(|s| s.abs() > 0.0) { break t.elapsed().as_millis(); }
                if t.elapsed() > Duration::from_secs(20) { break 99_999; }
                std::thread::sleep(Duration::from_millis(2));
            };
            let play = |song: Option<&str>| {
                let t = Instant::now();
                let (refs, at) = ready(&p, &songs, song, &*kept).unwrap();
                player.set_queue(LockedQueue::build(&From(kept.clone()), &refs).unwrap(), at).unwrap();
                sound(t)
            };
            let cold = play(None);
            let long = p.songs[0].seconds.unwrap_or(200) * 1000;
            let jumps: Vec<u128> = [long * 7 / 10, long / 5, long * 9 / 10].iter().map(|ms| { let t = Instant::now(); player.seek(*ms).unwrap(); sound(t) }).collect();
            // another song of it, the pointer over its row first
            let ahead = p.songs.get(1).map(|s| { warm(&p, &songs, Some(&s.id), &*kept).unwrap(); play(Some(&s.id)) });
            eprintln!("{} ({} s, {} KB, {}): cold press {cold} ms, jumps {jumps:?} ms, press asked ahead {ahead:?} ms", p.found.title, long / 1000, p.songs[0].bytes / 1024, p.songs[0].mime);
        }
    }
}
