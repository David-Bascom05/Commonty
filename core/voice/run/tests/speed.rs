//! How long a person waits: from the last spoken word to the text, through the recorder and the engine's own process, with the sound
//! coming in as fast as it is spoken. A measuring tool, run by hand: `COMMONTY_WAV_DIR` (16 kHz, 16-bit mono) and
//! `COMMONTY_FIRST_USE_DIR` (the models) `cargo test -p commonty-voice-run --test speed -- --ignored --nocapture`.
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use commonty_voice_run::{Capture, Context, Finished, Kind, Recorder, Sink, Source};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Gives what is in it as a microphone would: 20 ms at a time, when they have been said.
struct Spoken {
    pcm: Mutex<Arc<Vec<f32>>>,
    said: Arc<AtomicBool>,
}
struct Open(Arc<AtomicBool>);
impl Capture for Open {
    fn level(&self) -> f32 {
        0.5
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}
impl Source for Spoken {
    fn open(&self, _: Option<&str>, mut sink: Sink) -> Result<Box<dyn Capture>, String> {
        let (pcm, said, closed) = (self.pcm.lock().unwrap().clone(), self.said.clone(), Arc::new(AtomicBool::new(false)));
        said.store(false, Relaxed);
        let c = closed.clone();
        std::thread::spawn(move || {
            let begun = Instant::now();
            for (i, chunk) in pcm.chunks(320).enumerate() {
                let due = Duration::from_millis(20 * (i as u64 + 1));
                std::thread::sleep(due.saturating_sub(begun.elapsed()));
                if c.load(Relaxed) {
                    return;
                }
                sink(chunk);
            }
            said.store(true, Relaxed);
        });
        Ok(Box::new(Open(closed)))
    }
}

/// Up to the end of the last word: what is quieter than a fiftieth of the loudest at the end is cut off
fn to_the_last_word(mut pcm: Vec<f32>) -> Vec<f32> {
    let loudest = pcm.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let end = pcm.iter().rposition(|s| s.abs() > loudest / 50.0).map_or(pcm.len(), |p| (p + 800).min(pcm.len()));
    pcm.truncate(end);
    pcm
}

#[test]
#[ignore = "a measuring tool: COMMONTY_WAV_DIR, COMMONTY_FIRST_USE_DIR"]
fn from_the_last_word_to_the_text() {
    let dir = std::path::PathBuf::from(std::env::var("COMMONTY_FIRST_USE_DIR").expect("COMMONTY_FIRST_USE_DIR"));
    let wavs = std::path::PathBuf::from(std::env::var("COMMONTY_WAV_DIR").expect("COMMONTY_WAV_DIR"));
    let only = std::env::var("COMMONTY_WAV_ONLY").unwrap_or_default();
    let mut names: Vec<_> = std::fs::read_dir(&wavs).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "wav") && p.to_string_lossy().contains(&only)).collect();
    names.sort();
    let source = Arc::new(Spoken { pcm: Mutex::default(), said: Arc::default() });
    let r = Recorder::new(source.clone());
    r.supervise(&dir, Arc::new(|| std::process::Command::new(env!("CARGO_BIN_EXE_commonty-voice-worker"))));
    let (account, device, vocab) = (Account::default(), Device::default(), Vocabulary::default());
    for (i, p) in names.iter().enumerate() {
        let bytes = std::fs::read(p).unwrap();
        let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let pcm = to_the_last_word(bytes[at..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect());
        let seconds = pcm.len() as f32 / 16_000.0;
        *source.pcm.lock().unwrap() = Arc::new(pcm);
        r.start(Kind::Dictation, None).unwrap();
        while !source.said.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let t = Instant::now();
        let ctx = Context { account: &account, device: &device, vocab: &vocab, device_name: "speed", app: Some("gedit"), id: "s", title: "t", now: 1, notes: &[] };
        let Finished::Dictation(d) = r.stop(&dir, &ctx).unwrap() else { panic!("not a dictation") };
        println!("RESULT\t{}\t{seconds:.1}\t{:.2}\t{}{}", p.file_stem().unwrap().to_string_lossy(), t.elapsed().as_secs_f32(), d.outcome.raw, if i == 0 { "\t(the first: the models load meanwhile)" } else { "" });
    }
}
