//! Decoding one file to samples (music.md, Playing): Symphonia for the
//! originals, libopus for Opus after our own Ogg checks. What comes out is
//! trimmed of encoder delay and padding, so albums play without gaps, and
//! seeks land on the exact frame asked for.
//!
//! Every file is untrusted (T11): channels, rates and block sizes are
//! capped, a broken stream is an error that ends its track, and the player
//! runs this on its own thread under `catch_unwind`.
use crate::flac::Flac;
use crate::ogg;
use crate::source::{Cursor, RangeSource};
use crate::Error;
use std::sync::Arc;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{Limit, MetadataOptions};
use symphonia::core::probe::Hint;

pub const MAX_CHANNELS: usize = 8;
pub const MIN_RATE: u32 = 8_000;
pub const MAX_RATE: u32 = 384_000;
/// The most frames one decoded block may hold (FLAC's largest is 65535).
pub const MAX_BLOCK: usize = 1 << 17;
/// Undecodable packets in a row before the file counts as broken.
const MAX_BAD: u32 = 32;
/// Opus decodes at 48 kHz, and needs 80 ms before a seek point to settle.
pub const OPUS_RATE: u32 = 48_000;
const OPUS_PREROLL: u64 = 3840;
const OPUS_MAX_FRAME: usize = 5760;

/// A file's decoded audio, untrimmed, block by block.
trait Raw: Send {
    fn rate(&self) -> u32;
    fn channels(&self) -> usize;
    /// Append one block of interleaved samples; false at the end.
    fn block(&mut self, out: &mut Vec<f32>) -> Result<bool, Error>;
    /// Go to raw frame `frame` or before it; returns the raw frame the next
    /// block starts at.
    fn seek_raw(&mut self, frame: u64) -> Result<u64, Error>;
}

/// A decoded file, trimmed: frame 0 is the first real sample.
pub struct Decoder {
    raw: Box<dyn Raw>,
    delay: u64,
    /// frames held back at the end (the padding, when the end is not known)
    hold: usize,
    /// the raw frame where the audio ends, when known (Opus's last granule)
    end: Option<u64>,
    raw_pos: u64,
    /// the first raw frame given out: the delay, or a seek's target
    start: u64,
    tail: Vec<f32>,
    scratch: Vec<f32>,
    frames: Option<u64>,
    done: bool,
}

impl Decoder {
    /// Open a file by its bytes. `delay` and `padding` are the entry's
    /// (`entry::Track`, from our tag reader); an Opus file brings its own.
    pub fn open(src: Arc<dyn RangeSource>, delay: u32, padding: u32, length: Option<u64>) -> Result<Decoder, Error> {
        let mut head = [0u8; 64];
        let n = crate::source::read_full(&*src, 0, &mut head)?;
        let is_opus = n >= 36 && &head[..4] == b"OggS" && &head[28..36] == b"OpusHead";
        if is_opus {
            let o = OpusRaw::open(src)?;
            let (pre_skip, end) = (o.pre_skip, o.end);
            let frames = end.map(|e| e.saturating_sub(pre_skip));
            Ok(Decoder::new(Box::new(o), pre_skip, 0, end, frames))
        } else {
            let tag = crate::source::tag_len(&head[..n]);
            let src = if tag > 0 && tag < src.size() { Arc::new(crate::source::Past(src, tag)) } else { src };
            let s = SymRaw::open(src)?;
            let frames = s.frames.map(|f| f.saturating_sub(u64::from(delay) + u64::from(padding))).or(length);
            Ok(Decoder::new(Box::new(s), u64::from(delay), padding as usize, None, frames))
        }
    }

    fn new(raw: Box<dyn Raw>, delay: u64, hold: usize, end: Option<u64>, frames: Option<u64>) -> Decoder {
        Decoder { raw, delay, hold, end, raw_pos: 0, start: delay, tail: Vec::new(), scratch: Vec::new(), frames, done: false }
    }

    pub fn rate(&self) -> u32 {
        self.raw.rate()
    }

    pub fn channels(&self) -> usize {
        self.raw.channels()
    }

    /// The trimmed length in frames, when the file says.
    pub fn frames(&self) -> Option<u64> {
        self.frames
    }

