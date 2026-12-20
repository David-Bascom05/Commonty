//! MP3: the first frame's header, the Xing, Info or VBRI frame for the
//! length, and LAME's encoder delay and padding for gapless play.
use super::{be16, be32, Budget, Codec, Container, Error, Read};

/// How far past the tags the first frame is looked for.
const SEARCH: usize = 64 << 10;
/// The MP3 decoder's own delay, added to LAME's (as every gapless player).
const DECODER_DELAY: u32 = 529;

#[derive(Clone, Copy, Debug)]
struct Header {
    v1: bool,
    kbps: u32,
    rate: u32,
    mono: bool,
    len: usize,
    samples: u32,
}

fn header(h: [u8; 4]) -> Option<Header> {
    let w = u32::from_be_bytes(h);
    if w >> 21 != 0x7ff {
        return None;
    }
    let version = (w >> 19) & 3; // 0: 2.5, 2: 2, 3: 1
    let layer = (w >> 17) & 3; // 1: III
    let bri = ((w >> 12) & 15) as usize;
    let sri = ((w >> 10) & 3) as usize;
    if version == 1 || layer != 1 || bri == 0 || bri == 15 || sri == 3 {
        return None;
    }
    let v1 = version == 3;
    const V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let kbps = if v1 { V1[bri] } else { V2[bri] };
    let rate = [44_100, 48_000, 32_000][sri] >> match version {
        3 => 0,
        2 => 1,
        _ => 2,
    };
    let pad = ((w >> 9) & 1) as usize;
    let mono = (w >> 6) & 3 == 3;
    let len = (if v1 { 144_000 } else { 72_000 }) * kbps as usize / rate as usize + pad;
    Some(Header { v1, kbps, rate, mono, len, samples: if v1 { 1152 } else { 576 } })
}

pub(crate) fn looks_like(h: &[u8]) -> bool {
    h.len() >= 4 && header([h[0], h[1], h[2], h[3]]).is_some()
}

pub(crate) fn read(b: &Budget, start: u64) -> Result<Read, Error> {
    let buf = b.read(start, SEARCH + 4096).ok_or(Error::Broken)?;
    // the first header followed by another where its length says, so a
    // stray sync pattern in junk is not taken
    let mut found = None;
    for i in 0..buf.len().saturating_sub(4).min(SEARCH) {
        if buf[i] != 0xff {
            continue;
        }
        let Some(h) = header([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]) else { continue };
        let next = i + h.len;
        let ok = match buf.get(next..next + 4) {
            Some(n) => header([n[0], n[1], n[2], n[3]]).is_some_and(|n2| n2.rate == h.rate),
            None => next as u64 + start >= b.size(),
        };
        if ok {
            found = Some((i, h));
            break;
        }
    }
    let (i, h) = found.ok_or(Error::Broken)?;
    let mut r = Read::new(Container::Mp3, Codec::Mp3);
    r.rate = h.rate;
    r.channels = if h.mono { 1 } else { 2 };
    let frame = &buf[i..(i + h.len).min(buf.len())];
    let side = match (h.v1, h.mono) {
        (true, false) => 32,
        (true, true) => 17,
        (false, false) => 17,
        (false, true) => 9,
    };
    let mut audio_end = b.size();
    if b.size() >= 128 && b.exact(b.size() - 128, 3).as_deref() == Some(b"TAG") {
        audio_end -= 128;
    }
    let audio = audio_end.saturating_sub(start + i as u64);
    let x = 4 + side;
    if let Some(tag) = frame.get(x..x + 4).filter(|t| *t == b"Xing" || *t == b"Info") {
        let _ = tag;
        let flags = be32(frame, x + 4).unwrap_or(0);
        let mut at = x + 8;
        let mut frames = None;
        if flags & 1 != 0 {
            frames = be32(frame, at);
            at += 4;
        }
        if flags & 2 != 0 {
            at += 4;
        }
        if flags & 4 != 0 {
            at += 100;
        }
        if flags & 8 != 0 {
            at += 4;
        }
        if let Some(lame) = frame.get(at..at + 24).filter(|l| l.starts_with(b"LAME") || l.starts_with(b"Lavf") || l.starts_with(b"Lavc")) {
            let d = (u32::from(lame[21]) << 4) | (u32::from(lame[22]) >> 4);
            let p = (u32::from(lame[22] & 0x0f) << 8) | u32::from(lame[23]);
            r.delay = d + DECODER_DELAY;
            r.padding = p.saturating_sub(DECODER_DELAY);
        }
        if let Some(n) = frames.filter(|&n| n > 0) {
            let total = u64::from(n) * u64::from(h.samples);
            r.samples(total.saturating_sub(u64::from(r.delay) + u64::from(r.padding)));
            r.rate_from(audio);
        }
    } else if frame.get(36..40) == Some(b"VBRI") {
        if let Some(n) = be32(frame, 36 + 14).filter(|&n| n > 0) {
            r.delay = u32::from(be16(frame, 36 + 6).unwrap_or(0)) + DECODER_DELAY;
            r.samples(u64::from(n) * u64::from(h.samples));
            r.rate_from(audio);
        }
    }
    if r.length_ms.is_none() {
        // a constant rate: the length from the audio's size
        r.bitrate = Some(h.kbps);
        r.length_ms = Some(audio.saturating_mul(8) / u64::from(h.kbps));
    }
    Ok(r)
}
