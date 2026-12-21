//! Converting a video the window cannot play (movies.md, Playing). On one
//! of the person's own boxes first (`placement::choose`: only a box whose
//! owner can already see the library; here the viewer's own): the device
//! dials it on the movies ALPN with a signed order carrying the stored
//! file's chunk keys, and the box reads, opens and converts it in memory
//! (storage-net convert.rs). Else on this computer: ffmpeg here, contained
//! (sandbox.rs), reads it by ranges from a session on 127.0.0.1 that answers
//! only ffmpeg's own sockets (the file decrypted in memory, part by part,
//! never written out). Either way H.264 and AAC in fragmented MP4, read by
//! the window from the `photo:` scheme ("/<token>/mc/<session>/<n>") and
//! appended as a direct file's.
use crate::device::Device;
use commonty_movies_convert::order::{self, Kind, Order};
use commonty_movies_convert::plan::{self, Encoder, Target};
use commonty_movies_convert::segments::{Piece, Segments};
use commonty_movies_convert::{sandbox, serve};
use commonty_movies_core::access::{Library, Members};
use commonty_movies_core::placement::{self, BoxFacts, Placement, Viewer};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Manager;

/// Pieces kept behind the newest one asked for (about two minutes).
const BEHIND: usize = 60;
/// How far ffmpeg runs ahead of the window: past this many pieces and
/// bytes it waits (its output pipe fills and it stops reading the file),
/// so a film is never read whole into memory ahead of the player.
const AHEAD_PIECES: usize = 3;
const AHEAD_BYTES: usize = 64 << 20;
/// Sessions at once on this device: a new one ends the oldest.
const MOST: usize = 2;
/// A box has this long to send its first piece before the next is asked
/// (or this device converts itself, when it can and no box is left).
const BOX_FIRST: Duration = Duration::from_secs(4);
/// A box silent this long: this device converts too, when it can, and the
/// first of the two to send a piece plays (three silent boxes kept a film
/// from starting for twelve seconds)
const BOX_HEDGE: Duration = Duration::from_millis(800);
/// The account's own boxes are asked of the storage Worker at most this often.
const MINE_FOR: Duration = Duration::from_secs(600);

#[derive(Default)]
pub(crate) struct Pieces { got: BTreeMap<usize, Arc<Vec<u8>>>, next: usize, done: bool, failed: Option<String>, stopped: bool }

pub(crate) type Shared = Arc<(Mutex<Pieces>, Condvar)>;

