//! What a TV is given of a film (docs/design/movies.md, Casting): the file as
//! it is when the TV plays it; else its picture copied, or all of it
//! converted, in pieces of HLS (commonty_movies_convert::hls) relayed from
//! wherever it is converted (movies_convert.rs) as the TV asks for them. The
//! whole film is listed from the start, so a jump, from here or from the
//! TV's own remote, is the TV asking for another piece: the conversion begins
//! again there. All of it is served as the file is: at one random address,
//! to the one TV, while the cast lasts.
use crate::movies_convert::{let_go, piece_within, Running, Shared, Stop, ENDED, NOT_YET};
use commonty_movies_convert::hls::{self, Cutter, Cuts};
use commonty_movies_convert::plan;
use commonty_movies_convert::serve::{self, Body, Names, Ranges};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// A piece asked for is waited for this long.
const PIECE_WAIT: Duration = Duration::from_secs(25);
/// A piece this many after the one being made is waited for, not begun at.
const SOON: usize = 3;
/// Pieces kept behind the newest one asked for: a TV asks again for one it
/// lost, and a short way back begins no conversion.
const BEHIND: usize = 3;
/// Within this of its end a film may hold less than its length says (its
/// sound or its subtitles outlast the picture): the pieces left are empty.
const END_MS: u64 = 60_000;

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// Begins a conversion from this many seconds in.
pub type Begin = Arc<dyn Fn(f64) -> Result<(Shared, Stop), String> + Send + Sync>;

/// A film's pieces, made as they are asked for. Nothing runs by itself: who
/// asks for a piece takes what the conversion made until that piece is whole.
pub struct Relay {
    cuts: Cuts,
    begin: Begin,
    m: Mutex<Making>,
    cv: Condvar,
}

#[derive(Default)]
struct Making {
    run: Option<Run>,
    // each conversion begun, counted: work for one before the last is dropped
    turn: u64,
    // one of those asking takes fragments from the conversion now
    taking: bool,
    init: Option<Arc<Vec<u8>>>,
    have: BTreeMap<usize, Arc<Vec<u8>>>,
    // a conversion came out unlike the first: the TV must load the film anew
    unlike: bool,
    // why the last conversion gave no more, unless it reached the film's end
    failed: Option<String>,
    over: bool,
}

struct Run {
    // None while it is being begun
    from: Option<(Running, Shared)>,
    cutter: Cutter,
    next: usize,
    ended: bool,
}

impl Relay {
    pub fn new(cuts: Cuts, begin: Begin) -> Relay { Relay { cuts, begin, m: Mutex::default(), cv: Condvar::new() } }

    pub fn cuts(&self) -> &Cuts { &self.cuts }

    /// Begun where the film is to start, up to its first piece: what keeps
    /// it from being converted is known before the TV is told anything.
    pub fn ready(&self, secs: f64) -> Result<(), String> { self.piece(self.cuts.holding(secs)).map(|_| ()) }

    /// The init segment every piece plays with.
    pub fn init(&self) -> Result<Arc<Vec<u8>>, String> {
        if let Some(i) = &held(&self.m).init { return Ok(i.clone()); }
        self.piece(0)?;
        held(&self.m).init.clone().ok_or_else(|| "nothing converted it".into())
    }

    /// Whether the film must be loaded anew (`renewed` once it is).
    pub fn unlike(&self) -> bool { held(&self.m).unlike }
    pub fn renewed(&self) {
        let mut g = held(&self.m);
        g.unlike = false;
        self.cv.notify_all();
    }

    /// Nothing more is made or given.
    pub fn stop(&self) {
        let run = {
            let mut g = held(&self.m);
            g.over = true;
            g.turn += 1;
            g.have.clear();
            g.run.take()
        };
        self.cv.notify_all();
        drop(run);
    }