    /// Append the next samples (interleaved); false once the file has ended
    /// and nothing more will come.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, Error> {
        let ch = self.channels();
        while !self.done {
            self.scratch.clear();
            if !self.raw.block(&mut self.scratch)? {
                // what is held back is the encoder's padding
                self.done = true;
                self.tail.clear();
                break;
            }
            let n = self.scratch.len() / ch;
            // the delay, or where a seek asked to start
            let from = self.start.saturating_sub(self.raw_pos).min(n as u64) as usize;
            let mut to = n;
            if let Some(end) = self.end {
                let left = end.saturating_sub(self.raw_pos);
                to = to.min(usize::try_from(left).unwrap_or(usize::MAX));
            }
            self.raw_pos += n as u64;
            if from < to {
                self.tail.extend_from_slice(&self.scratch[from * ch..to * ch]);
            }
            let keep = self.hold * ch;
            if self.tail.len() > keep {
                let give = self.tail.len() - keep;
                out.extend(self.tail.drain(..give));
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Go to trimmed frame `frame`: the next `read` starts there exactly.
    pub fn seek(&mut self, frame: u64) -> Result<(), Error> {
        let target = frame + self.delay;
        let at = self.raw.seek_raw(target)?;
        if at > target {
            return Err(Error::Broken("seek landed after its target".into()));
        }
        self.raw_pos = at;
        self.start = target;
        self.tail.clear();
        self.done = false;
        Ok(())
    }
}

fn check_format(rate: u32, channels: usize) -> Result<(), Error> {
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(Error::Unsupported(format!("{channels} channels")));
    }
    if !(MIN_RATE..=MAX_RATE).contains(&rate) {
        return Err(Error::Unsupported(format!("{rate} Hz")));
    }
    Ok(())
}

struct SymRaw {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track: u32,
    rate: u32,
    channels: usize,
    /// raw frames per time-base tick: numer, denom of the track's time base
    tb: (u64, u64),
    frames: Option<u64>,
    buf: Option<SampleBuffer<f32>>,
    /// the first block, decoded at open to learn the format
    first: Option<Vec<f32>>,
    /// an MP3 read from elsewhere: its table of where each hundredth of the
    /// time is in the file, or an even one when it has none
    far: Option<[u8; 100]>,
    /// a FLAC read from elsewhere: the file, and what its places are worked out from
    flac: Option<(Arc<dyn RangeSource>, Flac)>,
}

/// The table in an MP3's first frame ("Xing", or "Info" when every frame is
/// the same size), and an even one without it.
fn table(src: &dyn RangeSource) -> Result<[u8; 100], Error> {
    let mut b = [0u8; 512];
    let n = crate::source::read_full(src, 0, &mut b)?;
    let b = &b[..n];
    let even = std::array::from_fn(|i| (i * 256 / 100) as u8);
    let Some(at) = b.windows(4).position(|w| w == b"Xing" || w == b"Info") else { return Ok(even) };
    let flags = b.get(at + 7).copied().unwrap_or(0);
    let from = at + 8 + 4 * (usize::from(flags & 1 != 0) + usize::from(flags & 2 != 0));
    let toc: Option<[u8; 100]> = b.get(from..from + 100).and_then(|t| t.try_into().ok());
    Ok(toc.filter(|t| flags & 4 != 0 && t.is_sorted() && t[99] > 0).unwrap_or(even))
}

/// Of `frames` in all, the one an evenly written file would have where this
/// file has `frame`.
fn even_place(toc: &[u8; 100], frame: u64, frames: u64) -> u64 {
    let t = (frame as f64 / frames.max(1) as f64 * 100.0).clamp(0.0, 99.999);
    let (a, b) = (f64::from(toc[t as usize]), toc.get(t as usize + 1).map_or(256.0, |x| f64::from(*x)));
    (((a + (b - a) * t.fract()) / 256.0 * frames as f64) as u64).min(frames.saturating_sub(1))
}

fn sym(e: SymError) -> Error {
    match e {
        SymError::IoError(e) => Error::Io(e),
        SymError::Unsupported(w) => Error::Unsupported(w.into()),
        e => Error::Broken(e.to_string()),
    }
}

fn reader(src: Arc<dyn RangeSource>) -> Result<Box<dyn FormatReader>, Error> {
    let mss = MediaSourceStream::new(Box::new(Cursor::new(src)), Default::default());
    // gapless is ours: the entry's delay and padding are cut above
    let fmt = FormatOptions { enable_gapless: false, ..Default::default() };
    let meta = MetadataOptions { limit_metadata_bytes: Limit::Maximum(1 << 20), limit_visual_bytes: Limit::Maximum(0) };
    Ok(symphonia::default::get_probe().format(&Hint::new(), mss, &fmt, &meta).map_err(sym)?.format)
}

impl SymRaw {
    fn open(src: Arc<dyn RangeSource>) -> Result<SymRaw, Error> {
        let from = src.clone();
        let reader = reader(src)?;
        let t = reader.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or(Error::Unsupported("no audio track".into()))?;
        let params = t.codec_params.clone();
        let track = t.id;
        let decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default()).map_err(sym)?;
        let rate = params.sample_rate.unwrap_or(0);
        let tb = params.time_base.map(|t| (u64::from(t.numer), u64::from(t.denom))).unwrap_or((1, u64::from(rate.max(1))));
        let mut s = SymRaw { reader, decoder, track, rate, channels: 0, tb, frames: params.n_frames, buf: None, first: None, far: None, flac: None };
        if from.far() && params.codec == symphonia::core::codecs::CODEC_TYPE_MP3 {
            s.far = Some(table(&*from)?);
        }
        if from.far() && params.codec == symphonia::core::codecs::CODEC_TYPE_FLAC {
            s.flac = Flac::of(&*from)?.map(|f| (from, f));
        }
        let mut first = Vec::new();
        if !s.decode(&mut first)? {
            return Err(Error::Broken("no audio".into()));
        }
        check_format(s.rate, s.channels)?;
        s.first = Some(first);
        Ok(s)
    }