fn push(p: &Shared, next: std::io::Result<Option<Vec<u8>>>) -> bool {
    let (lock, cv) = &**p;
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    let more = match next {
        Ok(Some(b)) => { let n = g.got.keys().next_back().map_or(0, |k| k + 1); g.got.insert(n, Arc::new(b)); true }
        Ok(None) => { g.done = true; false }
        Err(e) => { g.failed = Some(e.to_string()); g.done = true; false }
    };
    // what is long played leaves memory
    let keep_from = g.next.saturating_sub(BEHIND);
    g.got.retain(|k, _| *k == 0 || *k >= keep_from);
    cv.notify_all();
    // far enough ahead of what the window asked for: wait for it
    while more && !g.stopped && too_far(&g) {
        g = cv.wait_timeout(g, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
    }
    more && !g.stopped
}

fn too_far(g: &Pieces) -> bool {
    let ahead = g.got.range(g.next + 1..);
    ahead.clone().count() > AHEAD_PIECES && ahead.map(|(_, b)| b.len()).sum::<usize>() > AHEAD_BYTES
}

pub(crate) enum Stop {
    Here { child: Arc<Mutex<Option<std::process::Child>>>, _serve: serve::Session },
    Box(tokio::task::AbortHandle),
}

struct Running {
    pieces: Shared,
    stop: Stop,
    order: u64,
}
impl Drop for Running {
    fn drop(&mut self) {
        // a producer waiting for the window goes
        let (lock, cv) = &*self.pieces;
        lock.lock().unwrap_or_else(|e| e.into_inner()).stopped = true;
        cv.notify_all();
        match &self.stop {
            Stop::Here { child, .. } => if let Ok(mut c) = child.lock() { if let Some(c) = c.as_mut() { let _ = c.kill(); let _ = c.wait(); } },
            // the stream goes with the task: the box stops its converter
            Stop::Box(h) => h.abort(),
        }
    }
}

fn sessions() -> &'static Mutex<HashMap<String, Running>> {
    static S: OnceLock<Mutex<HashMap<String, Running>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

type Mine = Mutex<Option<(Instant, Vec<u64>)>>;

fn mine() -> &'static Mine {
    static M: OnceLock<Mine> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// The account's boxes changed (one added, removed or settled): asked
/// again before the next conversion.
pub(crate) fn boxes_changed() {
    mine().lock().unwrap_or_else(|e| e.into_inner()).take();
}

// a box an order with keys may go to: one the account lists now, never on
// a list from before or when the list cannot be had
fn still_mine(place: u64, now: Result<Vec<u64>, String>) -> Result<(), String> {
    match now {
        Ok(p) if p.contains(&place) => Ok(()),
        Ok(_) => Err("that box is not one of yours now".into()),
        Err(e) => Err(format!("your boxes could not be checked: {e}")),
    }
}

/// Every conversion ends (the device locked).
pub(crate) fn forget() {
    sessions().lock().unwrap_or_else(|e| e.into_inner()).clear();
    mine().lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// Whether this computer can convert: Linux (where the session checks the
/// sockets are ffmpeg's own), with ffmpeg on its path and something to
/// contain it (sandbox.rs); asked again each time while nothing can.
pub(crate) fn available() -> bool {
    have_ffmpeg() && sandbox::containment().is_some()
}

fn have_ffmpeg() -> bool {
    static A: OnceLock<bool> = OnceLock::new();
    *A.get_or_init(|| cfg!(target_os = "linux") && std::process::Command::new("ffmpeg").arg("-version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()))
}

impl Device {
    /// Whether this person can have a video converted: on this computer,
    /// or on one of their own boxes (as last asked, unless `ask`: the
    /// library's first paint asks nothing of the network).
    pub(crate) fn movies_converts(&self, ask: bool) -> bool {
        if available() { return true; }
        let known = if ask { self.my_box_places() } else { mine().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.1.clone()) };
        known.is_some_and(|p| !p.is_empty())
    }

    /// The account's boxes asked again when last asked long ago, off the
    /// window's calls: what the library's next answer says of converting.
    pub(crate) fn movies_converts_behind(&self) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static ASKING: AtomicBool = AtomicBool::new(false);
        if available() || ASKING.swap(true, Ordering::SeqCst) { return; }
        let _ = self.my_box_places();
        ASKING.store(false, Ordering::SeqCst);
    }

    // the places of the account's own boxes this device reaches, asked of
    // the storage Worker at most every MINE_FOR (for choosing; an order is
    // signed only after `fresh_box_places` says the box is still one)
    fn my_box_places(&self) -> Option<Vec<u64>> {
        if let Some((at, p)) = mine().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if at.elapsed() < MINE_FOR { return Some(p.clone()); }
        }
        self.fresh_box_places().ok()
    }

    // the account's own boxes as the storage Worker lists them now
    fn fresh_box_places(&self) -> Result<Vec<u64>, String> {
        let boxes = self.with_client(|c| {
            let base = crate::net::relay(c).ok_or("no storage service")?;
            commonty_storage_net::mine::list_boxes(c, &commonty_storage_net::mine::WorkerSlots::new(&base, c.device_key()))
        });
        let places: Option<Vec<u64>> = boxes.as_ref().ok().map(|b| b.iter().filter_map(|b| b.place).collect());
        *mine().lock().unwrap_or_else(|e| e.into_inner()) = places.clone().map(|p| (Instant::now(), p));
        boxes.map(|_| places.unwrap_or_default())
    }

    /// Start converting `video` from `from` seconds: the session's id and
    /// what the window's MediaSource takes.
    pub(crate) fn movie_convert(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        let video = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).ok_or("say which video")?.to_string();
        let from = action["from"].as_f64().unwrap_or(0.0).max(0.0);
        let target = Target::for_link(action["kbps"].as_u64().map_or(12_000, |k| k as u32));
        // rewrapped, not encoded again, when the window plays what it holds
        // a picture subtitle burned in: converted whole
        let burn = action["burn"].as_u64().filter(|n| *n < 32).map(|n| n as u32);
        let copied = if burn.is_some() { None } else { self.movie_copy(&video, action["copy"].as_str()) };
        let copy = copied.as_ref().map(|c| c.0).unwrap_or_default();
        let account = self.bound().and_then(|b| b.key()).map(hex::encode).unwrap_or_default();
        // a family library's films are in its namespace: they convert here
        let places = if self.movies_space() == "me" { self.my_box_places().unwrap_or_default() } else { Vec::new() };
        let facts: Vec<BoxFacts> = places.iter().map(|p| BoxFacts {
            id: p.to_string(), owner: account.clone(), opted_out: false, up: self.net.answering(*p),
            // what a box has spare is its own to say: it refuses when full
            hw_encode: false, spare: 10, upload: 0,
        }).collect();
        let viewer = Viewer { account: account.clone(), others_running: 0, metered_room: false, device_converts: available() };
        let lib = Library::Personal(account);
        let mut tried = Vec::new();
        let (pieces, stop, on) = loop {
            let left: Vec<BoxFacts> = facts.iter().filter(|f| !tried.contains(&f.id)).cloned().collect();
            match placement::choose(&lib, &Members::default(), &viewer, &left) {
                Placement::Box(id) => {
                    tried.push(id.clone());
                    let place: u64 = id.parse().map_err(|_| "a box's place")?;
                    let boxed = match self.movie_convert_on_box(place, &video, from, target, copy, burn) {
                        Ok(b) => b,
                        Err(e) => { eprintln!("movies: box {place} did not convert: {e}"); continue; }
                    };
                    let here = || self.movie_convert_here(app, &video, from, target, copy, burn);
                    match race(boxed, viewer.device_converts.then_some(here)) {
                        Ok((p, s, on)) => break (p, s, on),
                        Err(e) => eprintln!("movies: box {place} did not convert: {e}"),
                    }
                }
                Placement::Device => {
                    let (p, s) = self.movie_convert_here(app, &video, from, target, copy, burn)?;
                    break (p, s, "here");
                }
                // ffmpeg here, but nothing to contain it: never run bare
                Placement::Cannot if have_ffmpeg() => return Err(sandbox::UNSAFE.into()),
                Placement::Cannot => return Err("this device cannot convert videos, and none of your boxes can now".into()),
            }
        };
        let id = keep_session(pieces, stop)?;
        // a copy keeps the file's own times: the window's offset is 0
        let (mime, offset) = match &copied { Some((_, m)) => (m.clone(), 0.0), None => (plan::MIME.to_string(), from) };
        Ok(json!({ "session": id, "mime": mime, "from": from, "offset": offset, "on": on, "copied": copied.is_some() }))
    }

    // one of the person's boxes converts it: the order signed here, the
    // pieces read from the stream as they come (race() waits for the first).
    // The box is dialled while the storage Worker says it is still the
    // account's; the order (the chunk keys) goes only once it has said so
    fn movie_convert_on_box(&self, place: u64, video: &str, from: f64, target: Target, copy: plan::Copy, burn: Option<u32>) -> Result<(Shared, Stop), String> {
        let (name, skip, total, container) = self.movie_stored(video)?;
        let (wire, addr, t, rt) = self.with_client(|c| {
            let (addr, box_key, t, rt) = self.net.box_dial(c, place).ok_or("that box is not on the network")?;
            let owner = c.access().owner.ok_or("no storage owner")?;
            let file = commonty_storage::shared::encode(&c.keyed_file(&name).map_err(|e| e.to_string())?);
            let key = c.device_key();
            let o = Order {
                to: box_key, owner, device: key.public(), at: crate::device::now(),
                nonce: commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?,
                container, from_ms: (from * 1000.0) as u64, height: target.height, kbps: target.kbps, copy: copy.byte(), burn: burn.map_or(order::NO_BURN, |b| b as u8), skip, total, file,
            };
            let sig = key.sign(&o.signed_bytes());
            Ok((o.encode(&sig), addr, t, rt))
        })?;
        let pieces: Shared = Arc::default();
        let p2 = pieces.clone();
        let (go, gone) = tokio::sync::oneshot::channel::<()>();
        let task = rt.spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let got = async {
                let conn = tokio::time::timeout(Duration::from_secs(10), t.dial(&addr, order::ALPN)).await
                    .map_err(|_| std::io::Error::other("the box did not answer"))??;
                let mut s = conn.open().await?;
                // the keys wait for the Worker's word on the box
                gone.await.map_err(|_| std::io::Error::other("that box is not one of yours now"))?;
                s.send.write_all(&wire).await?;
                s.send.shutdown().await?;
                loop {
                    let mut head = [0u8; 5];
                    s.recv.read_exact(&mut head).await?;
                    let (kind, len) = order::parse_head(&head)?;
                    let mut body = vec![0u8; len];
                    s.recv.read_exact(&mut body).await?;
                    match kind {
                        Kind::Piece => { if !push(&p2, Ok(Some(body))) { return Ok(()); } }
                        Kind::End => return Ok(()),
                        Kind::Fail => return Err(std::io::Error::other(String::from_utf8_lossy(&body).into_owned())),
                        _ => return Err(std::io::Error::other("the box said something else")),
                    }
                }
            }.await;
            push(&p2, got.map(|()| None));
        });
        // the chunk keys go only to a box that is the account's now
        if let Err(e) = still_mine(place, self.fresh_box_places()) {
            task.abort();
            return Err(e);
        }
        let _ = go.send(());
        Ok((pieces, Stop::Box(task.abort_handle())))
    }

    fn movie_convert_here(&self, app: &tauri::AppHandle, video: &str, from: f64, target: Target, copy: plan::Copy, burn: Option<u32>) -> Result<(Shared, Stop), String> {
        let (total, container) = self.movie_file(video)?;
        let handle = app.clone();
        let v2 = video.to_string();
        let read: serve::Ranges = Arc::new(move |at, len| handle.state::<Device>().movie_range(&v2, at, len));
        convert_here(total, &container, read, target, from, copy, burn)
    }

    pub(crate) fn movie_convert_stop(&self, action: &Value) {
        if let Some(s) = action["session"].as_str() { end_session(s); }
    }

    /// Piece `n` of a session ("/<token>/mc/<session>/<n>"), waited for up
    /// to 20 seconds while ffmpeg makes it; none past the end.
    pub(crate) fn movie_piece(&self, path: &str) -> Result<Vec<u8>, String> {
        self.unlocked_here()?;
        let mut parts = path.trim_start_matches('/').split('/');
        let (token, kind, session, n) = (parts.next(), parts.next(), parts.next().unwrap_or_default(), parts.next().and_then(|n| n.parse::<usize>().ok()).ok_or("no such piece")?);
        if kind != Some("mc") || token != Some(self.movies_token()?.as_str()) { return Err("no such piece".into()); }
        piece(session, n)
    }
}

