//! A still from a video by ffmpeg, contained as a conversion: a poster
//! for Movies' imports, a first picture for Photos' videos and HEICs
use crate::{sandbox, serve};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Whether this computer can convert: Linux (where the session checks the
/// sockets are ffmpeg's own), with ffmpeg on its path and something to
/// contain it (sandbox.rs); asked again each time while nothing can.
pub fn available() -> bool {
    have_ffmpeg() && sandbox::containment().is_some()
}

pub fn have_ffmpeg() -> bool {
    static A: OnceLock<bool> = OnceLock::new();
    *A.get_or_init(|| cfg!(target_os = "linux") && std::process::Command::new("ffmpeg").arg("-version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()))
}

/// A Photos video's or HEIC's first picture, from its opening bytes (or
/// the whole file) held here, made by ffmpeg in its sandbox as a still is;
/// None where ffmpeg cannot.
pub fn frame_of(bytes: Vec<u8>, total: u64) -> Option<Vec<u8>> {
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
pub const STILL_WAIT: Duration = Duration::from_secs(20);
pub const STILL_MOST: usize = 2 << 20;

// ffmpeg is stopped and waited for on every way out
struct Reaped(std::process::Child);
impl Drop for Reaped {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

// `contained`: in bubblewrap where the computer has it (tests run a stand-in
// from a folder bubblewrap hides, with the limits alone)
pub fn still_with(ffmpeg: &str, contained: bool, demux: &str, total: u64, read: serve::Ranges, duration_ms: u64, wait: Duration) -> Option<Vec<u8>> {
    taken(ffmpeg, contained, demux, total, read, (duration_ms / 10).min(300_000), wait)
}

/// The picture a video shows at `at_ms`; None where this computer cannot make one
pub fn still_at(demux: &str, total: u64, read: serve::Ranges, at_ms: u64) -> Option<Vec<u8>> {
    if !available() { return None; }
    taken("ffmpeg", true, demux, total, read, at_ms, STILL_WAIT)
}

fn taken(ffmpeg: &str, contained: bool, demux: &str, total: u64, read: serve::Ranges, at_ms: u64, wait: Duration) -> Option<Vec<u8>> {
    let at = at_ms as f64 / 1000.0;
    // never larger than the poster's size, whatever the file says
    let got = run(ffmpeg, contained, (total, read), &["-f", demux, "-ss", &format!("{at:.3}")],
        &["-frames:v", "1", "-vf", "scale='min(780,iw)':'min(780,ih)':force_original_aspect_ratio=decrease", "-f", "image2", "-c:v", "mjpeg", "-q:v", "4"], STILL_MOST, wait)?;
    (got.len() > 3 && got[..3] == [0xFF, 0xD8, 0xFF]).then_some(got)
}

/// The pictures of a plain HEVC stream one after another, in red, green and
/// blue of 16 bits, the low byte first: exactly `bytes` of them, or none.
/// `matrix`: how brightness and colour were made, by H.273's number, and
/// whether black and white are at the ends, where the file says so beside the
/// stream.
pub fn hevc(stream: Vec<u8>, matrix: Option<(u8, bool)>, bytes: usize, contained: bool, wait: Duration) -> Option<Vec<u8>> {
    let (total, held) = (stream.len() as u64, Arc::new(stream));
    let read: serve::Ranges = Arc::new(move |at, len| {
        let start = usize::try_from(at).ok().filter(|s| *s < held.len()).ok_or("past what is held")?;
        Ok(held[start..start.saturating_add(len as usize).min(held.len())].to_vec())
    });
    let said = matrix.map_or(String::new(), |(m, full)| {
        let name = match m { 1 => "bt709", 4 => "fcc", 5 | 6 => "bt601", 7 => "smpte240m", 9 => "bt2020", _ => "auto" };
        format!("in_color_matrix={name}:in_range={}:", if full { "full" } else { "limited" })
    });
    let scale = format!("scale={said}flags=bilinear+accurate_rnd+full_chroma_int+full_chroma_inp,format=rgb48le");
    run("ffmpeg", contained, (total, read), &["-f", "hevc"], &["-fps_mode", "passthrough", "-vf", &scale, "-f", "rawvideo"], bytes, wait).filter(|got| got.len() == bytes)
}

// what ffmpeg makes of an untrusted stream: `most` bytes, in `wait`
fn run(ffmpeg: &str, contained: bool, (total, read): (u64, serve::Ranges), before: &[&str], after: &[&str], most: usize, wait: Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    let pid = Arc::new(OnceLock::new());
    let session = serve::start([127, 0, 0, 1].into(), total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).ok()?;
    let args: Vec<String> = [&["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "http,tcp"][..], before, &["-i", &session.url], after, &["pipe:1"]]
        .concat().into_iter().map(String::from).collect();
    let mut cmd = if contained { sandbox::command(ffmpeg, &args).ok()? } else { sandbox::limited(ffmpeg, &args) };
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = sandbox::spawn(cmd).ok()?;
    let _ = pid.set(child.id());
    let out = child.stdout.take()?;
    let mut child = Reaped(child);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut got = Vec::new();
        let r = out.take(most as u64 + 1).read_to_end(&mut got);
        let _ = tx.send(r.map(|_| got));
    });
    // the reader ends when ffmpeg ends or is stopped (its pipe closes)
    let got = rx.recv_timeout(wait).ok()?.ok()?;
    if got.len() > most { return None; }
    let ok = child.0.try_wait().ok().flatten().map_or_else(|| {
        // its output is whole: give it a moment to end, then it is stopped
        std::thread::sleep(Duration::from_millis(200));
        child.0.try_wait().ok().flatten().is_some_and(|s| s.success())
    }, |s| s.success());
    drop(child);
    drop(session);
    ok.then_some(got)
}

