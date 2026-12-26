//! AAC with nothing around it (an `.aac` file): each frame has a header of
//! its own (ADTS) and nothing says the length, which is worked out from the
//! frames at the start.
use super::{Budget, Codec, Container, Error, Read};

/// How much of the start the length is worked out from.
const LOOK: usize = 256 << 10;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Header {
    rate: u32,
    channels: u8,
    len: usize,
    samples: u32,
}

fn header(h: &[u8]) -> Option<Header> {
    let h = h.get(..7)?;
    // the sync word, and the layer, always 0 here and never in an MP3
    if h[0] != 0xff || h[1] & 0xf6 != 0xf0 {
        return None;
    }
    const RATES: [u32; 13] = [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];
    let rate = *RATES.get(usize::from(h[2] >> 2 & 15))?;
    let channels = match (h[2] & 1) << 2 | h[3] >> 6 {
        7 => 8,
        n => n,
    };
    let len = usize::from(h[3] & 3) << 11 | usize::from(h[4]) << 3 | usize::from(h[5] >> 5);
    (len > 7).then_some(Header { rate, channels, len, samples: 1024 * (u32::from(h[6] & 3) + 1) })
}

pub(crate) fn looks_like(h: &[u8]) -> bool {
    header(h).is_some()
}

pub(crate) fn read(b: &Budget, start: u64) -> Result<Read, Error> {
    let buf = b.read(start, LOOK).ok_or(Error::Broken)?;
    let first = header(&buf).ok_or(Error::Broken)?;
    let (mut at, mut samples) = (0usize, 0u64);
    while let Some(h) = buf.get(at..).and_then(header).filter(|h| (h.rate, h.channels) == (first.rate, first.channels)) {
        at += h.len;
        samples += u64::from(h.samples);
    }
    let size = b.size().saturating_sub(start);
    // one header with none behind it, and more of the file there, is not one
    if at == first.len && (at as u64) < size {
        return Err(Error::Broken);
    }
    // no container of its own: the entry's words are those an older Commonty reads too
    let mut r = Read::new(Container::Unknown, Codec::Aac);
    r.rate = first.rate;
    r.channels = first.channels;
    // the last frame in hand may end past it
    let seen = (at as u64).max(1);
    r.samples(if seen >= size { samples } else { (u128::from(samples) * u128::from(size) / u128::from(seen)) as u64 });
    r.rate_from(size);
    Ok(r)
}