/// A conversion's pieces kept under a fresh session id (a new one past
/// MOST ends the oldest).
pub(crate) fn keep_session(pieces: Shared, stop: Stop) -> Result<String, String> {
    let id = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let mut all = sessions().lock().unwrap_or_else(|e| e.into_inner());
    let order = all.values().map(|r| r.order).max().unwrap_or(0) + 1;
    while all.len() >= MOST {
        let oldest = all.iter().min_by_key(|(_, r)| r.order).map(|(k, _)| k.clone());
        if let Some(k) = oldest { all.remove(&k); }
    }
    all.insert(id.clone(), Running { pieces, stop, order });
    Ok(id)
}

/// What `piece` says of a piece not made yet.
pub(crate) const NOT_YET: &str = "still converting";

/// A session ended (the player closed or sought elsewhere).
pub(crate) fn end_session(id: &str) { sessions().lock().unwrap_or_else(|e| e.into_inner()).remove(id); }

/// Piece `n` of session `session`, waited for up to 20 seconds.
pub(crate) fn piece(session: &str, n: usize) -> Result<Vec<u8>, String> {
    let pieces = sessions().lock().unwrap_or_else(|e| e.into_inner()).get(session).map(|r| r.pieces.clone()).ok_or("no such session")?;
    piece_of(&pieces, n)
}