    /// Piece `n`, waited for while it is made.
    pub fn piece(&self, n: usize) -> Result<Arc<Vec<u8>>, String> {
        if n >= self.cuts.len() { return Err("past the end".into()); }
        let until = Instant::now() + PIECE_WAIT;
        let mut g = held(&self.m);
        let mut mine = None;
        let came = g.turn;
        loop {
            if g.over { return Err("the cast ended".into()); }
            if g.unlike { return Err("the film is loaded anew".into()); }
            if let Some(b) = g.have.get(&n).cloned() {
                g.have.retain(|k, _| k + BEHIND >= n);
                return Ok(b);
            }
            if Instant::now() > until { return Err(NOT_YET.into()); }
            let coming = g.run.as_ref().is_some_and(|r| !r.ended && r.cutter.at() <= n && n <= r.cutter.at() + SOON);
            if !coming {
                // the conversion went elsewhere, for a later jump, or ended without it
                if mine == Some(g.turn) { return Err(g.failed.clone().unwrap_or_else(|| "nothing converted it".into())); }
                if mine.is_some() || g.turn != came { return Err("the TV asked elsewhere".into()); }
                g.failed = None;
                // two conversions differ by up to a picture in where each
                // begins: pieces of both, one after the other, would leave a
                // gap in the sound
                g.have.clear();
                g.turn += 1;
                let turn = g.turn;
                mine = Some(turn);
                let before = g.run.replace(Run { from: None, cutter: Cutter::new(&self.cuts, n), next: 0, ended: false });
                drop(g);
                drop(before);
                let begun = (self.begin)(self.cuts.ask(n));
                g = held(&self.m);
                let running = match begun {
                    Ok((pieces, stop)) => (Running::new(pieces.clone(), stop), pieces),
                    Err(e) => {
                        if g.turn == turn { g.run = None; }
                        self.cv.notify_all();
                        return Err(e);
                    }
                };
                if g.turn != turn {
                    drop(g);
                    drop(running);
                    return Err("the TV asked elsewhere".into());
                }
                if let Some(r) = &mut g.run { r.from = Some(running); }
                self.cv.notify_all();
                continue;
            }
            let ready = if g.taking { None } else { g.run.as_ref().and_then(|r| r.from.as_ref().map(|f| (f.1.clone(), r.next))) };
            let Some((pieces, next)) = ready else {
                g = self.cv.wait_timeout(g, Duration::from_millis(250)).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            };
            let turn = g.turn;
            g.taking = true;
            drop(g);
            let got = piece_within(&pieces, next, Duration::from_millis(250));
            g = held(&self.m);
            g.taking = false;
            if g.turn == turn { g.take(got, &pieces, &self.cuts, mine == Some(turn)); }
            self.cv.notify_all();
        }
    }
}

impl Making {
    // what the conversion gave, or that it gives no more; `whole`: it was
    // begun for the piece asked for, so what it made of it is all there is
    fn take(&mut self, got: Result<Vec<u8>, String>, pieces: &Shared, cuts: &Cuts, whole: bool) {
        let Some(r) = &mut self.run else { return };
        let made = match got {
            Ok(b) if r.next == 0 => r.cutter.init(b).map(|b| {
                match &self.init {
                    Some(i) if **i != b => { self.unlike = true; self.have.clear(); self.init = Some(Arc::new(b)); }
                    Some(_) => {}
                    None => self.init = Some(Arc::new(b)),
                }
                Vec::new()
            }),
            Ok(b) => r.cutter.push(b),
            Err(e) if e == NOT_YET => return,
            Err(e) => {
                r.ended = true;
                // One that broke off is begun again from the piece it broke
                // off in, by whoever asks for that; one begun for this very
                // piece has given all there is of it. Near the film's end,
                // the film is over
                let (n, left) = r.cutter.end();
                let clean = e == ENDED;
                if self.init.is_some() && (clean || whole) && cuts.left_ms(n) <= END_MS {
                    self.have.insert(n, piece(left));
                    for k in n + 1..cuts.len() { self.have.insert(k, piece(Vec::new())); }
                } else if clean && whole && !left.is_empty() {
                    self.have.insert(n, piece(left));
                } else {
                    eprintln!("movies: a film for a TV stopped being converted: {e}");
                }
                self.failed = Some(e);
                return;
            }
        };
        match made {
            Ok(done) => for (k, b) in done { self.have.insert(k, piece(b)); },
            Err(e) => { eprintln!("movies: a film for a TV was not converted: {e}"); r.ended = true; self.failed = Some(e); return; }
        }
        r.next += 1;
        let_go(pieces, r.next - 1);
    }
}

