//! The player (music.md, Playing; Playing while locked): the queue and its
//! controls, a decoding thread per track, the next track opened and
//! decoded ahead for gapless play, and the output pulling from it all.
use crate::decode::Decoder;
use crate::equalizer::{Curve, Equalizer};
use crate::gain::{self, Gain};
use crate::output::{OutFormat, Output};
use crate::quality::{self, Network, Version};
use crate::queue::{self, Item, Library, LockedQueue, Of, Repeat, State};
use crate::resample::{self, Resampler};
use crate::stretch::{Stretch, SPEED_LEAST, SPEED_MOST};
use crate::Error;
use commonty_music_core::entry::TrackRef;
use commonty_music_core::source::RangeSource;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Instant;

/// Output frames per message from a decoding thread.
const CHUNK: usize = 4096;
/// How far a decoding thread runs ahead of the play head. With the next
/// track's own buffer this bounds what the player holds: about 2 × 3 s of
/// device-rate samples, whatever the file says.
pub const AHEAD_MS: u64 = 3000;
/// Previous restarts the track when past this.
pub const RESTART_MS: u64 = 3000;
/// How long after a lock a queue goes on, played, paused or on repeat: then
/// it ends and its keys go (a device removed while locked learns of it only
/// at its next unlock)
pub const LOCKED_MOST_MS: u64 = 24 * 60 * 60 * 1000;

/// A clock set back by up to this does not end a locked queue (a correction)
pub const CLOCK_BACK_MS: u64 = 5 * 60 * 1000;

/// The longest fade from one song to the next
pub const FADE_MOST_MS: u64 = 12_000;
/// What must be decoded of the next song before it fades in
const FADE_READY_MS: u64 = 500;
/// How long the sleep timer takes to go quiet once its minutes are over
pub const SLEEP_FADE_MS: u64 = 5000;

/// When play stops by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sleep {
    #[default]
    Off,
    /// at this time of the player's clock
    At(u64),
    /// once the song that plays has ended
    Song,
    /// once the last song in a row of the album that plays has ended
    Album,
}

/// The time in milliseconds, for the bound on a locked queue: the wall
/// clock, which goes on while the computer sleeps (0: it cannot be read);
/// a test sets its own
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

fn wall_clock() -> Clock {
    Arc::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64))
}

/// Whether the player's queue is still the one it was: gone once it is
/// cleared (played out while locked, cleared, locked out, replaced, the
/// player dropped) or a day after the lock. What else holds the queue's
/// files (the Subsonic server) asks this, and lets them go when it says no
#[derive(Clone)]
pub struct Alive(Arc<AliveState>);
struct AliveState {
    live: AtomicBool,
    // by the clock, when the lock began (u64::MAX: unlocked), and the
    // highest time read since
    locked_at: AtomicU64,
    highest: AtomicU64,
    // the lock by the computer's own count, which may not go on in sleep:
    // a second bound, never the only one
    since: Mutex<Option<std::time::Instant>>,
    clock: Mutex<Clock>,
}

impl Alive {
    fn new(clock: Clock, live: bool) -> Alive {
        Alive(Arc::new(AliveState {
            live: AtomicBool::new(live),
            locked_at: AtomicU64::new(u64::MAX),
            highest: AtomicU64::new(0),
            since: Mutex::new(None),
            clock: Mutex::new(clock),
        }))
    }
    fn now(&self) -> u64 {
        (self.0.clock.lock().unwrap_or_else(|e| e.into_inner()))()
    }
    /// Still the player's queue. Locked, it is not once a day has passed by
    /// the clock or by the computer's count, or the clock cannot be read or
    /// went back more than `CLOCK_BACK_MS`; and then never again
    pub fn is(&self) -> bool {
        if !self.0.live.load(Ordering::Acquire) {
            return false;
        }
        let at = self.0.locked_at.load(Ordering::Acquire);
        if at == u64::MAX {
            return true;
        }
        let now = self.now();
        let highest = self.0.highest.fetch_max(now, Ordering::AcqRel).max(at);
        let back = now == 0 || now.saturating_add(CLOCK_BACK_MS) < highest;
        let day = now.saturating_sub(at) >= LOCKED_MOST_MS
            || self.0.since.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed().as_millis() >= u128::from(LOCKED_MOST_MS));
        if back || day {
            self.end();
            return false;
        }
        true
    }
    fn end(&self) {
        self.0.live.store(false, Ordering::Release);
    }
    fn locked_at(&self, now: u64) {
        self.0.highest.store(now, Ordering::Release);
        *self.0.since.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
        self.0.locked_at.store(now, Ordering::Release);
        if now == 0 {
            self.end();
        }
    }
    fn unlocked(&self) {
        self.0.locked_at.store(u64::MAX, Ordering::Release);
        *self.0.since.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Why a control did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// locked: only play, pause, next, previous and seek within the queue
    Locked,
    /// that track is not in the current queue
    NotInQueue,
    /// there is no queue
    Empty,
    /// a state that does not fit its queue
    Mismatch,
}

/// How long one waited for sound: from a press or a jump to its first samples
/// at the output. Nothing of what played is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub jump: bool,
    pub ms: u64,
}

/// A song that played and is over, was left or gave way: for the person's
/// own history. A jump inside it and a pause leave it one; a repeat is another.
#[derive(Clone, Debug)]
pub struct Listened {
    pub track: TrackRef,
    /// when its first sound came, in milliseconds since 1970
    pub at_ms: u64,
    /// how much of it sounded
    pub secs: u32,
    /// how long it is, when its entry says
    pub length_ms: Option<u64>,
    /// the place in it when it was over or left
    pub to_ms: u64,
    /// what the app knows of it (`FileHandle::of`)
    pub of: Of,
}

/// How many of those are kept until `Player::listened` takes them
const LISTENED_MOST: usize = 1024;

/// How many waits are kept until `Player::heard` takes them
const HEARD_MOST: usize = 32;

/// What the window and the media controls show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub track: Option<TrackRef>,
    pub at: usize,
    /// the person put it in the queue by hand: it is not of the list that plays
    pub by_hand: bool,
    pub position_ms: u64,
    pub length_ms: Option<u64>,
    /// how fast it is said, in hundredths
    pub speed: u32,
    pub playing: bool,
    pub locked: bool,
    pub sleep: Sleep,
    /// how long until a timer of minutes ends
    pub sleep_left_ms: Option<u64>,
    /// decoded and waiting, current and next track together
    pub buffered_ms: u64,
    /// the next track's decoded lead, once it has been opened
    pub next_ready_ms: Option<u64>,
    /// the last track that ended on an error, and why
    pub last_error: Option<(TrackRef, String)>,
}