// piece `n` of a conversion's pieces, waited for up to 20 seconds
fn piece_of(pieces: &Shared, n: usize) -> Result<Vec<u8>, String> {
    let (lock, cv) = &**pieces;
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    g.next = g.next.max(n);
    // the producer may go on
    cv.notify_all();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(b) = g.got.get(&n) { return Ok(b.to_vec()); }
        if g.done { return Err(g.failed.clone().unwrap_or_else(|| "the end".into())); }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { return Err(NOT_YET.into()); }
        g = cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// ffmpeg on this computer, contained, reading the file `read` gives by
/// ranges from a session that answers only its sockets: its pieces as
/// they come, and what stops it.
/// Whether a conversion has begun by `until`: its first piece (Some(Ok)),
/// its refusal or failure (Some(Err)), or nothing yet (None).
fn first(p: &Shared, until: Instant) -> Option<Result<(), String>> {
    let (lock, cv) = &**p;
    let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if !g.got.is_empty() { return Some(Ok(())); }
        if g.done { return Some(Err(g.failed.clone().unwrap_or_else(|| "it ended before a piece".into()))); }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() { return None; }
        g = cv.wait_timeout(g, left.min(Duration::from_millis(50))).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// A box's conversion, begun: it plays if it sends a piece within
/// BOX_HEDGE. Silent past that, this device converts too when it can
/// (`here`), and the first of the two to send a piece plays; the other is
/// stopped. A box refusing, failing, or silent for BOX_FIRST with nothing
/// here to race it: the error, and the next box is asked.
fn race<F: FnOnce() -> Result<(Shared, Stop), String>>(boxed: (Shared, Stop), here: Option<F>) -> Result<(Shared, Stop, &'static str), String> {
    let started = Instant::now();
    let stopped = |(pieces, stop): (Shared, Stop)| drop(Running { pieces, stop, order: 0 });
    match first(&boxed.0, started + BOX_HEDGE) {
        Some(Ok(())) => return Ok((boxed.0, boxed.1, "box")),
        Some(Err(e)) => { stopped(boxed); return Err(e); }
        None => {}
    }
    let mut local = match here.map(|f| f()) {
        Some(Ok(l)) => Some(l),
        Some(Err(e)) => { eprintln!("movies: this device did not convert: {e}"); None }
        None => None,
    };
    let mut boxed = Some(boxed);
    loop {
        let tick = Instant::now() + Duration::from_millis(20);
        if let Some(b) = &boxed {
            match first(&b.0, tick) {
                Some(Ok(())) => {
                    if let Some(l) = local.take() { stopped(l); }
                    let b = boxed.take().ok_or("the box")?;
                    return Ok((b.0, b.1, "box"));
                }
                Some(Err(e)) => { eprintln!("movies: a box did not convert: {e}"); if let Some(b) = boxed.take() { stopped(b); } }
                None if started.elapsed() > BOX_FIRST && local.is_none() => {
                    if let Some(b) = boxed.take() { stopped(b); }
                    return Err("no first piece in time".into());
                }
                None => {}
            }
        }
        if let Some(l) = &local {
            match first(&l.0, Instant::now() + Duration::from_millis(20)) {
                Some(Ok(())) => {
                    if let Some(b) = boxed.take() { stopped(b); }
                    let l = local.take().ok_or("here")?;
                    return Ok((l.0, l.1, "here"));
                }
                Some(Err(e)) => {
                    if let Some(l) = local.take() { stopped(l); }
                    if boxed.is_none() { return Err(e); }
                }
                None => {}
            }
        }
        if boxed.is_none() && local.is_none() { return Err("nothing converted it".into()); }
    }
}

pub(crate) fn convert_here(total: u64, container: &str, read: serve::Ranges, target: Target, from: f64, copy: plan::Copy, burn: Option<u32>) -> Result<(Shared, Stop), String> {
    let pid = Arc::new(OnceLock::new());
    let session = serve::start("127.0.0.1".parse().map_err(|_| "address")?, total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).map_err(|e| e.to_string())?;
    let args = plan::args_copying(&session.url, container, Encoder::Software, target, from, None, burn, copy)?;
    run_ffmpeg(sandbox::command("ffmpeg", &args)?, pid, session, plan::retimes(from, burn, copy))
}

/// Lines of ffmpeg's errors kept, the last ones, for when it stops early.
const SAID: usize = 8;

// ffmpeg started with its output cut into pieces as it comes. One that
// stops before its first picture is said: its exit status (the reason the
// window shows) and its last error lines (the app's log), never a player
// left waiting on nothing
fn run_ffmpeg(mut cmd: std::process::Command, pid: Arc<OnceLock<u32>>, session: serve::Session, retimed: bool) -> Result<(Shared, Stop), String> {
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = sandbox::spawn(cmd).map_err(|e| e.to_string())?;
    let _ = pid.set(child.id());
    let out = child.stdout.take().ok_or("no output")?;
    let err = child.stderr.take().ok_or("no errors")?;
    let said: Arc<Mutex<std::collections::VecDeque<String>>> = Arc::default();
    let s2 = said.clone();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
            let mut s = s2.lock().unwrap_or_else(|e| e.into_inner());
            if s.len() == SAID { s.pop_front(); }
            s.push_back(line.chars().take(300).collect());
        }
    });
    let child = Arc::new(Mutex::new(Some(child)));
    let pieces: Shared = Arc::default();
    let (p2, c2) = (pieces.clone(), child.clone());
    std::thread::spawn(move || {
        let mut s = if retimed { Segments::retimed(out) } else { Segments::new(out) };
        let mut made = 0usize;
        let end = loop {
            match s.next_piece().map(|p| p.map(|(Piece::Init(b) | Piece::Media(b))| b)) {
                Ok(Some(b)) => { made += 1; if !push(&p2, Ok(Some(b))) { return; } }
                end => break end,
            }
        };
        // its init alone or nothing: it stopped before its first picture,
        // said together with the end, so no reader takes it for the film's
        if made >= 2 || p2.0.lock().unwrap_or_else(|e| e.into_inner()).stopped { push(&p2, end.map(|_| None)); return; }
        let deadline = Instant::now() + Duration::from_secs(2);
        let status = loop {
            let st = c2.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|c| c.try_wait().ok().flatten());
            if st.is_some() || Instant::now() > deadline { break st; }
            std::thread::sleep(Duration::from_millis(20));
        };
        let why = format!("ffmpeg stopped before its first picture ({})", status.map_or("still running".to_string(), |s| s.to_string()));
        // its own words to the log only: they name the session's address
        std::thread::sleep(Duration::from_millis(50));
        let words: Vec<String> = said.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect();
        eprintln!("movies: {why}; ffmpeg said: {}", words.join(" | "));
        let (lock, cv) = &*p2;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.failed = Some(why);
        g.done = true;
        cv.notify_all();
    });
    Ok((pieces, Stop::Here { child, _serve: session }))
}

