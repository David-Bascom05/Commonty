//! How long a person waits: from the last spoken word to the text, through the recorder and the engine's own process, with the sound
//! coming in as fast as it is spoken. A measuring tool, run by hand: `COMMONTY_WAV_DIR` (16 kHz, 16-bit mono) and
//! `COMMONTY_FIRST_USE_DIR` (the models) `cargo test -p commonty-voice-run --test speed -- --ignored --nocapture`, or all of it by
//! `core/voice/run/tests/speed.sh`. A recording with its words beside it (`name.txt`) has its word errors counted.
//! `COMMONTY_LET_GO=0.3`: the key is let go that many seconds after the last word (at the last word). The time counts from there.
//! `COMMONTY_SOUND` says how it sounds, one or more of: clean, quiet, fan, voices (`Sound`).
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
    // nobody lets go at once
    let later: f32 = std::env::var("COMMONTY_LET_GO").map_or(0.0, |s| s.parse().expect("COMMONTY_LET_GO in seconds"));
    pcm.resize(end + (later * 16_000.0) as usize, 0.0);
    pcm
}

/// How a recording sounds: as it is, or as a computer's own microphone gives it. Made here, the same each time.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sound {
    Clean,
    /// someone far from the microphone: 30 dB softer, with the hiss of the microphone 20 dB under the speech
    Quiet,
    /// a fan or a street: a low rush 10 dB under the speech
    Fan,
    /// others talk in the room: another recording 10 dB under the speech
    Voices,
}

fn power(pcm: &[f32]) -> f32 {
    pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32
}

impl Sound {
    fn named(name: &str) -> Sound {
        match name {
            "clean" => Sound::Clean,
            "quiet" => Sound::Quiet,
            "fan" => Sound::Fan,
            "voices" => Sound::Voices,
            _ => panic!("no such sound: {name}"),
        }
    }

    fn of(self, pcm: &[f32], other: &[f32]) -> Vec<f32> {
        let mut seed = 0x9E37_79B9u32;
        let mut white = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let mut low = 0.0;
        let (noise, under, loud): (Vec<f32>, f32, f32) = match self {
            Sound::Clean => return pcm.to_vec(),
            Sound::Quiet => (pcm.iter().map(|_| white()).collect(), 20.0, 0.0316),
            Sound::Fan => (pcm.iter().map(|_| { low = low * 0.97 + white() * 0.03; low }).collect(), 10.0, 0.7),
            Sound::Voices => (other.iter().copied().cycle().take(pcm.len()).collect(), 10.0, 0.7),
        };
        let gain = (power(pcm) / power(&noise) / 10f32.powf(under / 10.0)).sqrt();
        // through 16 bits, as a microphone's
        pcm.iter().zip(noise).map(|(s, n)| (((s + n * gain) * loud).clamp(-1.0, 1.0) * 32767.0).round() / 32768.0).collect()
    }
}

/// How many words are wrong, left out or too many
fn errors(right: &str, said: &str) -> (usize, usize) {
    let words = |s: &str| -> Vec<String> {
        s.to_lowercase().replace(['\u{2019}', '\''], "").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| match w { "mr" => "mister".into(), w => w.to_string() }).collect()
    };
    let (a, b) = (words(right), words(said));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = (before + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], here);
        }
    }
    (row[b.len()], a.len())
}

#[test]
fn words_are_counted_as_a_person_would() {
    assert_eq!(errors("NOR IS MISTER QUILTER'S MANNER", "Nor is Mr. Quilter\u{2019}s manner."), (0, 5));
    assert_eq!(errors("ONE TWO THREE", "one three four"), (2, 3));
    assert_eq!(errors("ONE", ""), (1, 1));
}

fn samples(p: &std::path::Path) -> Vec<f32> {
    let bytes = std::fs::read(p).unwrap();
    let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
    bytes[at..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect()
}

#[test]
#[ignore = "a measuring tool: COMMONTY_WAV_DIR, COMMONTY_FIRST_USE_DIR"]
fn from_the_last_word_to_the_text() {
    let dir = std::path::PathBuf::from(std::env::var("COMMONTY_FIRST_USE_DIR").expect("COMMONTY_FIRST_USE_DIR"));
    let wavs = std::path::PathBuf::from(std::env::var("COMMONTY_WAV_DIR").expect("COMMONTY_WAV_DIR"));
    let only = std::env::var("COMMONTY_WAV_ONLY").unwrap_or_default();
    let sounds = std::env::var("COMMONTY_SOUND").unwrap_or("clean".into());
    let mut names: Vec<_> = std::fs::read_dir(&wavs).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "wav") && p.to_string_lossy().contains(&only)).collect();
    names.sort();
    let source = Arc::new(Spoken { pcm: Mutex::default(), said: Arc::default() });
    let r = Recorder::new(source.clone());
    r.supervise(&dir, Arc::new(|| std::process::Command::new(env!("CARGO_BIN_EXE_commonty-voice-worker"))));
    let (account, device, vocab) = (Account::default(), Device::default(), Vocabulary::default());
    let say = |pcm: Vec<f32>| {
        *source.pcm.lock().unwrap() = Arc::new(pcm);
        r.start(Kind::Dictation, None).unwrap();
        while !source.said.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let t = Instant::now();
        let ctx = Context { account: &account, device: &device, vocab: &vocab, device_name: "speed", app: Some("gedit"), id: "s", title: "t", now: 1, notes: &[] };
        let Finished::Dictation(d) = r.stop(&dir, &ctx).unwrap() else { panic!("not a dictation") };
        (t.elapsed().as_secs_f32(), d.outcome.raw)
    };
    // once before it is measured: the models load meanwhile
    let (took, _) = say(to_the_last_word(samples(&names[0])));
    println!("LOADED\t{took:.2}");
    for name in sounds.split(',') {
        let sound = Sound::named(name);
        // by length, to the nearest five seconds
        let mut of: std::collections::BTreeMap<u32, (Vec<f32>, usize, usize)> = Default::default();
        for (i, p) in names.iter().enumerate() {
            let pcm = to_the_last_word(samples(p));
            let seconds = pcm.len() as f32 / 16_000.0;
            let (took, raw) = say(sound.of(&pcm, &samples(&names[(i + names.len() / 2) % names.len()])));
            println!("RESULT\t{name}\t{}\t{seconds:.1}\t{took:.2}\t{raw}", p.file_stem().unwrap().to_string_lossy());
            let sum = of.entry((seconds / 5.0).round() as u32 * 5).or_default();
            sum.0.push(took);
            if let Ok(right) = std::fs::read_to_string(p.with_extension("txt")) {
                let (wrong, all) = errors(&right, &raw);
                sum.1 += wrong;
                sum.2 += all;
            }
        }
        for (seconds, (mut took, wrong, all)) in of {
            took.sort_by(f32::total_cmp);
            println!("SUMMARY\t{name}\t{seconds} s of speech, {} times\tmedian {:.2} s, longest {:.2} s\tword errors {wrong} of {all}", took.len(), (took[(took.len() - 1) / 2] + took[took.len() / 2]) / 2.0, took[took.len() - 1]);
        }
    }
}
