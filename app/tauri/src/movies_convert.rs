//! Converting on this computer (movies.md, Playing): when the window cannot
//! play a file and no permitted box is free, ffmpeg here, contained
//! (sandbox.rs), reads it by ranges from a session on 127.0.0.1 that
//! answers only ffmpeg's own sockets (the file decrypted in memory, part by
//! part, never written out), converts it to H.264 and AAC in fragmented MP4, and
//! the window reads the pieces from the `photo:` scheme
//! ("/<token>/mc/<session>/<n>") and appends them as it does a direct file's.
use crate::device::Device;
use commonty_movies_convert::plan::{self, Encoder, Target};
use commonty_movies_convert::segments::{Piece, Segments};
use commonty_movies_convert::{sandbox, serve};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use tauri::Manager;

/// Pieces kept behind the newest one asked for (about two minutes).
const BEHIND: usize = 60;
/// Sessions at once on this device: a new one ends the oldest.
const MOST: usize = 2;

#[derive(Default)]
struct Pieces { got: BTreeMap<usize, Arc<Vec<u8>>>, next: usize, done: bool, failed: Option<String> }

struct Running {
    pieces: Arc<(Mutex<Pieces>, Condvar)>,
    child: Arc<Mutex<Option<std::process::Child>>>,
    _serve: serve::Session,
    order: u64,
}
impl Drop for Running {
    fn drop(&mut self) {
        if let Ok(mut c) = self.child.lock() { if let Some(c) = c.as_mut() { let _ = c.kill(); let _ = c.wait(); } }
    }
}

fn sessions() -> &'static Mutex<HashMap<String, Running>> {
    static S: OnceLock<Mutex<HashMap<String, Running>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Every conversion ends (the device locked).
pub(crate) fn forget() { sessions().lock().unwrap_or_else(|e| e.into_inner()).clear(); }

/// Whether this computer can convert: Linux (where the session checks the
/// sockets are ffmpeg's own), with ffmpeg on its path.
pub(crate) fn available() -> bool {
    static A: OnceLock<bool> = OnceLock::new();
    *A.get_or_init(|| cfg!(target_os = "linux") && std::process::Command::new("ffmpeg").arg("-version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()))
}

impl Device {
    /// Start converting `video` from `from` seconds: the session's id and
    /// what the window's MediaSource takes.
    pub(crate) fn movie_convert(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
        self.movies_unlocked()?;
        if !available() { return Err("this device cannot convert videos (no ffmpeg)".into()); }
        let video = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).ok_or("say which video")?.to_string();
        let from = action["from"].as_f64().unwrap_or(0.0).max(0.0);
        let (total, container) = self.movie_file(&video)?;
        let handle = app.clone();
        let v2 = video.clone();
        let read: serve::Ranges = Arc::new(move |at, len| handle.state::<Device>().movie_range(&v2, at, len));
        let pid = Arc::new(OnceLock::new());
        let session = serve::start("127.0.0.1".parse().map_err(|_| "address")?, total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).map_err(|e| e.to_string())?;
        let args = plan::args(&session.url, &container, Encoder::Software, Target::for_link(action["kbps"].as_u64().map_or(12_000, |k| k as u32)), from, None, None)?;
        let mut child = sandbox::command("ffmpeg", &args).stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let _ = pid.set(child.id());
        let out = child.stdout.take().ok_or("no output")?;
        let pieces: Arc<(Mutex<Pieces>, Condvar)> = Arc::default();
        let p2 = pieces.clone();
        std::thread::spawn(move || {
            let mut s = Segments::new(out);
            loop {
                let next = s.next_piece();
                let (lock, cv) = &*p2;
                let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                match next {
                    Ok(Some(Piece::Init(b) | Piece::Media(b))) => { let n = g.got.keys().next_back().map_or(0, |k| k + 1); g.got.insert(n, Arc::new(b)); }
                    Ok(None) => { g.done = true; cv.notify_all(); return; }
                    Err(e) => { g.failed = Some(e.to_string()); g.done = true; cv.notify_all(); return; }
                }
                // what is long played leaves memory
                let keep_from = g.next.saturating_sub(BEHIND);
                g.got.retain(|k, _| *k == 0 || *k >= keep_from);
                cv.notify_all();
            }
        });
        let id = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
        let mut all = sessions().lock().unwrap_or_else(|e| e.into_inner());
        let order = all.values().map(|r| r.order).max().unwrap_or(0) + 1;
        while all.len() >= MOST {
            let oldest = all.iter().min_by_key(|(_, r)| r.order).map(|(k, _)| k.clone());
            if let Some(k) = oldest { all.remove(&k); }
        }
        all.insert(id.clone(), Running { pieces, child: Arc::new(Mutex::new(Some(child))), _serve: session, order });
        Ok(json!({ "session": id, "mime": plan::MIME, "from": from }))
    }

    pub(crate) fn movie_convert_stop(&self, action: &Value) {
        if let Some(s) = action["session"].as_str() { sessions().lock().unwrap_or_else(|e| e.into_inner()).remove(s); }
    }

    /// Piece `n` of a session ("/<token>/mc/<session>/<n>"), waited for up
    /// to 20 seconds while ffmpeg makes it; none past the end.
    pub(crate) fn movie_piece(&self, path: &str) -> Result<Vec<u8>, String> {
        self.movies_unlocked()?;
        let mut parts = path.trim_start_matches('/').split('/');
        let (token, kind, session, n) = (parts.next(), parts.next(), parts.next().unwrap_or_default(), parts.next().and_then(|n| n.parse::<usize>().ok()).ok_or("no such piece")?);
        if kind != Some("mc") || token != Some(self.movies_token()?.as_str()) { return Err("no such piece".into()); }
        let pieces = sessions().lock().unwrap_or_else(|e| e.into_inner()).get(session).map(|r| r.pieces.clone()).ok_or("no such session")?;
        let (lock, cv) = &*pieces;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.next = g.next.max(n);
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(b) = g.got.get(&n) { return Ok(b.to_vec()); }
            if g.done { return Err(g.failed.clone().unwrap_or_else(|| "the end".into())); }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() { return Err("still converting".into()); }
            g = cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}