enum Msg {
    Audio(Vec<f32>),
    End(Option<String>),
}

/// The file a decoding thread has open.
type Reads = Arc<Mutex<Option<Arc<dyn RangeSource>>>>;

/// One track being decoded on its own thread.
struct Stream {
    index: usize,
    /// how fast it is said, in hundredths
    speed: u32,
    rx: Option<Receiver<Msg>>,
    buf: Vec<f32>,
    off: usize,
    ended: bool,
    error: Option<String>,
    stop: Arc<AtomicBool>,
    /// what it reads, told when the stream is let go
    reads: Reads,
    /// the decoder has reached the file's end
    finishing: Arc<AtomicBool>,
    /// frames sent and not yet played
    queued: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
    /// opened ahead: of the album of the song before it, and straight after it there
    of_album: bool,
    follows: bool,
}

impl Stream {
    fn spawn(index: usize, item: Arc<Item>, version: Version, start_ms: u64, out: OutFormat, factor: f32, speed: u32) -> Stream {
        // one chunk more is being played and one is held by the decoder until
        // there is room: they are of the three seconds too
        let cap = (AHEAD_MS as usize * out.rate as usize / 1000 / CHUNK).saturating_sub(2).max(1);
        let (tx, rx) = sync_channel(cap);
        let stop = Arc::new(AtomicBool::new(false));
        let finishing = Arc::new(AtomicBool::new(false));
        let queued = Arc::new(AtomicU64::new(0));
        let reads = Reads::default();
        let (s, f, q, o) = (stop.clone(), finishing.clone(), queued.clone(), reads.clone());
        let thread = std::thread::Builder::new().name("music-decode".into()).spawn(move || {
            let txe = tx.clone();
            // a broken or hostile file ends its own track, never the app
            let r = catch_unwind(AssertUnwindSafe(|| decode(&item, version, start_ms, out, factor, speed, &tx, &s, &f, &q, &o)));
            let end = match r {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(_) => Some("the decoder failed".into()),
            };
            f.store(true, Ordering::Release);
            *o.lock().unwrap_or_else(|e| e.into_inner()) = None;
            let _ = txe.send(Msg::End(end));
        });
        let (rx, thread, ended, error) = match thread {
            Ok(t) => (Some(rx), Some(t), false, None),
            Err(e) => (None, None, true, Some(e.to_string())),
        };
        Stream { index, speed, rx, buf: Vec::new(), off: 0, ended, error, stop, reads, finishing, queued, thread, of_album: false, follows: false }
    }

    /// Copy what is decoded into `out`; with `wait`, wait for the decoder
    /// rather than leave a gap. Returns samples written.
    fn take(&mut self, out: &mut [f32], wait: bool, ch: usize) -> usize {
        let mut n = 0;
        while n < out.len() {
            if self.off < self.buf.len() {
                let k = (self.buf.len() - self.off).min(out.len() - n);
                out[n..n + k].copy_from_slice(&self.buf[self.off..self.off + k]);
                self.off += k;
                n += k;
                self.queued.fetch_sub((k / ch) as u64, Ordering::AcqRel);
                continue;
            }
            if self.ended {
                break;
            }
            let Some(rx) = &self.rx else {
                self.ended = true;
                break;
            };
            let msg = if wait {
                rx.recv().ok()
            } else {
                match rx.try_recv() {
                    Ok(m) => Some(m),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => None,
                }
            };
            match msg {
                Some(Msg::Audio(v)) => {
                    self.buf = v;
                    self.off = 0;
                }
                Some(Msg::End(e)) => {
                    self.ended = true;
                    self.error = e;
                }
                None => self.ended = true,
            }
        }
        n
    }

    fn done(&self) -> bool {
        self.ended && self.off >= self.buf.len()
    }

    fn queued_frames(&self) -> u64 {
        self.queued.load(Ordering::Acquire)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // the thread stops at its next step or send; joining it means its
        // file handle (and key) is gone when this returns
        self.stop.store(true, Ordering::Release);
        let left = self.reads.lock().unwrap_or_else(|e| e.into_inner()).take().is_some_and(|r| r.stop());
        self.rx = None;
        // a stream of the web has neither: a jump does not wait for the
        // answer the song before it was waiting for
        if let Some(t) = self.thread.take().filter(|_| !left) {
            let _ = t.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode(
    item: &Item,
    version: Version,
    start_ms: u64,
    out: OutFormat,
    factor: f32,
    speed: u32,
    tx: &SyncSender<Msg>,
    stop: &Arc<AtomicBool>,
    finishing: &AtomicBool,
    queued: &AtomicU64,
    reads: &Reads,
) -> Result<(), Error> {
    let (handle, delay, padding) = match (version, &item.small) {
        // the small copy is Opus: its pre-skip and end are in the file
        (Version::Small, Some(s)) => (s.clone(), 0, 0),
        _ => (item.original.clone(), item.track.delay, item.track.padding),
    };
    let src = crate::source::when_back(stop, || handle.open())?;
    *reads.lock().unwrap_or_else(|e| e.into_inner()) = Some(src.clone());
    // let go of while it was opened: nobody is left to stop its reads
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let src = Arc::new(crate::source::Patient(src, stop.clone()));
    let mut dec = Decoder::open(src, delay, padding, None)?;
    let rate = dec.rate();
    if start_ms > 0 {
        dec.seek(start_ms.saturating_mul(u64::from(rate)) / 1000)?;
    }
    let ch = dec.channels();
    let och = usize::from(out.channels);
    let mut rs = Resampler::needed(rate, out.rate).then(|| Resampler::new(rate, out.rate, och));
    let mut stretch = (speed != 100).then(|| Stretch::new(speed, out.rate, och));
    let (mut raw, mut mapped, mut said, mut ready) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let send = |ready: &mut Vec<f32>, all: bool| -> bool {
        while ready.len() >= CHUNK * och || (all && !ready.is_empty()) {
            let k = ready.len().min(CHUNK * och);
            let chunk: Vec<f32> = ready.drain(..k).collect();
            queued.fetch_add((k / och) as u64, Ordering::AcqRel);
            if tx.send(Msg::Audio(chunk)).is_err() {
                return false;
            }
        }
        true
    };
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        raw.clear();
        let more = dec.read(&mut raw)?;
        mapped.clear();
        resample::channels(&raw, ch, och, &mut mapped);
        for s in &mut mapped {
            *s = (*s * factor).clamp(-1.0, 1.0);
        }
        match &mut rs {
            Some(r) => {
                r.process(&mapped, &mut said);
                if !more {
                    r.flush(&mut said);
                }
            }
            None => said.append(&mut mapped),
        }
        match &mut stretch {
            Some(s) => {
                s.process(&said, &mut ready);
                said.clear();
                if !more {
                    s.flush(&mut ready);
                }
            }
            None => ready.append(&mut said),
        }
        if !more {
            finishing.store(true, Ordering::Release);
        }
        if !send(&mut ready, !more) {
            return Ok(());
        }
        if !more {
            return Ok(());
        }
    }
}

/// The song before, going quiet while the next one comes.
struct Fade {
    stream: Stream,
    /// frames of the fade, and those that have passed
    of: u64,
    done: u64,
}

/// Seconds from silence to full volume.
const VOLUME_RAMP: f32 = 0.05;

struct Inner {
    out: OutFormat,
    queue: Option<LockedQueue>,
    order: Vec<usize>,
    at: usize,
    playing: bool,
    /// the last song has played out: what is added next goes on from here
    over: bool,
    shuffle: bool,
    repeat: Repeat,
    seed: u64,
    locked: bool,
    /// the queue's, as others hold it; ends with it, or a day after the lock
    alive: Alive,
    /// the queue played out while locked, and was let go (`take_played_out`)
    played_out: bool,
    clock: Clock,
    gain: Gain,
    /// how loud the person has it, 0 to 1, and how loud it is by now: it gets there in steps too small to hear
    volume: f32,
    level: f32,
    network: Network,
    original_on_data: bool,
    /// how fast what is of this space is said, in hundredths: podcasts, never songs
    speed: Option<(String, u32)>,
    current: Option<Stream>,
    next: Option<Stream>,
    /// how long one song fades into the next (0: not), and the fade that goes on
    fade_ms: u64,
    fade: Option<Fade>,
    /// room for the song that goes, kept so that the output's thread makes none
    under: Vec<f32>,
    equalizer: Equalizer,
    sleep: Sleep,
    /// the timer's own volume, on its way down once its minutes are over
    drowsy: f32,
    /// where the current stream began, and what has played of it
    start_ms: u64,
    played: u64,
    last_error: Option<(TrackRef, String)>,
    /// a press or a jump whose sound has not come yet, and those that have
    waits: Option<(bool, Instant)>,
    heard: Vec<Heard>,
    /// the song that sounds, since when, its length and the frames of it so far; and those before it
    sounds: Option<(TrackRef, u64, Option<u64>, Of)>,
    sounded: u64,
    listened: Vec<Listened>,
    /// streams let go of, to be joined outside the lock
    dead: Vec<Stream>,
    /// as it was when whoever looks on was last told (`on_change`)
    told: Option<Look>,
}

/// What the system's own controls show, all but the place that goes on by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    queue: usize,
    song: Option<usize>,
    from_ms: u64,
    playing: bool,
}

impl Inner {
    fn item(&self, at: usize) -> Option<Arc<Item>> {
        let i = *self.order.get(at)?;
        self.queue.as_ref()?.item(i)
    }

