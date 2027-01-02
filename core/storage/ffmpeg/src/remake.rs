//! What a video made here (film.rs) from another needs of it: how large it is,
//! and its sound. ffmpeg runs contained, as there, and reads the other from its
//! one session; the made one is in memory and handed to it open.
#[cfg(target_os = "linux")]
use crate::{sandbox, serve::{self, Ranges}};
#[cfg(not(target_os = "linux"))]
use crate::serve::Ranges;

/// How wide and high its pictures are, upright; None where they do not read.
#[cfg(target_os = "linux")]
pub fn size(total: u64, read: Ranges) -> Option<(u32, u32)> {
    use std::io::Read;
    if !crate::still::available() { return None; }
    let pid = std::sync::Arc::new(std::sync::OnceLock::new());
    let session = serve::start([127, 0, 0, 1].into(), total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).ok()?;
    // (a PPM begins with its sides)
    let args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "http,tcp", "-f", "mov", "-i", &session.url, "-map", "0:v:0", "-frames:v", "1", "-c:v", "ppm", "-pix_fmt", "rgb24", "-f", "image2pipe", "pipe:1"].map(String::from).to_vec();
    let mut cmd = sandbox::command("ffmpeg", &args).ok()?;
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = sandbox::spawn(cmd).ok()?;
    let _ = pid.set(child.id());
    let out = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let mut b = Vec::new(); let _ = out.map(|o| o.take(32).read_to_end(&mut b)); let _ = tx.send(b); });
    let head = rx.recv_timeout(crate::still::STILL_WAIT);
    let _ = child.kill();
    let _ = child.wait();
    let head = head.ok()?;
    let mut words = head.split(|b| b.is_ascii_whitespace());
    if words.next() != Some(b"P6") { return None; }
    let mut side = || std::str::from_utf8(words.next()?).ok()?.parse::<u32>().ok().filter(|v| (1..=16_384).contains(v));
    Some((side()?, side()?))
}
#[cfg(not(target_os = "linux"))]
pub fn size(_: u64, _: Ranges) -> Option<(u32, u32)> { None }

/// `made` with its pictures as they are, and the first sound of the other
/// where it has one. `seconds` is how long `made` is: the sound goes no further.
#[cfg(target_os = "linux")]
pub fn sound(made: &[u8], seconds: f64, total: u64, read: Ranges) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::fd::FromRawFd;
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};
    const WAIT: Duration = Duration::from_secs(120);
    struct Reaped(std::process::Child);
    impl Drop for Reaped { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }

    if !crate::still::available() { return Err(crate::film::NOT_HERE.into()); }
    let memory = |name: &std::ffi::CStr| -> std::io::Result<std::fs::File> {
        // SAFETY: a name that ends in a zero; the descriptor is ours alone
        unsafe { let fd = libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC); if fd < 0 { Err(std::io::Error::last_os_error()) } else { Ok(std::fs::File::from_raw_fd(fd)) } }
    };
    let (mut from, mut out) = (memory(c"pictures").map_err(|e| e.to_string())?, memory(c"video").map_err(|e| e.to_string())?);
    from.write_all(made).and_then(|()| from.seek(SeekFrom::Start(0))).map_err(|e| e.to_string())?;
    let pid = Arc::new(OnceLock::new());
    let session = serve::start([127, 0, 0, 1].into(), total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).map_err(|e| e.to_string())?;
    let args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "fd", "-f", "mov", "-fd", "0", "-i", "fd:", "-protocol_whitelist", "http,tcp", "-f", "mov", "-i", &session.url,
        "-map", "0:v:0", "-map", "1:a:0?", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-ac", "2", "-map_metadata", "-1", "-map_chapters", "-1", "-t", &format!("{seconds:.3}"), "-f", "mp4", "-fd", "1", "fd:"].map(String::from).to_vec();
    let mut cmd = sandbox::command("ffmpeg", &args)?;
    cmd.stdin(from).stdout(out.try_clone().map_err(|e| e.to_string())?).stderr(std::process::Stdio::null());
    let mut child = Reaped(sandbox::spawn(cmd).map_err(|e| e.to_string())?);
    let _ = pid.set(child.0.id());
    let began = Instant::now();
    let ended = loop {
        if let Some(s) = child.0.try_wait().map_err(|e| e.to_string())? { break s; }
        if began.elapsed() > WAIT { return Err("the video could not be finished".into()); }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut whole = Vec::new();
    out.seek(SeekFrom::Start(0)).and_then(|_| out.read_to_end(&mut whole)).map_err(|e| e.to_string())?;
    if !ended.success() || whole.get(4..8) != Some(b"ftyp") { return Err("the video's sound could not be read".into()); }
    Ok(whole)
}
#[cfg(not(target_os = "linux"))]
pub fn sound(_: &[u8], _: f64, _: u64, _: Ranges) -> Result<Vec<u8>, String> { Err(crate::film::NOT_HERE.into()) }

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::film::{film, Shape};

    const SMALL: Shape = Shape { wide: 64, high: 48, fps: 10, pictures: 20 };
    fn has(film: &[u8], what: &[u8]) -> bool { film.windows(what.len()).any(|w| w == what) }
    fn held(bytes: Vec<u8>) -> (u64, Ranges) {
        (bytes.len() as u64, std::sync::Arc::new(move |at, len| { let at = at as usize; bytes.get(at..at.saturating_add(len as usize).min(bytes.len())).filter(|b| !b.is_empty()).map(<[u8]>::to_vec).ok_or_else(|| "past its end".into()) }))
    }
    // two seconds of a tone, as a WAV
    fn tone() -> Vec<u8> {
        let pcm: Vec<u8> = (0..44_100u32).flat_map(|n| (((f64::from(n) * 0.06).sin() * 9000.0) as i16).to_le_bytes()).collect();
        let n = |v: u32| v.to_le_bytes().to_vec();
        [b"RIFF".to_vec(), n(36 + pcm.len() as u32), b"WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec(), n(22_050), n(44_100), b"\x02\0\x10\0data".to_vec(), n(pcm.len() as u32), pcm].concat()
    }

    #[test]
    fn a_made_video_takes_the_sound_of_the_other_where_it_has_one() {
        if !crate::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
        let grey = |v: u8| move |_| Ok(vec![v; 64 * 48 * 3]);
        let (made, loud, quiet) = (film(SMALL, None, grey(40)).unwrap(), film(SMALL, Some(tone()), grey(200)).unwrap(), film(SMALL, None, grey(200)).unwrap());
        let sounded = |from: Vec<u8>| { let (total, read) = held(from); sound(&made, 2.0, total, read) };
        let (a, b) = (sounded(loud).unwrap(), sounded(quiet).unwrap());
        assert!(has(&a, b"mp4a") && !has(&b, b"mp4a"));
        let wide = held(a.clone());
        assert!(size(wide.0, wide.1) == Some((64, 48)) && { let (n, r) = held(b"not a video".to_vec()); size(n, r) }.is_none());
        // and the pictures are its own
        for v in [a, b] {
            let (total, read) = held(v);
            let mut c = crate::clip::Clip::once(total, read, crate::clip::Want { wide: 64, high: 48, fps: 10, pictures: 40 }).unwrap();
            let all: Vec<u8> = std::iter::from_fn(|| c.picture()).map(|p| p[3000]).collect();
            assert!(all.len() == 20 && all.iter().all(|v| v.abs_diff(40) < 6), "{all:?}");
        }
        assert!(sounded(b"ffconcat version 1.0\nfile '/etc/passwd'\n".to_vec()).is_err());
    }
}
