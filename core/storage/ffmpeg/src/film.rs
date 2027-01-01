//! A video made of pictures this app drew, with a piece of music under it:
//! a memory's (photos.md, Memories). ffmpeg runs contained, as it does over a
//! film, since the music is a file from anywhere: it reads that from its one
//! session and the pictures from its input, and writes into memory, so that
//! nothing of it is ever on a disk.
use crate::{sandbox, serve};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// The shape of a video: its pictures are RGB, a byte each, row by row.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub wide: u32,
    pub high: u32,
    pub fps: u32,
    /// how many pictures there will be
    pub pictures: u32,
}

/// The most a piece of music may have.
pub const MUSIC_MOST: usize = 200 << 20;
// once the last picture is given, and for music that ends nothing
const END_WAIT: Duration = Duration::from_secs(60);
// what a piece of music may be: nothing that names other files
const MUSIC: &str = "mp3,mov,flac,ogg,wav,aac,aiff,matroska";

struct Reaped(std::process::Child);
impl Drop for Reaped {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

fn args(s: Shape, music: Option<&str>) -> Vec<String> {
    let long = f64::from(s.pictures) / f64::from(s.fps);
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "pipe", "-f", "rawvideo", "-pix_fmt", "rgb24"].map(String::from).to_vec();
    a.extend(["-s".into(), format!("{}x{}", s.wide, s.high), "-r".into(), s.fps.to_string(), "-i".into(), "pipe:0".into()]);
    if let Some(url) = music {
        a.extend(["-protocol_whitelist", "http,tcp", "-format_whitelist", MUSIC, "-i", url, "-map", "0:v:0", "-map", "1:a:0"].map(String::from));
        // the music goes out with the last pictures, and is silence where it is shorter
        a.extend(["-af".into(), format!("apad,afade=t=out:st={:.3}:d=2", (long - 2.0).max(0.0)), "-c:a".into(), "aac".into(), "-b:a".into(), "160k".into(), "-ac".into(), "2".into()]);
    }
    // nothing of the music's own tags
    a.extend(["-map_metadata", "-1", "-map_chapters", "-1", "-c:v", "libx264", "-preset", "veryfast", "-crf", "21", "-pix_fmt", "yuv420p", "-threads", "4", "-t"].map(String::from));
    a.extend([format!("{long:.3}"), "-f".into(), "mp4".into(), "-fd".into(), "1".into(), "fd:".into()]);
    a
}