    fn spawn(&self, at: usize, start_ms: u64) -> Option<Stream> {
        let item = self.item(at)?;
        let version = quality::choose(item.small.is_some(), self.network, self.original_on_data);
        let factor = gain::factor(self.gain, &item.track.level());
        let speed = self.speed_of(&item.track_ref);
        Some(Stream::spawn(at, item, version, start_ms, self.out, factor, speed))
    }

    fn speed_of(&self, r: &TrackRef) -> u32 {
        self.speed.as_ref().filter(|(space, _)| *space == r.space).map_or(100, |(_, speed)| *speed)
    }

    /// How far into its file `frames` that sounded go.
    fn sounded_ms(&self, frames: u64) -> u64 {
        frames * 10 * u64::from(self.current.as_ref().map_or(100, |c| c.speed)) / u64::from(self.out.rate.max(1))
    }

    fn look(&self) -> Look {
        let queue = self.queue.as_ref().map_or(0, |_| Arc::as_ptr(&self.alive.0) as usize);
        Look { queue, song: self.order.get(self.at).copied(), from_ms: self.start_ms, playing: self.playing }
    }

    fn position_ms(&self) -> u64 {
        self.start_ms + self.sounded_ms(self.played)
    }

    /// The stream opened ahead, when it is of place `at`. One that failed
    /// before any sound of it came is not taken: it is opened again, for what
    /// was away then may be back.
    fn opened(&mut self, at: usize) -> Option<Stream> {
        let next = self.next.take();
        if next.as_ref().is_some_and(|s| s.index == at && !(s.finishing.load(Ordering::Acquire) && s.queued_frames() == 0)) {
            return next;
        }
        self.dead.extend(next);
        None
    }

    /// The song that sounded is over or left: it is one that was listened to.
    fn ends(&mut self) {
        let frames = std::mem::take(&mut self.sounded);
        let Some((track, at_ms, length_ms, of)) = self.sounds.take() else { return };
        let to_ms = self.position_ms();
        let secs = u32::try_from(frames / u64::from(self.out.rate.max(1))).unwrap_or(u32::MAX);
        if secs > 0 && self.listened.len() < LISTENED_MOST {
            self.listened.push(Listened { track, at_ms, secs, length_ms, to_ms, of });
        }
    }

    /// `n` frames of the song at hand sounded.
    fn counts(&mut self, n: u64) {
        if n == 0 {
            return;
        }
        if self.sounds.is_none() {
            self.sounds = self.item(self.at).map(|i| (i.track_ref.clone(), (self.clock)(), i.track.length_ms, i.original.of()));
        }
        self.sounded += n;
    }

    /// Start the track at `at` from `ms`, dropping what was playing.
    fn go(&mut self, at: usize, ms: u64) {
        // a place inside the song that sounds is still that song
        if ms == 0 || !self.item(at).is_some_and(|i| self.sounds.as_ref().is_some_and(|s| s.0 == i.track_ref)) {
            self.ends();
        }
        self.drop_current();
        let ahead = if ms == 0 { self.opened(at) } else { None };
        self.drop_next();
        self.over = false;
        self.at = at;
        self.start_ms = ms;
        self.played = 0;
        self.current = ahead.or_else(|| self.spawn(at, ms));
    }

    /// Where play goes when a track ends by itself.
    fn after(&self, at: usize) -> Option<usize> {
        let n = self.order.len();
        match self.repeat {
            Repeat::One => Some(at),
            _ if at + 1 < n => Some(at + 1),
            Repeat::All if n > 0 => Some(0),
            _ => None,
        }
    }

    /// A day after the lock: the queue ends, and its keys go
    fn expire(&mut self) {
        if self.locked && self.queue.is_some() && !self.alive.is() {
            self.clear();
        }
    }

    /// A new queue: a token of its own, which the old one's holders do not have
    fn install(&mut self, queue: LockedQueue) {
        self.played_out = false;
        self.queue = Some(queue);
        self.alive = Alive::new(self.clock.clone(), true);
    }