// a piece in which nothing begins is still a piece: a box that says what it is
fn piece(b: Vec<u8>) -> Arc<Vec<u8>> { Arc::new(if b.is_empty() { b"\0\0\0\x10stypmsdh\0\0\0\0".to_vec() } else { b }) }

/// How a film goes to a TV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// the file itself
    Itself,
    /// its picture as it is, in pieces, the sound made AAC unless it is
    Copied,
    /// encoded again: H.264 and AAC, which every TV plays
    Converted,
}

/// A conversion as the device begins it: from where, what is copied, and
/// the picture subtitle burned in.
pub type Convert = Arc<dyn Fn(f64, plan::Copy, Option<u32>) -> Result<(Shared, Stop), String> + Send + Sync>;

/// The film to be cast, and how the device reads it.
pub struct Film {
    pub size: u64,
    pub container: String,
    /// its tracks as MediaSource names them (probe::mime)
    pub mime: Option<String>,
    /// the picture's codec and the first sound's, as import read them
    pub picture: String,
    pub sound: Option<String>,
    pub ms: u64,
    /// the text subtitles' languages, by number
    pub subs: Vec<String>,
    pub read: Ranges,
    pub subtitle: Arc<dyn Fn(usize) -> Result<String, String> + Send + Sync>,
    pub convert: Convert,
}

impl Film {
    /// The pieces of the picture as it is, when TVs play it: H.264 of eight
    /// bits, or HEVC, in a file that says where its keyframes are.
    fn copied(&self) -> Option<Copied> {
        let p = self.picture.as_str();
        let hevc = p.starts_with("hvc1.") || p.starts_with("hev1.");
        let plain = ["avc1.42", "avc1.4d", "avc1.58", "avc1.64"].iter().any(|k| p.to_ascii_lowercase().starts_with(k));
        if !hevc && !plain { return None; }
        let keys = commonty_movies_core::keyframes::keyframes(&self.container, &Reading(self))?;
        let cuts = Cuts::at_keyframes(&keys, self.ms)?;
        let audio = self.sound.as_deref() == Some("mp4a.40.2");
        let codecs = format!("{}{}", p.replacen("hev1.", "hvc1.", 1), if self.sound.is_some() { ",mp4a.40.2" } else { "" });
        Some((cuts, plan::Copy { video: true, audio, hevc }, codecs))
    }
}

struct Reading<'a>(&'a Film);
impl commonty_movies_core::probe::At for Reading<'_> {
    fn size(&self) -> u64 { self.0.size }
    fn read_at(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        let end = at.checked_add(len as u64)?.min(self.0.size);
        let mut out = Vec::new();
        while at + (out.len() as u64) < end {
            let from = at + out.len() as u64;
            let part = (self.0.read)(from, (end - from).min(serve::PART)).ok().filter(|p| !p.is_empty())?;
            out.extend(part);
        }
        Some(out)
    }
}

/// The subtitles chosen: a text one shown by the TV, or a picture one
/// burned in; neither: none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Subs {
    pub text: Option<usize>,
    pub burn: Option<u32>,
}

/// What a TV is told to load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub url: String,
    pub mime: String,
    /// in pieces (HLS), not one file
    pub pieces: bool,
    /// the text subtitles beside it: address and language, by number
    pub subs: Vec<(String, String)>,
    pub shown: Option<usize>,
}