/// One frame of a file being imported, as a JPEG at the size posters are
/// drawn: a tenth of the way in and not past five minutes, by ffmpeg here,
/// contained as a conversion, reading the file by ranges (movies.md,
/// Metadata). None where this computer cannot, or when ffmpeg takes longer
/// than STILL_WAIT or makes more than STILL_MOST.
pub(crate) fn still_of(f: &crate::movies::LocalFile, container: &str, duration_ms: u64) -> Option<Vec<u8>> {
    use commonty_movies_core::probe::At;
    if !available() { return None; }
    let demux = plan::demuxer(container)?;
    let file = Arc::new(Mutex::new(f.try_clone()?));
    let total = f.size();
    let read: serve::Ranges = Arc::new(move |at, len| file.lock().unwrap_or_else(|e| e.into_inner()).read_at(at, len as usize).ok_or_else(|| "unreadable".to_string()));
    still_with("ffmpeg", true, demux, total, read, duration_ms, STILL_WAIT)
}

/// A Photos video's or HEIC's first picture, from its opening bytes (or
/// the whole file) held here, made by ffmpeg in its sandbox as a still is;
/// None where ffmpeg cannot (HEIC before ffmpeg 7.1).
pub(crate) fn frame_of(bytes: Vec<u8>, total: u64) -> Option<Vec<u8>> {
    if !available() { return None; }
    let held = Arc::new(bytes);
    let read: serve::Ranges = Arc::new(move |at, len| {
        let start = usize::try_from(at).map_err(|_| "past what is held".to_string())?;
        let end = start.saturating_add(len as usize).min(held.len());
        if start >= end { return Err("past what is held".into()); }
        Ok(held[start..end].to_vec())
    });
    still_with("ffmpeg", true, "mov", total, read, 0, STILL_WAIT)
}

