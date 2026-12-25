//! The microphone (docs/design/dictation.md, Microphone): opened only while
//! a dictation runs and closed when `Mic` is dropped (no warm microphone),
//! delivering 16 kHz mono samples in -1..1 to a sink. Whatever the device
//! gives (any rate, channels or sample format) is converted here. The level
//! (for the little window's meter and the voice orb) is the loudness of the
//! last chunk, 0 to 1; no audio is kept here.
use commonty_voice::audio::Resampler;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// no microphone, or none by that name
    NoDevice,
    /// the system would not give a usable input format
    Config(String),
    /// the stream would not start (no permission, in use)
    Stream(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoDevice => write!(f, "no microphone found"),
            Error::Config(e) => write!(f, "the microphone gave no usable format: {e}"),
            Error::Stream(e) => write!(f, "the microphone would not start: {e}"),
        }
    }
}
impl std::error::Error for Error {}

/// Converts what the device delivers to what the engine takes, and measures it.
pub struct Feed<F: FnMut(&[f32])> {
    resampler: Resampler,
    scratch: Vec<f32>,
    out: Vec<f32>,
    level: Arc<AtomicU32>,
    sink: F,
}

impl<F: FnMut(&[f32])> Feed<F> {
    pub fn new(rate: u32, channels: usize, level: Arc<AtomicU32>, sink: F) -> Self {
        Feed { resampler: Resampler::new(rate.max(1), channels.max(1)), scratch: Vec::new(), out: Vec::new(), level, sink }
    }

    pub fn f32(&mut self, data: &[f32]) {
        self.out.clear();
        self.resampler.process(data, &mut self.out);
        self.finish();
    }

    pub fn convert<T: Sample>(&mut self, data: &[T])
    where
        f32: cpal::FromSample<T>,
    {
        self.scratch.clear();
        self.scratch.extend(data.iter().map(|s| s.to_sample::<f32>()));
        self.out.clear();
        self.resampler.process(&self.scratch, &mut self.out);
        self.finish();
    }

    fn finish(&mut self) {
        if self.out.is_empty() {
            return;
        }
        for s in self.out.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
        let rms = (self.out.iter().map(|s| s * s).sum::<f32>() / self.out.len() as f32).sqrt();
        self.level.store(rms.min(1.0).to_bits(), Ordering::Relaxed);
        (self.sink)(&self.out);
    }
}

/// The names of the input devices, for Settings' microphone choice.
pub fn devices() -> Vec<String> {
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

pub struct Mic {
    _stream: cpal::Stream,
    level: Arc<AtomicU32>,
}

impl Mic {
    /// Opens the named microphone (or the system's default) and starts it. `sink`
    /// runs on the audio thread: it must be quick and never block.
    pub fn open(device: Option<&str>, sink: impl FnMut(&[f32]) + Send + 'static) -> Result<Mic, Error> {
        let host = cpal::default_host();
        let dev = match device {
            Some(name) => host
                .input_devices()
                .map_err(|_| Error::NoDevice)?
                .find(|d| d.description().is_ok_and(|n| n.name() == name))
                .ok_or(Error::NoDevice)?,
            None => host.default_input_device().ok_or(Error::NoDevice)?,
        };
        let cfg = dev.default_input_config().map_err(|e| Error::Config(e.to_string()))?;
        let level = Arc::new(AtomicU32::new(0));
        let (rate, channels) = (cfg.sample_rate(), cfg.channels() as usize);
        let mut feed = Feed::new(rate, channels, level.clone(), sink);
        let err = |e| eprintln!("microphone: {e}");
        let stream_cfg = cfg.config();
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => dev.build_input_stream(stream_cfg, move |d: &[f32], _| feed.f32(d), err, None),
            SampleFormat::I16 => dev.build_input_stream(stream_cfg, move |d: &[i16], _| feed.convert(d), err, None),
            SampleFormat::U16 => dev.build_input_stream(stream_cfg, move |d: &[u16], _| feed.convert(d), err, None),
            SampleFormat::I32 => dev.build_input_stream(stream_cfg, move |d: &[i32], _| feed.convert(d), err, None),
            other => return Err(Error::Config(format!("sample format {other:?}"))),
        }
        .map_err(|e| Error::Stream(e.to_string()))?;
        stream.play().map_err(|e| Error::Stream(e.to_string()))?;
        Ok(Mic { _stream: stream, level })
    }

    /// How loud the last chunk was, 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Rig<F: FnMut(&[f32])> {
        feed: Feed<F>,
        got: Arc<Mutex<Vec<f32>>>,
        level: Arc<AtomicU32>,
    }

    fn collect(rate: u32, channels: usize) -> Rig<impl FnMut(&[f32])> {
        let got = Arc::new(Mutex::new(Vec::new()));
        let level = Arc::new(AtomicU32::new(0));
        let g = got.clone();
        Rig { feed: Feed::new(rate, channels, level.clone(), move |s: &[f32]| g.lock().unwrap().extend_from_slice(s)), got, level }
    }

    #[test]
    fn forty_eight_khz_stereo_i16_arrives_as_sixteen_khz_mono() {
        let Rig { feed: mut f, got, level } = collect(48_000, 2);
        let frame: Vec<i16> = (0..9600).flat_map(|i| { let s = ((i as f32 / 20.0).sin() * 16000.0) as i16; [s, s] }).collect();
        for chunk in frame.chunks(960) {
            f.convert(chunk);
        }
        let n = got.lock().unwrap().len();
        // 0.2 s at 48 kHz is 3200 samples at 16 kHz, give or take the filter's edge
        assert!((3150..=3250).contains(&n), "{n}");
        assert!(got.lock().unwrap().iter().all(|s| (-1.0..=1.0).contains(s)));
        assert!(f32::from_bits(level.load(Ordering::Relaxed)) > 0.2);
    }

    #[test]
    fn silence_has_level_zero_and_loud_input_is_clamped() {
        let Rig { feed: mut f, got, level } = collect(16_000, 1);
        f.f32(&[0.0; 1600]);
        assert_eq!(f32::from_bits(level.load(Ordering::Relaxed)), 0.0);
        f.f32(&[3.0, -3.0, 3.0, -3.0]);
        assert!(got.lock().unwrap().iter().all(|s| s.abs() <= 1.0));
        assert!(f32::from_bits(level.load(Ordering::Relaxed)) <= 1.0);
    }

    #[test]
    fn unsigned_and_wide_formats_are_centred() {
        let Rig { feed: mut f, got, .. } = collect(16_000, 1);
        f.convert(&[32768u16; 1600]);
        assert!(got.lock().unwrap().iter().all(|s| s.abs() < 0.01));
        f.convert(&[i32::MAX / 2; 1600]);
        assert!(got.lock().unwrap().iter().any(|s| *s > 0.4));
    }

    #[test]
    fn a_missing_device_is_refused_and_nothing_is_started() {
        assert_eq!(Mic::open(Some("no such microphone, certainly"), |_| {}).err(), Some(Error::NoDevice));
    }
}