    /// Whether the songs at `a` and `b` of the play order are of one album: with
    /// `row`, also straight after one another there.
    fn one_album(&self, a: usize, b: usize, row: bool) -> bool {
        let (Some(a), Some(b)) = (self.item(a), self.item(b)) else { return false };
        let (a, b) = (a.track.tags(), b.track.tags());
        if a.album.is_none() || a.album != b.album || a.album_artists != b.album_artists {
            return false;
        }
        if !row {
            return true;
        }
        let (d, e) = (a.disc.unwrap_or(1), b.disc.unwrap_or(1));
        match (a.track, b.track) {
            (Some(x), Some(y)) => (d == e && x.checked_add(1) == Some(y)) || (d.checked_add(1) == Some(e) && y == 1),
            // no numbers to tell by: their album's songs stay together
            _ => true,
        }
    }

    /// Whether play stops when the song that plays ends.
    fn sleeps_after(&self) -> bool {
        match self.sleep {
            Sleep::Song => true,
            Sleep::Album => !self.after(self.at).is_some_and(|n| {
                n > self.at && self.next.as_ref().filter(|s| s.index == n).map_or_else(|| self.one_album(self.at, n, false), |s| s.of_album)
            }),
            _ => false,
        }
    }

    /// Frames until the song that plays begins to go, none when it does not
    /// fade; at 0, how long the fade is.
    fn before_fade(&self) -> Option<(u64, u64)> {
        if self.fade_ms == 0 || self.fade.is_some() || self.repeat == Repeat::One || self.sleeps_after() {
            return None;
        }
        let (c, n) = (self.current.as_ref()?, self.next.as_ref()?);
        if Some(n.index) != self.after(self.at) || n.follows {
            return None;
        }
        let frames = |ms: u64| ms * u64::from(self.out.rate) / 1000;
        let length = |at: usize| self.item(at).and_then(|i| i.track.length_ms);
        // no more than a third of either: a short song is heard too
        let third = length(self.at).unwrap_or(u64::MAX).min(length(n.index).unwrap_or(u64::MAX)) / 3;
        let fade = frames(self.fade_ms.min(third));
        // what is decoded to its end is known to the frame
        let left = if c.finishing.load(Ordering::Acquire) { c.queued_frames() } else { frames(length(self.at)?.saturating_sub(self.position_ms()) * 100 / u64::from(c.speed)) };
        Some((left.saturating_sub(fade), left.min(fade)))
    }

    /// The song that plays begins to go, and the next one, open and ready, to come.
    fn begin_fade(&mut self, of: u64) {
        let (Some(next), Some(stream)) = (self.next.take(), self.current.take()) else { return };
        self.ends();
        self.at = next.index;
        self.start_ms = 0;
        self.played = 0;
        self.current = Some(next);
        self.fade = Some(Fade { stream, of: of.max(1), done: 0 });
    }

    /// The song that goes, under `out`, which holds the one that comes: as
    /// loud together as one alone.
    fn mix(&mut self, out: &mut [f32], wait: bool) {
        let Some(f) = &mut self.fade else { return };
        let ch = usize::from(self.out.channels);
        self.under.clear();
        self.under.resize(out.len(), 0.0);
        f.stream.take(&mut self.under, wait, ch);
        for (new, old) in out.chunks_mut(ch).zip(self.under.chunks(ch)) {
            let x = (f.done as f32 / f.of as f32).min(1.0) * std::f32::consts::FRAC_PI_2;
            let (up, down) = x.sin_cos();
            for (n, o) in new.iter_mut().zip(old) {
                *n = (*n * up + *o * down).clamp(-1.0, 1.0);
            }
            f.done += 1;
        }
        if f.done >= f.of {
            self.dead.extend(self.fade.take().map(|f| f.stream));
        }
    }

    /// The timer's minutes, once they are over: quieter, then paused. Over
    /// while nothing played, it is only off.
    fn drowse(&mut self, out: &mut [f32]) {
        let Sleep::At(t) = self.sleep else { return };
        if (self.clock)() < t {
            return;
        }
        let step = 1000.0 / (self.out.rate as f32 * SLEEP_FADE_MS as f32);
        for frame in out.chunks_mut(usize::from(self.out.channels)) {
            self.drowsy = (self.drowsy - step).max(0.0);
            for s in frame {
                *s *= self.drowsy;
            }
        }
        if !self.playing || self.drowsy == 0.0 {
            self.playing = false;
            self.waits = None;
            self.wake();
        }
    }

    fn wake(&mut self) {
        self.sleep = Sleep::Off;
        self.drowsy = 1.0;
    }

    /// The current track has ended: on to the next, gaplessly when it was
    /// opened ahead.
    fn advance(&mut self) {
        self.ends();
        if let Some(c) = self.current.take() {
            if let (Some(e), Some(item)) = (&c.error, self.item(c.index)) {
                let title = item.track.tags().title.unwrap_or_else(|| "A song".into());
                self.last_error = Some((item.track_ref.clone(), format!("\"{title}\" would not play: {e}")));
            }
            self.dead.push(c);
        }
        self.start_ms = 0;
        self.played = 0;
        let sleeps = self.sleeps_after();
        if sleeps {
            self.wake();
        }
        match self.after(self.at) {
            Some(n) => {
                self.at = n;
                self.current = self.opened(n).or_else(|| self.spawn(n, 0));
                self.playing = !sleeps;
            }
            None => {
                self.drop_next();
                self.playing = false;
                self.over = true;
                // locked, the queue played out: nothing of it is kept, its keys go
                if self.locked {
                    self.clear();
                    self.played_out = true;
                }
            }
        }
    }

    /// Open the next track once the current one plays with enough decoded
    /// behind it, so that Next sounds at once; paused, only once the current
    /// one is decoded to its end or is near it by the entry's length.
    fn prefetch(&mut self) {
        let Some(c) = &self.current else { return };
        // in a fade two are open already
        if self.next.is_some() || self.fade.is_some() {
            return;
        }
        let left = self.item(self.at).and_then(|i| i.track.length_ms).map(|l| l.saturating_sub(self.position_ms()));
        let ample = self.playing && c.queued_frames() * 1000 >= AHEAD_MS / 2 * u64::from(self.out.rate);
        if !ample && !c.finishing.load(Ordering::Acquire) && !left.is_some_and(|l| l <= AHEAD_MS + 1000) {
            return;
        }
        if let Some(n) = self.after(self.at) {
            let (of_album, follows) = (self.one_album(self.at, n, false), self.one_album(self.at, n, true));
            self.next = self.spawn(n, 0);
            if let Some(s) = &mut self.next {
                (s.of_album, s.follows) = (of_album, follows);
            }
        }
    }