/// Why a film is to be loaded anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// the TV would not play it
    Refused,
    /// what served it ended by itself (a long pause), or its pieces changed
    Stale,
}

/// What a cast asks of what it plays.
pub trait Plays: Send + Sync {
    /// What to load now; None: there is nothing more to try.
    fn again(&self, why: Why) -> Result<Option<Media>, String>;
    /// Other subtitles; None: the TV has them, and is only told to show them.
    fn subtitles(&self, s: Subs) -> Result<Option<Media>, String>;
    /// Whether what was loaded is served no more, and whether the TV must load it anew at once.
    fn stale(&self) -> (bool, bool);
}

/// A film on its way to one TV.
pub struct Showing {
    film: Arc<Film>,
    to: IpAddr,
    // the TV takes subtitles beside the film (Cast), not only in its list (AirPlay)
    beside: bool,
    // how its picture goes as it is, read from the film once, and never
    // with `now` held: a lock must not wait for it
    copied: OnceLock<Option<Copied>>,
    now: Mutex<Now>,
}

// where it is cut, what is copied, and its codecs
type Copied = (Cuts, plan::Copy, String);

struct Now {
    how: How,
    subs: Subs,
    relay: Option<(Arc<Relay>, String)>,
    session: Option<serve::Session>,
    over: bool,
}

impl Showing {
    /// Made ready from `secs` on, nothing served yet. `to`: this device's
    /// address on the TV's network.
    pub fn new(film: Film, itself: bool, to: IpAddr, beside: bool, subs: Subs, secs: f64) -> Result<Showing, String> {
        let s = Showing { film: Arc::new(film), to, beside, copied: OnceLock::new(), now: Mutex::new(Now { how: How::Itself, subs, relay: None, session: None, over: false }) };
        let how = if subs.burn.is_some() { How::Converted }
            else if itself && (beside || subs.text.is_none()) { How::Itself }
            else { s.copied(); How::Copied };
        {
            let mut g = held(&s.now);
            s.go(&mut g, how);
        }
        let relay = held(&s.now).relay.clone();
        if let Some((r, _)) = relay { r.ready(secs)?; }
        Ok(s)
    }

    fn copied(&self) -> &Option<Copied> { self.copied.get_or_init(|| self.film.copied()) }

    pub fn how(&self) -> How { held(&self.now).how }

    // the film from now on goes to the TV like this
    fn go(&self, g: &mut Now, how: How) {
        if let Some((r, _)) = g.relay.take() { r.stop(); }
        g.how = how;
        let copied = if how == How::Copied { self.copied().clone() } else { None };
        let (cuts, copy, codecs) = match (how, copied) {
            (How::Itself, _) => return,
            (_, Some(c)) => c,
            _ => {
                g.how = How::Converted;
                (Cuts::even(self.film.ms), plan::Copy::default(), if self.film.sound.is_some() { "avc1.640028,mp4a.40.2" } else { "avc1.640028" }.to_string())
            }
        };
        let (convert, burn) = (self.film.convert.clone(), g.subs.burn);
        g.relay = Some((Arc::new(Relay::new(cuts, Arc::new(move |from| convert(from, copy, burn)))), codecs));
    }

    /// Served to the TV, at a fresh address; the one before answers no more.
    pub fn serve(&self) -> Result<Media, String> { self.served(&mut held(&self.now)) }