/// The video as an MP4's bytes. `picture(n)` draws the nth; an error of its
/// own ends it, and nothing is left.
#[cfg(target_os = "linux")]
pub fn film(s: Shape, music: Option<Vec<u8>>, mut picture: impl FnMut(u32) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    use std::os::fd::FromRawFd;
    if !crate::still::available() { return Err(NOT_HERE.into()); }
    let pid = Arc::new(OnceLock::new());
    let session = match music {
        None => None,
        Some(m) if m.len() > MUSIC_MOST => return Err("that music is too long for a video".into()),
        Some(m) => {
            let m = Arc::new(m);
            let total = m.len() as u64;
            let read: serve::Ranges = Arc::new(move |at, len| {
                let at = usize::try_from(at).unwrap_or(usize::MAX);
                m.get(at..at.saturating_add(len as usize).min(m.len())).filter(|b| !b.is_empty()).map(<[u8]>::to_vec).ok_or_else(|| "past its end".into())
            });
            Some(serve::start([127, 0, 0, 1].into(), total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).map_err(|e| e.to_string())?)
        }
    };
    // SAFETY: a name that ends in a zero; the descriptor is ours alone
    let mut out = unsafe {
        let fd = libc::memfd_create(c"video".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 { return Err(std::io::Error::last_os_error().to_string()); }
        std::fs::File::from_raw_fd(fd)
    };
    let mut cmd = sandbox::command("ffmpeg", &args(s, session.as_ref().map(|s| s.url.as_str())))?;
    cmd.stdin(std::process::Stdio::piped()).stdout(out.try_clone().map_err(|e| e.to_string())?).stderr(std::process::Stdio::null());
    let mut child = Reaped(sandbox::spawn(cmd).map_err(|e| e.to_string())?);
    let _ = pid.set(child.0.id());
    let mut to = child.0.stdin.take().ok_or("no way in")?;
    let size = s.wide as usize * s.high as usize * 3;
    for n in 0..s.pictures {
        let p = picture(n)?;
        if p.len() != size { return Err("a picture of another size".into()); }
        // it stopped reading: the music could not be read, or it failed
        if to.write_all(&p).is_err() { return Err(if session.is_some() { "that music could not be read" } else { "the video could not be made" }.into()); }
    }
    drop(to);
    let began = Instant::now();
    let ended = loop {
        if let Some(s) = child.0.try_wait().map_err(|e| e.to_string())? { break s; }
        if began.elapsed() > END_WAIT { return Err("the video could not be finished".into()); }
        std::thread::sleep(Duration::from_millis(20));
    };
    if !ended.success() { return Err(if session.is_some() { "that music could not be read" } else { "the video could not be made" }.into()); }
    let mut made = Vec::new();
    out.seek(SeekFrom::Start(0)).and_then(|_| out.read_to_end(&mut made)).map_err(|e| e.to_string())?;
    if made.get(4..8) != Some(b"ftyp") { return Err("the video could not be made".into()); }
    Ok(made)
}
#[cfg(not(target_os = "linux"))]
pub fn film(s: Shape, music: Option<Vec<u8>>, _: impl FnMut(u32) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let _ = (args(s, None), music);
    Err(NOT_HERE.into())
}
/// Said where no video can be made.
pub const NOT_HERE: &str = "a video can be made on a Linux computer that has ffmpeg";

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    // half a second of a tone, as a WAV
    fn tone() -> Vec<u8> {
        let pcm: Vec<u8> = (0..22_050u32).flat_map(|n| (((f64::from(n) * 0.06).sin() * 9000.0) as i16).to_le_bytes()).collect();
        let mut w = b"RIFF".to_vec();
        w.extend((36 + pcm.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        w.extend(44_100u32.to_le_bytes());
        w.extend(88_200u32.to_le_bytes());
        w.extend(b"\x02\0\x10\0data");
        w.extend((pcm.len() as u32).to_le_bytes());
        w.extend(pcm);
        w
    }
    const SMALL: Shape = Shape { wide: 64, high: 48, fps: 10, pictures: 30 };
    fn grey(n: u32) -> Result<Vec<u8>, String> { Ok(vec![(n * 8) as u8; 64 * 48 * 3]) }
    fn has(film: &[u8], what: &[u8]) -> bool { film.windows(what.len()).any(|w| w == what) }

    #[test]
    fn a_video_is_made_with_music_and_without() {
        if !crate::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
        let quiet = film(SMALL, None, grey).unwrap();
        assert!(has(&quiet, b"avc1") && !has(&quiet, b"mp4a"));
        let loud = film(SMALL, Some(tone()), grey).unwrap();
        assert!(has(&loud, b"avc1") && has(&loud, b"mp4a"));
    }

    // a playlist that names other files is no music, and an error while
    // drawing leaves no video
    #[test]
    fn music_that_names_other_files_is_refused_and_an_error_ends_it() {
        if !crate::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
        for bad in [&b"#EXTM3U\n#EXT-X-TARGETDURATION:9\n#EXTINF:9,\nhttp://127.0.0.1:1/a.ts\n#EXT-X-ENDLIST\n"[..], b"ffconcat version 1.0\nfile '/etc/passwd'\n", b"not music"] {
            assert!(film(SMALL, Some(bad.to_vec()), grey).is_err());
        }
        assert_eq!(film(SMALL, None, |n| if n < 5 { grey(n) } else { Err("gone".into()) }).unwrap_err(), "gone");
    }
}