    fn decode(&mut self, out: &mut Vec<f32>) -> Result<bool, Error> {
        let mut bad = 0;
        loop {
            let packet = match self.reader.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(SymError::ResetRequired) => return Ok(false),
                Err(e) => return Err(sym(e)),
            };
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(b) => {
                    let spec = *b.spec();
                    let ch = spec.channels.count();
                    if b.frames() > MAX_BLOCK {
                        return Err(Error::Broken("block too large".into()));
                    }
                    if self.channels == 0 {
                        self.channels = ch;
                        self.rate = spec.rate;
                        check_format(self.rate, ch)?;
                    } else if ch != self.channels || spec.rate != self.rate {
                        return Err(Error::Unsupported("format changes mid-stream".into()));
                    }
                    if b.frames() == 0 {
                        continue;
                    }
                    let need = b.capacity() as u64;
                    if self.buf.as_ref().is_none_or(|s| (s.capacity() as u64) < need * ch as u64) {
                        self.buf = Some(SampleBuffer::new(need, spec));
                    }
                    let Some(sb) = self.buf.as_mut() else { continue };
                    sb.copy_interleaved_ref(b);
                    out.extend_from_slice(sb.samples());
                    return Ok(true);
                }
                Err(SymError::DecodeError(_)) => {
                    bad += 1;
                    if bad > MAX_BAD {
                        return Err(Error::Broken("undecodable".into()));
                    }
                }
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(e) => return Err(sym(e)),
            }
        }
    }
}

