//! The small pictures shown over the player's bar (docs/design/movies.md,
//! Pictures on the bar): ffmpeg over a film's key pictures alone, contained as
//! a conversion, each picture handed over as it comes.
use crate::{sandbox, serve};
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Seconds of film from one picture to the next: up to 1080p in one pass over
/// every key picture; past it, where each takes six times as long to decode, by
/// a jump to each one shown, and fewer of them (0.5 s a jump, 2026-12-29)
pub const EVERY: u32 = 10;
pub const EVERY_BIG: u32 = 30;
/// Whether a film of this size is read by jumps
pub fn big(wide: u32, high: u32) -> bool { u64::from(wide) * u64::from(high) > 1920 * 1200 }
/// A film's pictures together, at most (and one of them, below)
pub const MOST: usize = 10_000_000;
const ONE: usize = 256 << 10;
/// Nothing from ffmpeg for this long: it is stopped
const SILENT: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(200);

/// How a pass ended
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// the film's last picture was read
    Whole,
    /// `go_on` said no: the rest can be made later
    Stopped,
    /// ffmpeg cannot read it, or not to its end
    Failed,
}

// ffmpeg is stopped and waited for on every way out
struct Reaped(Child);
impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A film to read: ffmpeg's name for its container, its length in bytes, its
/// ranges, its length in time, whether it is `big`, and from which picture on.
pub struct Film<'a> {
    pub demux: &'a str,
    pub total: u64,
    pub read: serve::Ranges,
    pub duration_ms: u64,
    pub big: bool,
    pub from: u32,
}

/// Picture `n` is the last key picture at or before `n` times EVERY (EVERY_BIG)
/// seconds. `go_on` is asked five times a second; `got` takes each JPEG in order.
pub fn pictures(film: Film, go_on: &dyn Fn() -> bool, got: &mut dyn FnMut(Vec<u8>)) -> End {
    if !film.big {
        return run(&film, film.from * EVERY, &["-skip_frame", "nokey"], &[], &format!("fps=1/{EVERY}:round=up:start_time=0,"), go_on, got);
    }
    for n in film.from.. {
        let at = n.saturating_mul(EVERY_BIG);
        if n > 0 && u64::from(at) * 1000 >= film.duration_ms { break; }
        let mut one = false;
        // (setpts: one that is from before the place jumped to is left out else)
        match run(&film, at, &["-skip_frame", "nokey", "-noaccurate_seek"], &["-frames:v", "1"], "setpts=0,", go_on, &mut |j| { one = true; got(j); }) {
            End::Whole if one => {}
            // no key picture there: past the last one
            end => return end,
        }
    }
    End::Whole
}

fn run(film: &Film, from: u32, decode: &[&str], only: &[&str], first: &str, go_on: &dyn Fn() -> bool, got: &mut dyn FnMut(Vec<u8>)) -> End {
    let pid = Arc::new(OnceLock::new());
    let Ok(session) = serve::start([127, 0, 0, 1].into(), film.total, "application/octet-stream", film.read.clone(), serve::Peer::Process(pid.clone())) else { return End::Failed };
    let from = from.to_string();
    let filter = format!("{first}scale=w=160:h='min(284,max(2,trunc(80/dar)*2))',setsar=1");
    let args: Vec<String> = [&["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "http,tcp", "-threads", "1"][..], decode, &["-f", film.demux, "-ss", &from, "-i", &session.url,
        "-map", "0:v:0", "-an", "-sn", "-dn", "-filter_threads", "1", "-vf", &filter], only, &["-threads", "1", "-f", "image2pipe", "-c:v", "mjpeg", "-q:v", "6", "pipe:1"]].concat().into_iter().map(String::from).collect();
    let Ok(mut cmd) = sandbox::command("ffmpeg", &args) else { return End::Failed };
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let Ok(mut child) = sandbox::spawn(cmd) else { return End::Failed };
    let _ = pid.set(child.id());
    let out = child.stdout.take();
    let child = Reaped(child);
    let Some(mut out) = out else { return End::Failed };
    let (tx, rx) = std::sync::mpsc::sync_channel::<Option<Vec<u8>>>(4);
    std::thread::scope(move |s| {
        s.spawn(move || {
            let mut cut = Cut::default();
            let mut buf = [0u8; 16 << 10];
            loop {
                match out.read(&mut buf) {
                    Ok(0) | Err(_) => { let _ = tx.send(None); return; }
                    Ok(n) => for b in &buf[..n] {
                        match cut.byte(*b) {
                            Ok(Some(j)) => if tx.send(Some(j)).is_err() { return; },
                            Ok(None) => {}
                            Err(()) => return,
                        }
                    },
                }
            }
        });
        // both go as this ends, and the reader with them: ffmpeg's pipe closes
        let (mut child, rx) = (child, rx);
        let mut silent = Duration::ZERO;
        loop {
            if !go_on() { return End::Stopped; }
            match rx.recv_timeout(LOOK) {
                Ok(Some(j)) => { silent = Duration::ZERO; got(j); }
                // all of its output is here: how it ended says whether that is the film
                Ok(None) => return if child.0.wait().is_ok_and(|s| s.success()) { End::Whole } else { End::Failed },
                Err(RecvTimeoutError::Timeout) => { silent += LOOK; if silent >= SILENT { return End::Failed; } }
                Err(RecvTimeoutError::Disconnected) => return End::Failed,
            }
        }
    })
}

// ffmpeg's JPEGs one after another, cut where each ends (inside a picture's
// data FF is always followed by 0 or a restart mark, so FF D9 is an end)
#[derive(Default)]
struct Cut(Vec<u8>);
impl Cut {
    fn byte(&mut self, b: u8) -> Result<Option<Vec<u8>>, ()> {
        self.0.push(b);
        if self.0.len() == 2 && self.0 != [0xFF, 0xD8] || self.0.len() > ONE { return Err(()); }
        Ok((self.0.len() > 3 && self.0.ends_with(&[0xFF, 0xD9])).then(|| std::mem::take(&mut self.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_cut_where_each_ends() {
        let mut c = Cut::default();
        let all: Vec<u8> = [&[0xFF, 0xD8, 1, 0xFF, 0, 0xFF, 0xD9][..], &[0xFF, 0xD8, 2, 0xFF, 0xD9]].concat();
        let got: Vec<_> = all.iter().filter_map(|b| c.byte(*b).unwrap()).collect();
        assert_eq!(got, [vec![0xFF, 0xD8, 1, 0xFF, 0, 0xFF, 0xD9], vec![0xFF, 0xD8, 2, 0xFF, 0xD9]]);
        // what is no picture ends it, and one without an end does not grow for good
        assert!(c.byte(7).is_ok() && c.byte(7).is_err());
        let mut c = Cut(vec![0xFF, 0xD8]);
        assert!((0..ONE).any(|_| c.byte(1).is_err()));
    }
}
