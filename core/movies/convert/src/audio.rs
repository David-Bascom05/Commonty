//! A recording's or a film's sound as 16 kHz mono samples, for Dictation's
//! transcripts and subtitles (docs/design/dictation.md, Recordings in
//! Files): ffmpeg decodes in the same containment a conversion runs in,
//! reading the file over a local session as a conversion does, and the
//! samples come back in memory by its pipe. No file is written anywhere.
use crate::{sandbox, serve};
use std::io::Read;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// 16 kHz, 32-bit float samples: four bytes a sample.
pub const RATE: usize = 16_000;
/// The most sound decoded for one file: ten hours.
pub const MOST_SECONDS: usize = 10 * 3600;

/// ffmpeg's demuxer for a file's extension, from real media demuxers only.
pub fn demuxer(extension: &str) -> Option<&'static str> {
    Some(match extension.to_ascii_lowercase().as_str() {
        "mp3" => "mp3",
        "m4a" | "mp4" | "m4v" | "mov" | "3gp" => "mov",
        "wav" => "wav",
        "flac" => "flac",
        "ogg" | "opus" => "ogg",
        "aac" => "aac",
        "amr" => "amr",
        "wma" | "wmv" => "asf",
        "mkv" | "webm" => "matroska",
        "avi" => "avi",
        "ts" | "m2ts" => "mpegts",
        "mpg" | "mpeg" => "mpeg",
        "flv" => "flv",
        _ => return None,
    })
}

struct Reaped(std::process::Child);
impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The file's sound, decoded in ffmpeg's containment (`contained`: in
/// bubblewrap where the computer has it; tests run with the limits alone).
/// None when ffmpeg cannot, the file has no sound, it is longer than
/// `MOST_SECONDS`, or `wait` passes.
pub fn pcm_with(ffmpeg: &str, contained: bool, demux: &str, total: u64, read: serve::Ranges, wait: Duration) -> Option<Vec<f32>> {
    let pid = Arc::new(OnceLock::new());
    let session = serve::start([127, 0, 0, 1].into(), total, "application/octet-stream", read, serve::Peer::Process(pid.clone())).ok()?;
    let args: Vec<String> = [
        "-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "http,tcp", "-f", demux, "-i", &session.url, "-vn", "-sn", "-dn", "-ac", "1", "-ar", "16000", "-f", "f32le", "pipe:1",
    ]
    .map(String::from)
    .to_vec();
    let mut cmd = if contained { sandbox::command(ffmpeg, &args).ok()? } else { sandbox::limited(ffmpeg, &args) };
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = sandbox::spawn(cmd).ok()?;
    let _ = pid.set(child.id());
    let out = child.stdout.take()?;
    let mut child = Reaped(child);
    let (tx, rx) = std::sync::mpsc::channel();
    let most = MOST_SECONDS * RATE * 4;
    std::thread::spawn(move || {
        let mut got = Vec::new();
        let r = out.take(most as u64 + 1).read_to_end(&mut got);
        let _ = tx.send(r.map(|_| got));
    });
    let got = rx.recv_timeout(wait).ok()?.ok()?;
    if got.len() > most {
        return None;
    }
    let ok = child.0.try_wait().ok().flatten().map_or_else(
        || {
            std::thread::sleep(Duration::from_millis(200));
            child.0.try_wait().ok().flatten().is_some_and(|s| s.success())
        },
        |s| s.success(),
    );
    drop(child);
    drop(session);
    if !ok || got.len() < 4 {
        return None;
    }
    Some(got.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

/// A file's sound, contained, for a file of this extension; None where
/// nothing here can decode it safely.
pub fn pcm_of(extension: &str, total: u64, read: serve::Ranges, wait: Duration) -> Option<Vec<f32>> {
    if !crate::still::available() {
        return None;
    }
    pcm_with("ffmpeg", true, demuxer(extension)?, total, read, wait)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(bytes: Vec<u8>) -> (u64, serve::Ranges) {
        let total = bytes.len() as u64;
        let held = Arc::new(bytes);
        let read: serve::Ranges = Arc::new(move |at, len| {
            let start = usize::try_from(at).map_err(|_| "past".to_string())?;
            let end = start.saturating_add(len as usize).min(held.len());
            if start >= end { return Err("past what is held".into()); }
            Ok(held[start..end].to_vec())
        });
        (total, read)
    }

    // a WAV of a 440 Hz tone, 2 s, 48 kHz stereo 16-bit
    fn tone() -> Vec<u8> {
        let (rate, secs, ch) = (48_000u32, 2u32, 2u16);
        let n = rate * secs;
        let mut data = Vec::new();
        for i in 0..n {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16;
            for _ in 0..ch { data.extend(s.to_le_bytes()); }
        }
        let mut w = Vec::new();
        w.extend(b"RIFF"); w.extend((36 + data.len() as u32).to_le_bytes()); w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes()); w.extend(1u16.to_le_bytes()); w.extend(ch.to_le_bytes());
        w.extend(rate.to_le_bytes()); w.extend((rate * 4).to_le_bytes()); w.extend(4u16.to_le_bytes()); w.extend(16u16.to_le_bytes());
        w.extend(b"data"); w.extend((data.len() as u32).to_le_bytes()); w.extend(data);
        w
    }

    #[test]
    fn extensions_name_real_demuxers_only() {
        assert_eq!(demuxer("M4A"), Some("mov"));
        assert_eq!(demuxer("mkv"), Some("matroska"));
        assert_eq!(demuxer("txt"), None);
        assert_eq!(demuxer("concat"), None);
        assert_eq!(demuxer("../x"), None);
    }

    #[test]
    fn a_stereo_wav_comes_back_as_sixteen_khz_mono() {
        assert!(crate::still::have_ffmpeg(), "ffmpeg is on the path in the tests");
        let (total, read) = held(tone());
        let pcm = pcm_with("ffmpeg", false, "wav", total, read, Duration::from_secs(30)).expect("decoded");
        // two seconds at 16 kHz, give or take the resampler's edge
        assert!((31_000..=33_000).contains(&pcm.len()), "{}", pcm.len());
        let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.2 && peak <= 1.0, "{peak}");
    }

    #[test]
    fn a_file_that_is_not_sound_is_refused() {
        assert!(crate::still::have_ffmpeg(), "ffmpeg is on the path in the tests");
        let (total, read) = held(b"this is not a media file at all".to_vec());
        assert!(pcm_with("ffmpeg", false, "wav", total, read, Duration::from_secs(30)).is_none());
    }
}
