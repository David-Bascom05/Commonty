//! Where samples go: the system's output through cpal (ALSA or PipeWire,
//! WASAPI, CoreAudio, AAudio), or a null output on a virtual clock for
//! tests, which never opens a device and plays nothing.
use crate::player::Feed;
use crate::Error;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// The device's rate and channel count: what the player converts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutFormat {
    pub rate: u32,
    pub channels: u16,
}

pub trait Output: Send {
    fn format(&self) -> OutFormat;
    /// Start pulling interleaved samples from `feed` on the output's own
    /// clock, until the output is dropped.
    fn start(&mut self, feed: Feed) -> Result<(), Error>;
}

/// An output that takes samples only when its clock is moved on
/// (`NullClock`). Pulls wait for the decoder, so what comes out is the same
/// every run.
pub struct NullOutput {
    format: OutFormat,
    feed: Arc<Mutex<Option<Feed>>>,
}

/// The null output's clock, kept by the test.
#[derive(Clone)]
pub struct NullClock {
    format: OutFormat,
    feed: Arc<Mutex<Option<Feed>>>,
}

impl NullOutput {
    pub fn new(format: OutFormat) -> (NullOutput, NullClock) {
        let feed = Arc::new(Mutex::new(None));
        (NullOutput { format, feed: feed.clone() }, NullClock { format, feed })
    }
}

impl Output for NullOutput {
    fn format(&self) -> OutFormat {
        self.format
    }
    fn start(&mut self, feed: Feed) -> Result<(), Error> {
        *self.feed.lock().unwrap_or_else(|e| e.into_inner()) = Some(feed);
        Ok(())
    }
}

impl NullClock {
    /// Move the clock on by `frames`; returns the samples played in that
    /// time (silence while paused).
    pub fn take(&self, frames: usize) -> Vec<f32> {
        let mut out = vec![0f32; frames * usize::from(self.format.channels)];
        let feed = self.feed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(f) = feed {
            // in device-sized pulls, as a real output asks
            for chunk in out.chunks_mut(1024 * usize::from(self.format.channels)) {
                f.fill_waiting(chunk);
            }
        }
        out
    }

    /// Move the clock on by `ms`, keeping nothing.
    pub fn run_ms(&self, ms: u64) {
        let mut left = ms * u64::from(self.format.rate) / 1000;
        while left > 0 {
            let n = left.min(48_000) as usize;
            self.take(n);
            left -= n as u64;
        }
    }

    /// What a real output's thread does beside the samples; ends with the player.
    pub fn attend(&self) {
        let feed = self.feed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(f) = feed {
            f.attend();
        }
    }

    pub fn frames_in(&self, ms: u64) -> usize {
        (ms * u64::from(self.format.rate) / 1000) as usize
    }
}

/// The system's default output, through cpal. Every cpal object lives on
/// one thread of its own (some platforms' streams cannot move between
/// threads); dropping this stops it.
pub struct CpalOutput {
    format: OutFormat,
    feed: Option<mpsc::Sender<Feed>>,
    thread: Option<JoinHandle<()>>,
}

impl CpalOutput {
    /// Find the default output device and its format. The stream starts
    /// with `start`.
    pub fn open_default() -> Result<CpalOutput, Error> {
        let (ftx, frx) = mpsc::channel::<Result<OutFormat, String>>();
        let (tx, rx) = mpsc::channel::<Feed>();
        let thread = std::thread::Builder::new()
            .name("music-output".into())
            .spawn(move || cpal_thread(ftx, rx))
            .map_err(Error::Io)?;
        let format = match frx.recv() {
            Ok(Ok(f)) => f,
            Ok(Err(e)) => return Err(Error::Output(e)),
            Err(_) => return Err(Error::Output("output thread ended".into())),
        };
        Ok(CpalOutput { format, feed: Some(tx), thread: Some(thread) })
    }
}

impl Output for CpalOutput {
    fn format(&self) -> OutFormat {
        self.format
    }
    fn start(&mut self, feed: Feed) -> Result<(), Error> {
        self.feed.as_ref().ok_or(Error::Output("stopped".into()))?.send(feed).map_err(|_| Error::Output("output thread ended".into()))
    }
}

impl Drop for CpalOutput {
    fn drop(&mut self) {
        // closing the channel ends the thread, and the stream with it
        self.feed = None;
        // whoever looks on was the last with the player: it ends by itself
        if let Some(t) = self.thread.take().filter(|t| t.thread().id() != std::thread::current().id()) {
            let _ = t.join();
        }
    }
}

fn cpal_thread(format: mpsc::Sender<Result<OutFormat, String>>, feeds: mpsc::Receiver<Feed>) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let Some(device) = host.default_output_device() else {
        let _ = format.send(Err("no output device".into()));
        return;
    };
    let config = match device.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            let _ = format.send(Err(e.to_string()));
            return;
        }
    };
    let out = OutFormat { rate: config.sample_rate(), channels: config.channels() };
    if format.send(Ok(out)).is_err() {
        return;
    }
    let Ok(feed) = feeds.recv() else { return };
    let sc = config.config();
    let player = feed.clone();
    let stream = match config.sample_format() {
        cpal::SampleFormat::I16 => build::<i16>(&device, sc, feed),
        cpal::SampleFormat::U16 => build::<u16>(&device, sc, feed),
        cpal::SampleFormat::I32 => build::<i32>(&device, sc, feed),
        _ => build::<f32>(&device, sc, feed),
    };
    let Ok(stream) = stream else { return };
    if stream.play().is_err() {
        return;
    }
    // hold the stream until the player is gone, and tell what plays meanwhile
    player.attend();
    drop(stream);
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, feed: Feed) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    use cpal::traits::DeviceTrait;
    let mut buf: Vec<f32> = Vec::new();
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            buf.resize(data.len(), 0.0);
            feed.fill(&mut buf);
            for (d, s) in data.iter_mut().zip(&buf) {
                *d = T::from_sample(*s);
            }
        },
        |_| {},
        None,
    )
}