    fn fill(&mut self, out: &mut [f32], wait: bool) {
        let ch = usize::from(self.out.channels);
        let rate = u64::from(self.out.rate);
        let mut i = 0;
        while i < out.len() {
            if !self.playing {
                break;
            }
            let fade = self.before_fade();
            if self.current.is_none() {
                self.playing = false;
                break;
            }
            let ready = |s: &Stream| wait || s.queued_frames() * 1000 >= FADE_READY_MS * rate;
            let mut most = out.len();
            match fade {
                // the next song is not ready yet: this one goes on, and the fade is shorter
                Some((0, of)) if of > 0 && self.next.as_ref().is_some_and(ready) => {
                    self.begin_fade(of);
                    continue;
                }
                Some((until, _)) if until > 0 => most = most.min(i + (until as usize).saturating_mul(ch)),
                _ => {}
            }
            if let Some(f) = &self.fade {
                most = most.min(i + ((f.of - f.done) as usize).saturating_mul(ch));
            }
            let n = self.current.as_mut().map_or(0, |c| c.take(&mut out[i..most], wait, ch));
            self.mix(&mut out[i..i + n], wait);
            i += n;
            self.played += (n / ch) as u64;
            self.counts((n / ch) as u64);
            if let Some((jump, since)) = self.waits.take_if(|_| n > 0) {
                if self.heard.len() < HEARD_MOST {
                    self.heard.push(Heard { jump, ms: since.elapsed().as_millis() as u64 });
                }
            }
            if self.current.as_ref().is_some_and(Stream::done) {
                self.advance();
                continue;
            }
            self.prefetch();
            if n == 0 {
                // the decoder is behind: a gap, never a stall of the device
                break;
            }
        }
        out[i..].fill(0.0);
        self.equalizer.run(&mut out[..i]);
        self.drowse(&mut out[..i]);
        self.loud(&mut out[..i]);
        self.prefetch();
    }

    fn loud(&mut self, out: &mut [f32]) {
        if self.level == 1.0 && self.volume == 1.0 {
            return;
        }
        let step = 1.0 / (self.out.rate as f32 * VOLUME_RAMP);
        for frame in out.chunks_mut(usize::from(self.out.channels)) {
            self.level += (self.volume - self.level).clamp(-step, step);
            for s in frame {
                *s *= self.level;
            }
        }
    }

    /// Streams leave through `dead`, joined once the lock is let go (`Guard`),
    /// so a decoder busy in a slow read never holds up the player.
    fn drop_current(&mut self) {
        self.dead.extend(self.current.take());
        self.dead.extend(self.fade.take().map(|f| f.stream));
    }

    fn drop_next(&mut self) {
        self.dead.extend(self.next.take());
    }

    fn jump(&mut self, i: usize) -> Result<(), Refused> {
        let at = self.order.iter().position(|&o| o == i).ok_or(Refused::NotInQueue)?;
        self.go(at, 0);
        self.playing = true;
        self.waits = Some((false, Instant::now()));
        Ok(())
    }

    fn stop_at_end(&mut self) {
        self.ends();
        self.drop_current();
        self.drop_next();
        self.playing = false;
        self.over = true;
        self.waits = None;
        self.start_ms = 0;
        self.played = 0;
    }

    /// The play order changed under what plays: `to` says where each place is
    /// now, none for one that is gone. What plays goes on, and what was opened
    /// ahead stays if it still follows.
    fn moved(&mut self, to: impl Fn(usize) -> Option<usize>) {
        self.at = to(self.at).unwrap_or(self.at);
        if let Some(c) = &mut self.current {
            c.index = to(c.index).unwrap_or(c.index);
        }
        let next = self.next.as_ref().and_then(|n| to(n.index));
        if next.is_some() && next == self.after(self.at) {
            if let (Some(n), Some(i)) = (&mut self.next, next) {
                n.index = i;
            }
        } else {
            self.drop_next();
        }
        // in order, the queue is the order: shuffled and back, the change stays
        if !self.shuffle {
            if let Some(q) = &mut self.queue {
                q.arrange(&self.order);
            }
            self.order = (0..self.order.len()).collect();
        }
    }

    /// Where song `r` is, at `at` or as near to it as can be.
    fn find(&self, at: usize, r: &TrackRef) -> Option<usize> {
        let q = self.queue.as_ref()?;
        (0..self.order.len()).filter(|&n| q.item(self.order[n]).is_some_and(|i| &i.track_ref == r)).min_by_key(|n| n.abs_diff(at))
    }

    fn clear(&mut self) {
        self.ends();
        self.alive.end();
        self.drop_current();
        self.drop_next();
        self.queue = None;
        self.order.clear();
        self.at = 0;
        self.playing = false;
        self.over = false;
        self.waits = None;
        self.start_ms = 0;
        self.played = 0;
    }
}

struct Shared {
    inner: Mutex<Inner>,
    onlooker: Arc<Onlooker>,
}

/// Who is told when something else plays: on the output's own thread, which
/// has nothing else to do while the system asks for samples elsewhere
/// (`Feed::attend`).
#[derive(Default)]
struct Onlooker {
    said: Mutex<Said>,
    came: Condvar,
}

#[derive(Default)]
struct Said {
    /// something changed since it was last told
    news: bool,
    /// the player is gone
    over: bool,
    who: Option<Box<dyn FnMut() + Send>>,
}

impl Onlooker {
    fn said(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn news(&self) {
        self.said().news = true;
        self.came.notify_one();
    }
    fn over(&self) {
        let who = {
            let mut s = self.said();
            s.over = true;
            s.who.take()
        };
        self.came.notify_all();
        drop(who);
    }
    fn attend(&self) {
        let mut s = self.said();
        while !s.over {
            let Some(mut who) = s.news.then(|| s.who.take()).flatten() else {
                s = self.came.wait(s).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            s.news = false;
            drop(s);
            // may be the last to let go of the player: then it is over
            who();
            s = self.said();
            if s.over {
                // what it held goes outside the lock
                drop(s);
                return;
            }
            s.who = Some(who);
        }
    }
}

impl Shared {
    fn lock(&self) -> Guard<'_> {
        let mut g = Guard(Some(self.inner.lock().unwrap_or_else(|e| e.into_inner())), &self.onlooker);
        g.expire();
        g
    }
}

/// The lock on the player. Letting go of it joins the streams dropped while
/// it was held, after the mutex is free: their file handles (and keys) are
/// gone when the call that dropped them returns, and nobody waits on the
/// lock meanwhile.
struct Guard<'a>(Option<MutexGuard<'a, Inner>>, &'a Onlooker);

impl std::ops::Deref for Guard<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        self.0.as_deref().expect("held until dropped")
    }
}