    fn served(&self, g: &mut Now) -> Result<Media, String> {
        if g.over { return Err("the cast ended".into()); }
        g.session = None;
        let (film, relay, shown) = (self.film.clone(), g.relay.clone(), g.subs.text);
        if let Some((r, _)) = &relay { r.renewed(); }
        let beside = self.beside;
        let pieces = relay.is_some();
        let whole = |kind: &'static str, bytes: Vec<u8>| Some(Body::Whole { kind, bytes: Arc::new(bytes) });
        const LIST: &str = "application/vnd.apple.mpegurl";
        let names: Names = Arc::new(move |name| {
            // t0.vtt, and its list for a TV that takes subtitles only there
            if let Some((n, kind)) = name.strip_prefix('t').and_then(|r| r.split_once('.')) {
                let n = n.parse::<usize>().ok().filter(|n| *n < film.subs.len())?;
                return match kind {
                    "vtt" => (film.subtitle)(n).ok().and_then(|t| whole("text/vtt", t.into_bytes())),
                    "m3u8" if !beside && pieces => whole(LIST, hls::subtitle(n, film.ms).into_bytes()),
                    _ => None,
                };
            }
            let Some((relay, codecs)) = &relay else {
                return (name == "v").then(|| Body::File { kind: "video/mp4", total: film.size, read: film.read.clone() });
            };
            let said = |e: String| { eprintln!("movies: a TV asked for {name}: {e}"); };
            match name {
                "m.m3u8" => {
                    // about the file's own rate, never less than a converted one's
                    let bits = (film.size.saturating_mul(8000) / film.ms.max(1)).max(8_000_000);
                    whole(LIST, hls::master(bits, codecs, if beside { &[] } else { &film.subs }, shown).into_bytes())
                }
                "v.m3u8" => whole(LIST, relay.cuts().playlist().into_bytes()),
                "i.mp4" => relay.init().map_err(said).ok().map(|bytes| Body::Whole { kind: "video/mp4", bytes }),
                _ => {
                    let n = name.strip_suffix(".m4s")?.parse().ok()?;
                    relay.piece(n).map_err(said).ok().map(|bytes| Body::Whole { kind: "video/mp4", bytes })
                }
            }
        });
        let first = if pieces { "m.m3u8" } else { "v" };
        let session = serve::start_names(self.to, first, names).map_err(|e| e.to_string())?;
        let base = session.url.strip_suffix(first).unwrap_or(&session.url).to_string();
        let media = Media {
            url: session.url.clone(),
            mime: if pieces { LIST.into() } else { "video/mp4".into() },
            pieces,
            subs: if self.beside { self.film.subs.iter().enumerate().map(|(n, lang)| (format!("{base}t{n}.vtt"), lang.clone())).collect() } else { Vec::new() },
            shown: g.subs.text,
        };
        g.session = Some(session);
        Ok(media)
    }

    /// The cast ended: nothing more is served, converted or begun.
    pub fn end(&self) {
        let mut g = held(&self.now);
        g.over = true;
        g.session = None;
        if let Some((r, _)) = g.relay.take() { r.stop(); }
    }
}

impl Plays for Showing {
    fn again(&self, why: Why) -> Result<Option<Media>, String> {
        let mut g = held(&self.now);
        if why == Why::Refused {
            if g.how == How::Converted { return Ok(None); }
            self.go(&mut g, How::Converted);
        }
        self.served(&mut g).map(Some)
    }

    fn subtitles(&self, s: Subs) -> Result<Option<Media>, String> {
        if !self.beside { self.copied(); }
        let mut g = held(&self.now);
        let was = std::mem::replace(&mut g.subs, s);
        if was == s { return Ok(None); }
        if was.burn != s.burn {
            self.go(&mut g, How::Converted);
        } else if self.beside {
            return Ok(None);
        } else if g.how == How::Itself {
            // shown only from a list: the film goes in pieces from here on
            self.go(&mut g, How::Copied);
        }
        self.served(&mut g).map(Some)
    }

    fn stale(&self) -> (bool, bool) {
        let g = held(&self.now);
        let unlike = g.relay.as_ref().is_some_and(|(r, _)| r.unlike());
        (!g.over && (unlike || g.session.as_ref().is_none_or(serve::Session::ended)), !g.over && unlike)
    }
}

impl Drop for Showing {
    fn drop(&mut self) { self.end(); }
}

#[cfg(test)]
#[path = "movies_cast_film_test.rs"]
mod tests;