impl Raw for SymRaw {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> usize {
        self.channels
    }
    fn block(&mut self, out: &mut Vec<f32>) -> Result<bool, Error> {
        if let Some(f) = self.first.take() {
            out.extend_from_slice(&f);
            return Ok(true);
        }
        self.decode(out)
    }
    fn seek_raw(&mut self, frame: u64) -> Result<u64, Error> {
        self.first = None;
        let (num, den) = self.tb;
        let rate = u64::from(self.rate);
        // frames to the track's time base, rounded down, and back
        let ts = frame.saturating_mul(den) / num.saturating_mul(rate).max(1);
        // to land exactly the reader goes through every frame before: over a network it goes near
        // (within a hundredth of the song at worst) and says it is there
        if let (Some(toc), Some(n)) = (&self.far, self.frames) {
            let near = even_place(toc, ts, n);
            if self.reader.seek(SeekMode::Coarse, SeekTo::TimeStamp { ts: near, track_id: self.track }).is_ok() {
                self.decoder.reset();
                return Ok(frame);
            }
        }
        // the place worked out, and the file read on from there; the library's own search has the whole of it
        if let Some((src, flac)) = &self.flac {
            let found = flac.find(&**src, ts)?;
            self.reader = reader(match found { Some((at, _)) => flac.from(src.clone(), at), None => src.clone() })?;
            if let Some((_, first)) = found {
                self.decoder.reset();
                return Ok(first.saturating_mul(num).saturating_mul(rate) / den.max(1));
            }
        }
        let got = self.reader.seek(SeekMode::Accurate, SeekTo::TimeStamp { ts, track_id: self.track }).map_err(sym)?;
        self.decoder.reset();
        Ok(got.actual_ts.saturating_mul(num).saturating_mul(rate) / den.max(1))
    }
}

/// An Ogg Opus file: OpusHead and OpusTags checked, packets to libopus.
struct OpusRaw {
    src: Arc<dyn RangeSource>,
    packets: ogg::Packets,
    serial: u32,
    audio_at: u64,
    channels: usize,
    pre_skip: u64,
    /// the last page's granule: where the audio ends
    end: Option<u64>,
    gain: f32,
    decoder: opus::Decoder,
    buf: Vec<f32>,
    /// packets read ahead while finding where a seek landed
    pending: std::collections::VecDeque<Vec<u8>>,
}

fn oe(e: ogg::Error) -> Error {
    match e {
        ogg::Error::Io(e) => Error::Io(e),
        ogg::Error::Broken(w) => Error::Broken(w.into()),
    }
}

fn opus_err(e: opus::Error) -> Error {
    Error::Broken(format!("opus: {e}"))
}

impl OpusRaw {
    fn open(src: Arc<dyn RangeSource>) -> Result<OpusRaw, Error> {
        let first = ogg::page_at(&*src, 0).map_err(oe)?.ok_or(Error::Broken("empty".into()))?;
        if first.flags & ogg::FIRST == 0 || first.lacing.len() != 1 {
            return Err(Error::Broken("OpusHead must be alone on the first page".into()));
        }
        let mut packets = ogg::Packets::new(src.clone(), 0, None);
        let head = packets.packet().map_err(oe)?.ok_or(Error::Broken("no OpusHead".into()))?;
        let h = &head.data;
        if h.len() < 19 || &h[..8] != b"OpusHead" || h[8] >> 4 != 0 {
            return Err(Error::Broken("OpusHead".into()));
        }
        let channels = usize::from(h[9]);
        let pre_skip = u64::from(u16::from_le_bytes([h[10], h[11]]));
        let gain_q8 = i16::from_le_bytes([h[16], h[17]]);
        let family = h[18];
        if family != 0 || !(1..=2).contains(&channels) {
            return Err(Error::Unsupported(format!("Opus mapping {family} with {channels} channels")));
        }
        let tags = packets.packet().map_err(oe)?.ok_or(Error::Broken("no OpusTags".into()))?;
        if !tags.skipped && !tags.data.starts_with(b"OpusTags") {
            return Err(Error::Broken("OpusTags".into()));
        }
        let serial = packets.serial().unwrap_or(first.serial);
        let audio_at = packets.position();
        let end = last_granule(&*src, serial).map_err(oe)?.map(|g| g.max(0) as u64);
        let ch = if channels == 1 { opus::Channels::Mono } else { opus::Channels::Stereo };
        let decoder = opus::Decoder::new(OPUS_RATE, ch).map_err(opus_err)?;
        let gain = 10f32.powf(f32::from(gain_q8) / (20.0 * 256.0));
        Ok(OpusRaw {
            src,
            packets,
            serial,
            audio_at,
            channels,
            pre_skip,
            end,
            gain,
            decoder,
            buf: vec![0.0; OPUS_MAX_FRAME * channels],
            pending: Default::default(),
        })
    }
}

/// Pages looked at by one step of a seek's search.
const MAX_PAGES: usize = 64;