impl std::ops::DerefMut for Guard<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        self.0.as_deref_mut().expect("held until dropped")
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let dead = self.0.as_mut().map(|g| std::mem::take(&mut g.dead));
        let news = self.0.as_mut().is_some_and(|g| {
            let now = g.look();
            g.told.as_mut().is_some_and(|t| std::mem::replace(t, now) != now)
        });
        self.0 = None;
        if news {
            self.1.news();
        }
        drop(dead);
    }
}

/// What an output pulls samples from.
#[derive(Clone)]
pub struct Feed(Arc<Shared>);

impl Feed {
    /// Fill `out` with interleaved samples at the output's format; what
    /// is not decoded yet is silence. For a device's callback.
    pub fn fill(&self, out: &mut [f32]) {
        self.0.lock().fill(out, false);
    }

    /// Keep the output's thread here until the player is gone: it tells
    /// whoever looks on (`Player::on_change`).
    pub fn attend(&self) {
        self.0.onlooker.attend();
    }

    /// Fill `out`, waiting for the decoder: for virtual clocks only.
    pub fn fill_waiting(&self, out: &mut [f32]) {
        self.0.lock().fill(out, true);
    }
}

pub struct Player {
    shared: Arc<Shared>,
    output: Mutex<Option<Box<dyn Output>>>,
}

impl Player {
    /// A player writing to `output`. `seed` drives the shuffle.
    pub fn new(mut output: Box<dyn Output>, seed: u64) -> Result<Player, Error> {
        let out = output.format();
        if out.rate == 0 || out.channels == 0 {
            return Err(Error::Output("no format".into()));
        }
        let inner = Inner {
            out,
            queue: None,
            order: Vec::new(),
            at: 0,
            playing: false,
            over: false,
            shuffle: false,
            repeat: Repeat::Off,
            seed,
            locked: false,
            alive: Alive::new(wall_clock(), false),
            played_out: false,
            clock: wall_clock(),
            gain: Gain::default(),
            volume: 1.0,
            level: 1.0,
            network: Network::default(),
            original_on_data: false,
            speed: None,
            current: None,
            next: None,
            fade_ms: 0,
            fade: None,
            under: Vec::new(),
            equalizer: Equalizer::new(out.rate, usize::from(out.channels)),
            sleep: Sleep::Off,
            drowsy: 1.0,
            start_ms: 0,
            played: 0,
            last_error: None,
            waits: None,
            // whole from the start: the output's thread only fills it
            heard: Vec::with_capacity(HEARD_MOST),
            sounds: None,
            sounded: 0,
            listened: Vec::with_capacity(64),
            dead: Vec::new(),
            told: None,
        };
        let shared = Arc::new(Shared { inner: Mutex::new(inner), onlooker: Arc::default() });
        output.start(Feed(shared.clone()))?;
        Ok(Player { shared, output: Mutex::new(Some(output)) })
    }

    /// `f` once now, and each time another song plays, or play stops, goes on
    /// or jumps: on the output's thread, until the player is gone. One only.
    pub fn on_change(&self, f: impl FnMut() + Send + 'static) {
        {
            let mut g = self.inner();
            if g.told.is_some() {
                return;
            }
            g.told = Some(g.look());
        }
        self.shared.onlooker.said().who = Some(Box::new(f));
        self.shared.onlooker.news();
    }

    /// The tags of the song that plays, held with the queue, locked or not.
    pub fn tags(&self) -> Option<commonty_music_core::tags::Tags> {
        let g = self.inner();
        g.item(g.at).map(|i| i.track.tags())
    }

