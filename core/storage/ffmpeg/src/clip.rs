//! A video's pictures, one after another, for one made of it (film.rs). ffmpeg
//! runs contained, as for a still: it reads the file from its one session,
//! and gives pictures of the size asked for, whatever the file says.
use crate::{sandbox, serve};
use std::io::Read;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

// how long one picture may take, the first too
const WAIT: Duration = Duration::from_secs(30);

/// Pictures of `wide` by `high` in RGB, `fps` a second, upright; the video
/// fills them, cut evenly where it has another shape, and begins again at its end.
pub struct Clip { out: std::process::ChildStdout, size: usize, child: std::process::Child, _session: serve::Session }
impl Drop for Clip {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

#[derive(Clone, Copy, Debug)]
pub struct Want { pub wide: u32, pub high: u32, pub fps: u32, pub pictures: u32 }

impl Clip {
    pub fn open(total: u64, read: serve::Ranges, w: Want) -> Result<Clip, String> { Clip::times(total, read, w, "-1") }
    /// The same, and it gives no more at its end.
    pub fn once(total: u64, read: serve::Ranges, w: Want) -> Result<Clip, String> { Clip::times(total, read, w, "0") }
    fn times(total: u64, read: serve::Ranges, w: Want, again: &str) -> Result<Clip, String> {
        if !crate::still::available() { return Err(crate::film::NOT_HERE.into()); }
        if w.wide == 0 || w.high == 0 || w.wide > 4096 || w.high > 4096 || w.fps == 0 { return Err("no such size".into()); }
        let pid = Arc::new(OnceLock::new());
        let session = serve::start([127, 0, 0, 1].into(), total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).map_err(|e| e.to_string())?;
        let (wide, high) = (w.wide, w.high);
        let args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "http,tcp", "-stream_loop", again, "-f", "mov", "-i", &session.url, "-map", "0:v:0", "-an",
            "-vf", &format!("fps={},scale={wide}:{high}:force_original_aspect_ratio=increase,crop={wide}:{high}", w.fps), "-frames:v", &w.pictures.to_string(), "-threads", "2", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"].map(String::from).to_vec();
        let mut cmd = sandbox::command("ffmpeg", &args)?;
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        let mut child = sandbox::spawn(cmd).map_err(|e| e.to_string())?;
        let _ = pid.set(child.id());
        let Some(out) = child.stdout.take() else { let _ = child.kill(); let _ = child.wait(); return Err("no way out".into()) };
        Ok(Clip { out, size: wide as usize * high as usize * 3, child, _session: session })
    }

    /// The next; None once it gives no more, or not in time.
    pub fn picture(&mut self) -> Option<Vec<u8>> {
        let (mut p, mut at, until) = (vec![0u8; self.size], 0, Instant::now() + WAIT);
        while at < p.len() {
            if !ready(&self.out, until.saturating_duration_since(Instant::now())) { return None; }
            match self.out.read(&mut p[at..]) { Ok(0) | Err(_) => return None, Ok(n) => at += n }
        }
        Some(p)
    }
}

// whether it has something to read, or has ended, within this time
#[cfg(unix)]
fn ready(out: &std::process::ChildStdout, within: Duration) -> bool {
    use std::os::fd::AsRawFd;
    let mut f = libc::pollfd { fd: out.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one pollfd, ours for the whole call
    unsafe { libc::poll(&mut f, 1, within.as_millis().min(60_000) as libc::c_int) > 0 }
}
// (no ffmpeg runs contained there: `open` has refused already)
#[cfg(not(unix))]
fn ready(_: &std::process::ChildStdout, _: Duration) -> bool { false }

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::film::{film, Shape};

    fn held(bytes: Vec<u8>) -> (u64, serve::Ranges) {
        let b = Arc::new(bytes);
        (b.len() as u64, Arc::new(move |at, len| { let at = at as usize; b.get(at..at.saturating_add(len as usize).min(b.len())).filter(|b| !b.is_empty()).map(<[u8]>::to_vec).ok_or_else(|| "past its end".into()) }))
    }

    #[test]
    fn a_video_gives_its_pictures_and_begins_again() {
        if !crate::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
        // a second that grows lighter, seen for two and a half
        let made = film(Shape { wide: 64, high: 48, fps: 10, pictures: 10 }, None, |n| Ok(vec![(20 + n * 20) as u8; 64 * 48 * 3])).unwrap();
        let (total, read) = held(made);
        let mut c = Clip::open(total, read, Want { wide: 30, high: 30, fps: 10, pictures: 25 }).unwrap();
        let light: Vec<u8> = std::iter::from_fn(|| c.picture()).map(|p| { assert_eq!(p.len(), 2700); p[1350] }).collect();
        assert_eq!(light.len(), 25);
        assert!(light[8] > light[1] + 100 && light[11] < light[8] - 60 && light[21] < light[18] - 60, "{light:?}");
    }

    #[test]
    fn one_seen_once_ends() {
        if !crate::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
        let (total, read) = held(film(Shape { wide: 64, high: 48, fps: 10, pictures: 10 }, None, |_| Ok(vec![90; 64 * 48 * 3])).unwrap());
        let mut c = Clip::once(total, read, Want { wide: 30, high: 30, fps: 10, pictures: 25 }).unwrap();
        assert_eq!(std::iter::from_fn(|| c.picture()).count(), 10);
    }

    #[test]
    fn what_is_no_video_or_names_other_files_gives_none() {
        if !crate::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
        for bad in [&b"#EXTM3U\n#EXTINF:9,\nhttp://127.0.0.1:1/a.ts\n"[..], b"ffconcat version 1.0\nfile '/etc/passwd'\n"] {
            let (total, read) = held(bad.to_vec());
            assert!(Clip::open(total, read, Want { wide: 16, high: 16, fps: 10, pictures: 5 }).unwrap().picture().is_none());
        }
    }
}