/// A still's time at most, and its bytes at most.
pub(crate) const STILL_WAIT: Duration = Duration::from_secs(20);
pub(crate) const STILL_MOST: usize = 2 << 20;

// ffmpeg is stopped and waited for on every way out
struct Reaped(std::process::Child);
impl Drop for Reaped {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

// `contained`: in bubblewrap where the computer has it (tests run a stand-in
// from a folder bubblewrap hides, with the limits alone)
pub(crate) fn still_with(ffmpeg: &str, contained: bool, demux: &str, total: u64, read: serve::Ranges, duration_ms: u64, wait: Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    let at = (duration_ms / 10).min(300_000) as f64 / 1000.0;
    let pid = Arc::new(OnceLock::new());
    let session = serve::start([127, 0, 0, 1].into(), total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).ok()?;
    // never larger than the poster's size, whatever the file says
    let args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "http,tcp", "-f", demux, "-ss", &format!("{at:.3}"), "-i", &session.url,
        "-frames:v", "1", "-vf", "scale='min(780,iw)':'min(780,ih)':force_original_aspect_ratio=decrease", "-f", "image2", "-c:v", "mjpeg", "-q:v", "4", "pipe:1"]
        .map(String::from).to_vec();
    let mut cmd = if contained { sandbox::command(ffmpeg, &args).ok()? } else { sandbox::limited(ffmpeg, &args) };
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = sandbox::spawn(cmd).ok()?;
    let _ = pid.set(child.id());
    let out = child.stdout.take()?;
    let mut child = Reaped(child);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut got = Vec::new();
        let r = out.take(STILL_MOST as u64 + 1).read_to_end(&mut got);
        let _ = tx.send(r.map(|_| got));
    });
    // the reader ends when ffmpeg ends or is stopped (its pipe closes)
    let got = rx.recv_timeout(wait).ok()?.ok()?;
    if got.len() > STILL_MOST { return None; }
    let ok = child.0.try_wait().ok().flatten().map_or_else(|| {
        // its output is whole: give it a moment to end, then it is stopped
        std::thread::sleep(Duration::from_millis(200));
        child.0.try_wait().ok().flatten().is_some_and(|s| s.success())
    }, |s| s.success());
    drop(child);
    drop(session);
    (ok && got.len() > 3 && got[..3] == [0xFF, 0xD8, 0xFF]).then_some(got)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;
    // a conversion that will send `then` after `after` (a piece, a
    // failure, or nothing), with a stop that holds no process
    fn later(after: Duration, then: Option<Result<(), &'static str>>) -> (super::Shared, super::Stop) {
        let p: super::Shared = Arc::default();
        let p2 = p.clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            match then {
                Some(Ok(())) => { super::push(&p2, Ok(Some(vec![1]))); }
                Some(Err(e)) => { super::push(&p2, Err(std::io::Error::other(e))); }
                None => {}
            }
        });
        let read: commonty_movies_convert::serve::Ranges = Arc::new(|_, _| Ok(Vec::new()));
        let serve = commonty_movies_convert::serve::start([127, 0, 0, 1].into(), 1, "application/octet-stream", read, commonty_movies_convert::serve::Peer::FirstAddress).unwrap();
        (p, super::Stop::Here { child: Arc::default(), _serve: serve })
    }
    fn stopped(p: &super::Shared) -> bool { p.0.lock().unwrap().stopped }

    // a box that answers at once plays, and this device never starts
    #[test]
    fn a_quick_box_plays() {
        let b = later(Duration::from_millis(50), Some(Ok(())));
        let (_, _, on) = super::race(b, Some(|| -> Result<_, String> { panic!("this device asked") })).unwrap();
        assert_eq!(on, "box");
    }

    // a silent box: this device converts too, and whichever begins first
    // plays, at once, with the box stopped
    #[test]
    fn a_silent_box_is_raced_by_this_device() {
        let t = std::time::Instant::now();
        let b = later(Duration::from_secs(30), Some(Ok(())));
        let bp = b.0.clone();
        let (_, _, on) = super::race(b, Some(|| Ok(later(Duration::from_millis(100), Some(Ok(())))))).unwrap();
        assert_eq!(on, "here");
        assert!(t.elapsed() < super::BOX_HEDGE + Duration::from_millis(600), "{:?}", t.elapsed());
        assert!(stopped(&bp), "the box's conversion stopped");
    }

    // a box that refuses: the next is asked at once, not after BOX_FIRST
    #[test]
    fn a_refusing_box_is_passed_at_once() {
        let t = std::time::Instant::now();
        let b = later(Duration::from_millis(30), Some(Err("full")));
        let got = super::race(b, Some(|| -> Result<_, String> { panic!("this device asked") }));
        assert!(matches!(got, Err(ref e) if e == "full"), "{:?}", got.as_ref().err());
        assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    }

    // nothing here to race it: a silent box has BOX_FIRST, then the next
    #[test]
    fn a_silent_box_with_nothing_here_has_its_time() {
        let t = std::time::Instant::now();
        let b = later(Duration::from_secs(30), None);
        let got = super::race(b, None::<fn() -> Result<(super::Shared, super::Stop), String>>);
        assert!(got.is_err());
        assert!(t.elapsed() >= super::BOX_FIRST && t.elapsed() < super::BOX_FIRST + Duration::from_millis(500), "{:?}", t.elapsed());
    }

    // ffmpeg that never ends, or that pours out bytes: stopped, nothing kept
    #[cfg(unix)]
    #[test]
    fn a_still_is_given_up_when_ffmpeg_hangs_or_overproduces() {
        let dir = tempfile::tempdir().unwrap();
        let read: commonty_movies_convert::serve::Ranges = std::sync::Arc::new(|_, _| Ok(vec![0; 16]));
        for (name, script) in [("hang", "#!/bin/sh\nexec sleep 1000\n"), ("pour", "#!/bin/sh\nexec cat /dev/zero\n")] {
            let p = dir.path().join(name);
            std::fs::write(&p, script).unwrap();
            std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            let t = std::time::Instant::now();
            assert!(super::still_with(p.to_str().unwrap(), false, "matroska", 16, read.clone(), 60_000, std::time::Duration::from_secs(2)).is_none(), "{name}");
            assert!(t.elapsed() < std::time::Duration::from_secs(10), "{name} took {:?}", t.elapsed());
        }
    }

    // ffmpeg's output waits once it is far ahead of what the window asked
    // for, goes on when the window asks further, and ends when stopped
    #[test]
    fn a_conversion_runs_only_so_far_ahead() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let pieces: super::Shared = std::sync::Arc::default();
        let made = std::sync::Arc::new(AtomicUsize::new(0));
        let (p2, m2) = (pieces.clone(), made.clone());
        let producer = std::thread::spawn(move || {
            while super::push(&p2, Ok(Some(vec![0; 20 << 20]))) { m2.fetch_add(1, Ordering::SeqCst); }
        });
        let settle = || { std::thread::sleep(std::time::Duration::from_millis(300)); made.load(Ordering::SeqCst) };
        let first = settle();
        assert_eq!(first, settle(), "it stopped");
        assert!(first <= super::AHEAD_PIECES + 2, "{first} pieces made with none asked for");
        {
            let (lock, cv) = &*pieces;
            lock.lock().unwrap().next = 5;
            cv.notify_all();
        }
        assert!(settle() > first, "went on when asked further");
        {
            let (lock, cv) = &*pieces;
            lock.lock().unwrap().stopped = true;
            cv.notify_all();
        }
        producer.join().unwrap();
    }

    // ffmpeg that dies before its first picture: the piece asked for says
    // so, with its exit status, rather than leaving the player waiting
    #[cfg(unix)]
    #[test]
    fn a_conversion_that_dies_early_says_why() {
        let pid = std::sync::Arc::new(std::sync::OnceLock::new());
        let read: commonty_movies_convert::serve::Ranges = std::sync::Arc::new(|_, _| Err("unreadable".into()));
        let session = commonty_movies_convert::serve::start([127, 0, 0, 1].into(), 16, "application/octet-stream", read, commonty_movies_convert::serve::Peer::Process(pid.clone())).unwrap();
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", "echo 'cannot read the film' >&2; exit 3"]);
        // read from its pieces, not the app's table of sessions: a test
        // locking a device meanwhile empties that table, which ended this
        // conversion and read as "the end" (macOS CI, #332)
        let (pieces, _stop) = super::run_ffmpeg(cmd, pid, session, false).unwrap();
        let e = super::piece_of(&pieces, 0).unwrap_err();
        assert!(e.starts_with("ffmpeg stopped before its first picture") && e.contains('3'), "{e}");
    }

    #[test]
    fn a_removed_box_gets_no_order() {
        assert!(super::still_mine(7, Ok(vec![3, 7])).is_ok());
        assert!(super::still_mine(7, Ok(vec![3])).is_err(), "removed since it was chosen");
        assert!(super::still_mine(7, Err("offline".into())).is_err(), "not checked: not sent");
    }
}