    fn inner(&self) -> Guard<'_> {
        self.shared.lock()
    }

    fn unlocked(&self) -> Result<Guard<'_>, Refused> {
        let g = self.inner();
        if g.locked {
            return Err(Refused::Locked);
        }
        Ok(g)
    }

    /// Play `queue` from its track `start`, replacing the old queue (and
    /// dropping its keys). Not while locked.
    pub fn set_queue(&self, queue: LockedQueue, start: usize) -> Result<(), Refused> {
        self.set_queue_since(queue, start, Instant::now())
    }

    /// The same, for a press at `since`: what was asked before the queue was
    /// ready is part of the wait (`heard`).
    pub fn set_queue_since(&self, queue: LockedQueue, start: usize, since: Instant) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        if queue.is_empty() {
            return Err(Refused::Empty);
        }
        let n = queue.len();
        let start = start.min(n - 1);
        g.clear();
        let mut seed = g.seed;
        g.order = if g.shuffle { queue::shuffled(n, start, &mut seed) } else { (0..n).collect() };
        g.seed = seed;
        g.install(queue);
        let at = g.order.iter().position(|&i| i == start).unwrap_or(0);
        g.go(at, 0);
        g.playing = true;
        g.waits = Some((false, since));
        Ok(())
    }

    /// Songs after the last of the queue `of` is the token of. False, and nothing
    /// added, once the player has another queue. One that had played out goes on.
    pub fn add(&self, of: &Alive, more: LockedQueue) -> Result<bool, Refused> {
        let mut g = self.unlocked()?;
        if more.is_empty() || !Arc::ptr_eq(&g.alive.0, &of.0) || !of.is() {
            return Ok(false);
        }
        let Some(queue) = g.queue.as_mut() else { return Ok(false) };
        let old = queue.len();
        queue.append(more);
        let new = queue.len();
        let last = g.at + 1 == g.order.len();
        g.order.extend(old..new);
        if last {
            // what was to follow the last song was the first again, or nothing
            g.drop_next();
            if g.current.is_none() {
                let at = g.at + 1;
                g.go(at, 0);
                g.playing = true;
            }
        }
        Ok(true)
    }

    /// Songs the person puts in: after the one that plays (`next`), or after the
    /// last. A queue that had played out goes on with them.
    pub fn insert(&self, more: LockedQueue, next: bool) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        let (n, k, at) = (g.order.len(), more.len(), g.at);
        if n == 0 {
            return Err(Refused::Empty);
        }
        let (place, i) = if next { (at + 1, g.order[at] + 1) } else { (n, n) };
        if let Some(q) = g.queue.as_mut() {
            q.insert(i, more);
        }
        for o in g.order.iter_mut().filter(|o| **o >= i) {
            *o += k;
        }
        g.order.splice(place..place, i..i + k);
        g.moved(|x| Some(if x < place { x } else { x + k }));
        if g.over && k > 0 {
            g.go(place, 0);
            g.playing = true;
            g.waits = Some((false, Instant::now()));
        }
        Ok(())
    }

    /// Take the song `r` at `at` of the play order out. The one that plays gives
    /// way to the next; one that is gone already is no error.
    pub fn take_out(&self, at: usize, r: &TrackRef) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        let Some(place) = g.find(at, r) else { return Ok(()) };
        if g.order.len() == 1 {
            g.clear();
            return Ok(());
        }
        let i = g.order.remove(place);
        if let Some(q) = g.queue.as_mut() {
            q.remove(i);
        }
        for o in g.order.iter_mut().filter(|o| **o > i) {
            *o -= 1;
        }
        let (now, playing) = (place == g.at && !g.over, g.playing);
        if place == g.at {
            g.drop_current();
        }
        g.moved(|x| match x.cmp(&place) {
            std::cmp::Ordering::Less => Some(x),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(x - 1),
        });
        let n = g.order.len();
        if now {
            let to = if place < n { place } else { 0 };
            if place < n || g.repeat != Repeat::Off {
                g.go(to, 0);
                g.playing = playing;
                g.waits = playing.then(|| (false, Instant::now()));
            } else {
                g.at = n - 1;
                g.stop_at_end();
            }
        }
        g.at = g.at.min(n - 1);
        Ok(())
    }

    /// Move the song `r` at `from` of the play order to `to`; what plays goes on.
    pub fn move_to(&self, from: usize, to: usize, r: &TrackRef) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        let Some(from) = g.find(from, r) else { return Ok(()) };
        let to = to.min(g.order.len() - 1);
        let i = g.order.remove(from);
        g.order.insert(to, i);
        g.moved(|x| Some(if x == from { to } else if from < x && x <= to { x - 1 } else if to <= x && x < from { x + 1 } else { x }));
        Ok(())
    }

    /// The songs that were listened to since this was last asked, each once,
    /// the first first. What still plays is not among them.
    pub fn listened(&self) -> Vec<Listened> {
        std::mem::take(&mut self.inner().listened)
    }

    /// The waits that ended since this was last asked, each once.
    pub fn heard(&self) -> Vec<Heard> {
        let mut g = self.inner();
        let n = g.heard.len();
        g.heard.drain(..n).collect()
    }

    /// Drop the queue and its keys, and stop.
    pub fn clear(&self) {
        self.inner().clear();
    }

    /// The device was locked out or removed: the queue's keys go now.
    pub fn lock_out(&self) {
        let mut g = self.inner();
        g.clear();
        g.locked = true;
    }

    /// Commonty locked: from now only play, pause, next, previous and seek
    /// within the queue work.
    pub fn lock(&self) {
        let mut g = self.inner();
        if !g.locked {
            let now = (g.clock)();
            g.alive.locked_at(now);
        }
        g.locked = true;
    }

    /// Commonty locks: the queue goes on if every song of it can (`library`
    /// has those kept on this device), and what sounds is not interrupted
    /// where nothing of it had to be opened anew. Else it is refused, and
    /// the caller locks the player out.
    pub fn lock_on(&self, library: &dyn Library) -> Result<(), Refused> {
        let state = self.snapshot();
        if state.queue.is_empty() {
            return Err(Refused::Empty);
        }
        // the library is asked with the player free
        let was = self.unlocked()?.queue.as_ref().map(LockedQueue::copy).ok_or(Refused::Empty)?;
        if !was.plays_on() {
            let queue = was.locked(library).ok_or(Refused::NotInQueue)?;
            self.restore(queue, &state)?;
        }
        drop(was);
        let mut g = self.unlocked()?;
        // another queue came in between
        if !g.queue.as_ref().is_some_and(LockedQueue::plays_on) {
            return Err(Refused::Mismatch);
        }
        let now = (g.clock)();
        g.alive.locked_at(now);
        g.locked = true;
        Ok(())
    }

    /// What the app knows of the queue's songs, each where it has said it.
    pub fn known(&self) -> Vec<(TrackRef, Of)> {
        self.inner().queue.as_ref().map(LockedQueue::known).unwrap_or_default()
    }

    /// Commonty unlocked; the open library is the proof.
    pub fn unlock(&self, _library: &dyn Library) {
        let mut g = self.inner();
        g.locked = false;
        g.alive.unlocked();
    }

    /// The clock the bound on a locked queue reads (`LOCKED_MOST_MS`)
    pub fn set_clock(&self, clock: Clock) {
        let mut g = self.inner();
        *g.alive.0.clock.lock().unwrap_or_else(|e| e.into_inner()) = clock.clone();
        g.clock = clock;
    }

    /// Whether the queue played out while locked since this was last asked:
    /// the app then brings it back at its first song
    pub fn take_played_out(&self) -> bool {
        std::mem::take(&mut self.inner().played_out)
    }

    /// The queue's token, for what else holds its files (`Alive`)
    pub fn alive(&self) -> Alive {
        self.inner().alive.clone()
    }

    pub fn play(&self) -> Result<(), Refused> {
        let mut g = self.inner();
        if g.queue.is_none() {
            return Err(Refused::Empty);
        }
        if g.current.is_none() {
            let (at, ms) = (g.at, g.position_ms());
            g.go(at, ms);
        }
        g.playing = true;
        Ok(())
    }

    pub fn pause(&self) {
        let mut g = self.inner();
        g.playing = false;
        // what the person stopped waiting for is no wait
        g.waits = None;
    }

    pub fn toggle(&self) -> Result<(), Refused> {
        if self.inner().playing {
            self.pause();
            Ok(())
        } else {
            self.play()
        }
    }

    /// The next track in the play order; at the end, the first with repeat
    /// on, else stop.
    pub fn next(&self) -> Result<(), Refused> {
        let mut g = self.inner();
        let n = g.order.len();
        if n == 0 {
            return Err(Refused::Empty);
        }
        g.waits = g.playing.then(|| (false, Instant::now()));
        if g.at + 1 < n {
            let at = g.at + 1;
            g.go(at, 0);
        } else if g.repeat != Repeat::Off {
            g.go(0, 0);
        } else {
            g.stop_at_end();
        }
        Ok(())
    }

    /// Back to the start of the track when past `RESTART_MS`, else the one
    /// before.
    pub fn previous(&self) -> Result<(), Refused> {
        let mut g = self.inner();
        let n = g.order.len();
        if n == 0 {
            return Err(Refused::Empty);
        }
        let at = if g.position_ms() > RESTART_MS {
            g.at
        } else if g.at > 0 {
            g.at - 1
        } else if g.repeat == Repeat::All {
            n - 1
        } else {
            g.at
        };
        let playing = g.playing;
        g.go(at, 0);
        g.playing = playing;
        g.waits = playing.then(|| (false, Instant::now()));
        Ok(())
    }

    /// Go to `ms` in the current track.
    pub fn seek(&self, ms: u64) -> Result<(), Refused> {
        let mut g = self.inner();
        if g.queue.is_none() {
            return Err(Refused::Empty);
        }
        let len = g.item(g.at).and_then(|i| i.track.length_ms);
        let ms = len.map_or(ms, |l| ms.min(l));
        let at = g.at;
        g.go(at, ms);
        // a song pressed and begun at a place is one press
        if !matches!(g.waits, Some((false, _))) {
            g.waits = g.playing.then(|| (true, Instant::now()));
        }
        Ok(())
    }

    /// Play a track of the queue. A track outside the queue is refused,
    /// locked or not: a new queue is made from the library instead.
    pub fn play_ref(&self, r: &TrackRef) -> Result<(), Refused> {
        let mut g = self.inner();
        let i = g.queue.as_ref().ok_or(Refused::Empty)?.index_of(r).ok_or(Refused::NotInQueue)?;
        g.jump(i)
    }

    /// The same by its place among the queue's songs, where one may stand twice.
    pub fn play_item(&self, i: usize) -> Result<(), Refused> {
        self.inner().jump(i)
    }

    pub fn set_shuffle(&self, on: bool) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        if g.shuffle == on {
            return Ok(());
        }
        g.shuffle = on;
        let n = g.order.len();
        if n > 0 {
            let cur = g.order[g.at];
            let mut seed = g.seed;
            g.order = if on { queue::shuffled(n, cur, &mut seed) } else { (0..n).collect() };
            g.seed = seed;
            g.at = g.order.iter().position(|&i| i == cur).unwrap_or(0);
        }
        g.drop_next();
        Ok(())
    }

    pub fn set_repeat(&self, r: Repeat) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        g.repeat = r;
        g.drop_next();
        Ok(())
    }

    pub fn set_gain(&self, mode: Gain) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        g.gain = mode;
        g.drop_next();
        Ok(())
    }

    /// How fast what is of `space` is said, in hundredths, at its own pitch.
    /// What plays goes on from where it is.
    pub fn set_speed(&self, space: &str, speed: u32) {
        let mut g = self.inner();
        g.speed = Some((space.into(), speed.clamp(SPEED_LEAST, SPEED_MOST)));
        let now = |s: &Option<Stream>| s.as_ref().and_then(|s| Some(s.speed != g.speed_of(&g.item(s.index)?.track_ref))).unwrap_or(false);
        let (current, next) = (now(&g.current), now(&g.next));
        if next {
            g.drop_next();
        }
        if current {
            let (at, ms) = (g.at, g.position_ms());
            g.go(at, ms);
        }
    }

    /// How long one song fades into the next, 0 for not at all. Songs of an
    /// album in its order never do.
    pub fn set_fade(&self, ms: u64) {
        self.inner().fade_ms = ms.min(FADE_MOST_MS);
    }

    pub fn set_equalizer(&self, curve: Curve) {
        self.inner().equalizer.set(curve);
    }

    /// When play stops by itself. The one set last counts.
    pub fn set_sleep(&self, sleep: Sleep) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        g.wake();
        g.sleep = sleep;
        Ok(())
    }

    /// The sleep timer after `ms` from now.
    pub fn sleep_in(&self, ms: u64) -> Result<(), Refused> {
        let now = (self.inner().clock)();
        self.set_sleep(Sleep::At(now.saturating_add(ms)))
    }

    /// How loud, 0 to 1 of the samples; what plays goes there at once. Also
    /// while locked: it gives nothing away.
    pub fn set_volume(&self, to: f32) {
        let mut g = self.inner();
        g.volume = if to.is_finite() { to.clamp(0.0, 1.0) } else { 1.0 };
        if !g.playing {
            g.level = g.volume;
        }
    }

    /// The setting "original on mobile data".
    pub fn set_original_on_data(&self, on: bool) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        if g.original_on_data != on {
            g.original_on_data = on;
            g.drop_next();
        }
        Ok(())
    }

    /// The system's network changed; tracks opened from now follow it.
    pub fn set_network(&self, network: Network) {
        let mut g = self.inner();
        if g.network != network {
            g.network = network;
            g.drop_next();
        }
    }

    pub fn status(&self) -> Status {
        let g = self.inner();
        let item = g.item(g.at);
        Status {
            speed: item.as_ref().map_or(100, |i| g.speed_of(&i.track_ref)),
            track: item.as_ref().map(|i| i.track_ref.clone()),
            at: g.at,
            by_hand: g.order.get(g.at).is_some_and(|&i| g.queue.as_ref().is_some_and(|q| q.by_hand(i))),
            position_ms: g.position_ms(),
            length_ms: item.and_then(|i| i.track.length_ms),
            playing: g.playing,
            locked: g.locked,
            sleep: g.sleep,
            sleep_left_ms: if let Sleep::At(t) = g.sleep { Some(t.saturating_sub((g.clock)())) } else { None },
            buffered_ms: (g.current.as_ref().map_or(0, Stream::queued_frames) + g.next.as_ref().map_or(0, Stream::queued_frames)) * 1000
                / u64::from(g.out.rate),
            next_ready_ms: g.next.as_ref().map(|s| s.queued_frames() * 1000 / u64::from(g.out.rate)),
            last_error: g.last_error.clone(),
        }
    }

    /// The state to hand another device.
    pub fn snapshot(&self) -> State {
        let g = self.inner();
        State {
            queue: g.queue.as_ref().map(LockedQueue::refs).unwrap_or_default(),
            order: g.order.clone(),
            at: g.at,
            position_ms: g.position_ms(),
            playing: g.playing,
            shuffle: g.shuffle,
            repeat: g.repeat,
        }
    }

    /// Carry on from another device's state, with the queue built from its
    /// `queue` here. Not while locked.
    pub fn restore(&self, queue: LockedQueue, state: &State) -> Result<(), Refused> {
        let mut g = self.unlocked()?;
        let n = queue.len();
        let mut seen = vec![false; n];
        let fits = queue.refs() == state.queue
            && state.order.len() == n
            && state.order.iter().all(|&i| i < n && !std::mem::replace(&mut seen[i], true))
            && (n == 0 || state.at < n);
        if !fits {
            return Err(Refused::Mismatch);
        }
        g.clear();
        g.install(queue);
        g.order = state.order.clone();
        g.shuffle = state.shuffle;
        g.repeat = state.repeat;
        g.at = state.at;
        g.start_ms = state.position_ms;
        if state.playing && n > 0 {
            g.go(state.at, state.position_ms);
            g.playing = true;
        }
        Ok(())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // quitting: the queue's keys go before the output stops
        self.inner().clear();
        self.shared.onlooker.over();
        *self.output.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
