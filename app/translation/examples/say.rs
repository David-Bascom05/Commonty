//! The translation every app has, on this computer with the real model, and
//! how long it takes: `say <folder> <language> <text>...`. The folder holds
//! `models/translate.gguf`; each text is translated twice
use commonty_app_translation::{pack, Host, Translation};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Threads;

impl Host for Threads {
    fn metered(&self) -> bool {
        false
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::spawn(work);
        true
    }
    fn language(&self) -> String {
        "en".into()
    }
    fn free(&self) -> Option<u64> {
        None
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // started by itself, as the app is: the engine's process
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|a| a == commonty_ai_device::worker::FLAG) {
        std::process::exit(commonty_ai_device::worker::serve());
    }
    let [folder, to, texts @ ..] = &args[..] else { return Err("say <folder> <language> <text>...".into()) };
    let t = Arc::new(Translation::new(folder.into(), pack(None), Box::new(Threads), Duration::from_secs(60)));
    for text in texts.iter().flat_map(|t| [t, t]) {
        let (began, mut first) = (Instant::now(), None);
        let said = t.translate(text, Some(to), None, &mut |_| {
            first.get_or_insert(began.elapsed());
            true
        })?;
        println!("{:.2} s to the first word, {:.2} s in all: {said}", first.unwrap_or_default().as_secs_f32(), began.elapsed().as_secs_f32());
    }
    println!("{:?}", t.lines(texts, Some(to), None)?);
    t.over();
    Ok(())
}
