//! The engine on a recording, at the speed it was spoken: what a person would
//! read, and when (docs/design/translator-app.md, Trying the engine alone).
//!   hear <models' folder> <sound: 16 kHz, one channel, 16 bit, raw> [en|zh: the reader's language]
//! The two libraries are found by name, so on LD_LIBRARY_PATH. Writes only
//! `translate.cache`, the GPU's own programs, beside the models
use commonty_translate::{Engine, Event, Lang, Talk};
use std::path::Path;
use std::time::{Duration, Instant};

// what the app's microphone hands over at a time: 40 ms
const PART: usize = 640;

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let (Some(folder), Some(sound)) = (args.get(1), args.get(2)) else {
        return Err("hear <models' folder> <16 kHz mono 16-bit raw sound> [en|zh]".into());
    };
    let (theirs, mine) = match args.get(3).map(String::as_str) {
        None | Some("en") => (Lang::Zh, Lang::En),
        Some("zh") => (Lang::En, Lang::Zh),
        Some(other) => return Err(format!("no language {other}")),
    };
    let sound = std::fs::read(sound).map_err(|e| format!("{sound}: {e}"))?;
    let sound: Vec<i16> = sound.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let from = Instant::now();
    let engine = Engine::load(Path::new(folder)).map_err(|e| format!("{e} ({e:?})"))?;
    println!("loaded in {:.1} s", from.elapsed().as_secs_f32());
    let events = engine
        .start(Talk { theirs, mine, listen_only: false }, &|work| {
            std::thread::spawn(work);
            true
        })
        .map_err(|e| e.to_string())?;
    let from = Instant::now();
    std::thread::scope(|s| {
        s.spawn(|| {
            for (n, part) in sound.chunks(PART).enumerate() {
                let due = Duration::from_millis(40 * (n as u64 + 1));
                std::thread::sleep(due.saturating_sub(from.elapsed()));
                engine.feed(part);
            }
            println!("{:7.2}  the sound is over", from.elapsed().as_secs_f32());
            engine.stop();
        });
        // solid | still open; the delay is of words that just became final
        for event in events {
            let at = from.elapsed().as_secs_f32();
            match event {
                Event::Heard { line, solid, open, .. } => println!("{at:7.2}  {line} heard  {solid} | {open}"),
                Event::Translated { line, solid, open, after_ms: 0, .. } => println!("{at:7.2}  {line} means  {solid} | {open}"),
                Event::Translated { line, solid, open, after_ms, .. } => println!("{at:7.2}  {line} means  {solid} | {open}  (final after {after_ms} ms)"),
                Event::Done { line } => println!("{at:7.2}  {line} over"),
                Event::Noisy { on } => println!("{at:7.2}  noisy: {on}"),
                Event::Behind { ms, lost_ms } => println!("{at:7.2}  behind {ms} ms, lost {lost_ms} ms"),
                Event::Failed { error, .. } => println!("{at:7.2}  failed: {error:?}"),
            }
        }
    });
    engine.unload();
    Ok(())
}