/// The granule of the stream's last page, from the file's end. A real last
/// page is within its last 64 KiB; nothing before the last MiB is read.
fn last_granule(src: &dyn RangeSource, serial: u32) -> Result<Option<i64>, ogg::Error> {
    let size = src.size();
    for back in [64u64 << 10, 1 << 20] {
        let mut at = size.saturating_sub(back);
        let mut last = None;
        while at < size {
            match ogg::find_page(src, at, size - at)? {
                Some(p) => {
                    if p.serial == serial && p.granule >= 0 {
                        last = Some(p.granule);
                    }
                    at = p.end();
                }
                None => break,
            }
        }
        if last.is_some() || back >= size {
            return Ok(last);
        }
    }
    Ok(None)
}

impl Raw for OpusRaw {
    fn rate(&self) -> u32 {
        OPUS_RATE
    }
    fn channels(&self) -> usize {
        self.channels
    }
    fn block(&mut self, out: &mut Vec<f32>) -> Result<bool, Error> {
        let data = match self.pending.pop_front() {
            Some(d) => d,
            None => match self.packets.packet().map_err(oe)? {
                None => return Ok(false),
                Some(p) if p.skipped => return Err(Error::Broken("Opus packet too large".into())),
                Some(p) => p.data,
            },
        };
        let n = self.decoder.decode_float(&data, &mut self.buf, false).map_err(opus_err)?;
        let s = &self.buf[..n * self.channels];
        if self.gain == 1.0 {
            out.extend_from_slice(s);
        } else {
            out.extend(s.iter().map(|x| x * self.gain));
        }
        Ok(true)
    }
    fn seek_raw(&mut self, frame: u64) -> Result<u64, Error> {
        self.pending.clear();
        self.decoder.reset_state().map_err(opus_err)?;
        let goal = frame.saturating_sub(OPUS_PREROLL);
        let start = || ogg::Packets::new(self.src.clone(), self.audio_at, Some(self.serial));
        if goal <= self.pre_skip {
            self.packets = start();
            return Ok(0);
        }
        let src = &*self.src;
        // the last page whose granule is at or before the goal, by bisection
        let size = src.size();
        let (mut lo, mut hi) = (self.audio_at, size);
        let mut best: Option<u64> = None;
        let ours = |from: u64, to: u64| -> Result<Option<ogg::Page>, Error> {
            let mut at = from;
            for _ in 0..MAX_PAGES {
                if at >= to {
                    break;
                }
                match ogg::find_page(src, at, to - at).map_err(oe)? {
                    Some(p) if p.serial == self.serial && p.granule >= 0 => return Ok(Some(p)),
                    Some(p) => at = p.end(),
                    None => return Ok(None),
                }
            }
            Ok(None)
        };
        let mut rounds = 0;
        while hi.saturating_sub(lo) > 16 << 10 && rounds < 64 {
            rounds += 1;
            let mid = lo + (hi - lo) / 2;
            match ours(mid, hi)? {
                Some(p) if (p.granule as u64) <= goal => {
                    best = Some(p.end());
                    lo = p.end();
                }
                _ => hi = mid,
            }
        }
        // the last stretch, page by page: bisection left it short, so this
        // reads no further than a little past where it stopped
        let mut at = lo;
        let stop = hi.saturating_add(2 * ogg::MAX_SCAN).min(size);
        while let Some(p) = ours(at, stop)? {
            if p.granule as u64 > goal {
                break;
            }
            best = Some(p.end());
            at = p.end();
        }
        let Some(from) = best else {
            self.packets = start();
            return Ok(0);
        };
        // where the first whole packet after `from` starts: the granule of
        // the next page that ends a packet, less what its packets hold
        self.packets = ogg::Packets::resume(self.src.clone(), from, self.serial);
        let mut held = 0u64;
        loop {
            match self.packets.packet().map_err(oe)? {
                None => return Ok(self.end.unwrap_or(0)),
                Some(p) if p.skipped => return Err(Error::Broken("Opus packet too large".into())),
                Some(p) => {
                    held += opus::packet::get_nb_samples(&p.data, OPUS_RATE).map_err(opus_err)? as u64;
                    let g = p.granule;
                    self.pending.push_back(p.data);
                    if let Some(g) = g {
                        return Ok((g.max(0) as u64).saturating_sub(held));
                    }
                }
            }
        }
    }
}
