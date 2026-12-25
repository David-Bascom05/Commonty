//! The small copy made at import (music.md, Quality): Ogg Opus, about
//! 128 kbit/s VBR (half for mono), 48 kHz, with the right pre-skip and
//! granule positions and the tags copied as OpusTags. It streams: memory
//! stays the same whatever the length of the original.
use crate::decode::{Decoder, OPUS_RATE};
use crate::ogg::Writer;
use crate::resample::{self, Resampler};
use crate::source::RangeSource;
use crate::Error;
use commonty_music_core::entry::{Track, SMALL_RATE};
use commonty_music_core::tags::Tags;
use std::io::Write;
use std::sync::Arc;

/// 20 ms frames.
const FRAME: usize = 960;
/// The same serial in every copy, so one original makes the same bytes.
const SERIAL: u32 = 0x436f_6d6d;
const VENDOR: &str = "commonty-music-play";

/// What was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Small {
    pub bytes: u64,
    /// the audio's length at 48 kHz
    pub frames: u64,
    pub channels: u8,
}

/// Make the small copy of `track` from its original's bytes, writing the
/// Ogg Opus file to `out`. Refused for a lossy original at or under
/// `entry::SMALL_ENOUGH` (`Track::wants_small`).
pub fn encode_small(track: &Track, src: Arc<dyn RangeSource>, out: &mut dyn Write) -> Result<Small, Error> {
    if !track.wants_small() {
        return Err(Error::NotWanted);
    }
    let mut dec = Decoder::open(src, track.delay, track.padding, None)?;
    let ch = if dec.channels() == 1 { 1 } else { 2 };
    let mut enc = opus::Encoder::new(OPUS_RATE, if ch == 1 { opus::Channels::Mono } else { opus::Channels::Stereo }, opus::Application::Audio)
        .map_err(|e| Error::Encode(e.to_string()))?;
    let rate = SMALL_RATE as i32 * 1000 / if ch == 1 { 2 } else { 1 };
    let e = |e: opus::Error| Error::Encode(e.to_string());
    enc.set_bitrate(opus::Bitrate::Bits(rate)).map_err(e)?;
    enc.set_vbr(true).map_err(e)?;
    let pre_skip = enc.get_lookahead().map_err(e)?.max(0) as u64;

    let mut w = Writer::new(out, SERIAL);
    w.packet(&opus_head(ch as u8, pre_skip as u16, dec.rate()), 0)?;
    w.flush()?;
    w.packet(&opus_tags(&track.tags()), 0)?;
    w.flush()?;

    let src_rate = dec.rate();
    let mut rs = Resampler::needed(src_rate, OPUS_RATE).then(|| Resampler::new(src_rate, OPUS_RATE, ch));
    let (mut raw, mut mapped, mut pcm) = (Vec::new(), Vec::new(), Vec::new());
    let mut packet = vec![0u8; 4000];
    // samples given to the encoder, and of them how many were the input
    let (mut fed, mut input) = (0u64, 0u64);
    let mut more = true;
    while more {
        raw.clear();
        more = dec.read(&mut raw)?;
        mapped.clear();
        resample::channels(&raw, dec.channels(), ch, &mut mapped);
        match &mut rs {
            Some(r) => {
                r.process(&mapped, &mut pcm);
                if !more {
                    r.flush(&mut pcm);
                }
            }
            None => pcm.append(&mut mapped),
        }
        if !more {
            input += (pcm.len() / ch) as u64;
            // the encoder's lookahead holds the last samples back: zeros
            // push them out, and the last granule cuts them off again
            let total = input + pre_skip;
            let frames = total.div_ceil(FRAME as u64);
            let pad = (frames * FRAME as u64 - (fed + (pcm.len() / ch) as u64)) as usize;
            pcm.extend(std::iter::repeat_n(0.0, pad * ch));
        }
        let mut done = 0;
        while pcm.len() - done >= FRAME * ch {
            let frame = &pcm[done..done + FRAME * ch];
            let n = enc.encode_float(frame, &mut packet).map_err(e)?;
            done += FRAME * ch;
            fed += FRAME as u64;
            let last = !more && pcm.len() - done < FRAME * ch;
            let granule = if last { input + pre_skip } else { fed };
            w.packet(&packet[..n], granule as i64)?;
            w.maybe_flush()?;
        }
        if more {
            input += (done / ch) as u64;
        }
        pcm.drain(..done);
    }
    let (_, bytes) = w.finish()?;
    Ok(Small { bytes, frames: input, channels: ch as u8 })
}

fn opus_head(channels: u8, pre_skip: u16, input_rate: u32) -> Vec<u8> {
    let mut h = b"OpusHead".to_vec();
    h.push(1);
    h.push(channels);
    h.extend_from_slice(&pre_skip.to_le_bytes());
    h.extend_from_slice(&input_rate.to_le_bytes());
    h.extend_from_slice(&0i16.to_le_bytes());
    h.push(0);
    h
}

/// The tags shown, as Vorbis comments by the names the taggers write.
fn opus_tags(t: &Tags) -> Vec<u8> {
    let mut c: Vec<String> = Vec::new();
    let mut one = |k: &str, v: &Option<String>| {
        if let Some(v) = v {
            c.push(format!("{k}={v}"));
        }
    };
    one("TITLE", &t.title);
    one("ALBUM", &t.album);
    one("ISRC", &t.isrc);
    one("MUSICBRAINZ_TRACKID", &t.mb_recording);
    one("MUSICBRAINZ_ALBUMID", &t.mb_release);
    one("MUSICBRAINZ_RELEASEGROUPID", &t.mb_release_group);
    one("MUSICBRAINZ_ALBUMARTISTID", &t.mb_album_artist);
    let mut many = |k: &str, v: &[String]| c.extend(v.iter().map(|v| format!("{k}={v}")));
    many("ARTIST", &t.artists);
    many("ALBUMARTIST", &t.album_artists);
    many("GENRE", &t.genres);
    many("MUSICBRAINZ_ARTISTID", &t.mb_artists);
    let mut num = |k: &str, v: Option<u16>| {
        if let Some(v) = v {
            c.push(format!("{k}={v}"));
        }
    };
    num("TRACKNUMBER", t.track);
    num("TRACKTOTAL", t.tracks);
    num("DISCNUMBER", t.disc);
    num("DISCTOTAL", t.discs);
    if let Some(y) = t.year {
        c.push(format!("DATE={y}"));
    }
    let db = |g: i32| format!("{:.2} dB", f64::from(g) / 100.0);
    let pk = |p: u32| format!("{:.6}", f64::from(p) / 1_000_000.0);
    if let Some(g) = t.rg_track_gain {
        c.push(format!("REPLAYGAIN_TRACK_GAIN={}", db(g)));
    }
    if let Some(p) = t.rg_track_peak {
        c.push(format!("REPLAYGAIN_TRACK_PEAK={}", pk(p)));
    }
    if let Some(g) = t.rg_album_gain {
        c.push(format!("REPLAYGAIN_ALBUM_GAIN={}", db(g)));
    }
    if let Some(p) = t.rg_album_peak {
        c.push(format!("REPLAYGAIN_ALBUM_PEAK={}", pk(p)));
    }
    if t.compilation {
        c.push("COMPILATION=1".into());
    }
    let mut out = b"OpusTags".to_vec();
    out.extend_from_slice(&(VENDOR.len() as u32).to_le_bytes());
    out.extend_from_slice(VENDOR.as_bytes());
    out.extend_from_slice(&(c.len() as u32).to_le_bytes());
    for s in c {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out
}
