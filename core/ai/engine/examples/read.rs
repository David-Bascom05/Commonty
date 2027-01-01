//! Reads the text in pictures: read <folder of the model> <picture.ppm>..., a line of JSON each
//! (the folder holds det/inference.onnx, rec/inference.onnx and rec/inference.yml, as published)
use commonty_ai_engine::reading::{open, Files};
use commonty_ai_reading::{reader::Look, Picture};
use std::time::Instant;

/// A plain P6 picture
fn ppm(bytes: &[u8]) -> Option<(usize, usize, &[u8])> {
    let mut at = 0;
    let mut word = || {
        let from = at;
        at += bytes[from..].iter().position(u8::is_ascii_whitespace)? + 1;
        std::str::from_utf8(&bytes[from..at - 1]).ok()
    };
    let (kind, w, h, _) = (word()?, word()?.parse().ok()?, word()?.parse().ok()?, word()?);
    (kind == "P6").then(|| (w, h, &bytes[at..]))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let at = |f: &str| std::path::Path::new(&args[0]).join(f);
    let threads = std::env::var("THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(4);
    let (finds, reads, letters) = (at("det/inference.onnx"), at("rec/inference.onnx"), at("rec/inference.yml"));
    let started = Instant::now();
    let mut reader = open(&Files { finds: &finds, reads: &reads, letters: &letters }, threads, &Default::default()).expect("the model");
    eprintln!("opened in {:?}", started.elapsed());
    for path in &args[1..] {
        let bytes = std::fs::read(path).expect("the picture");
        let (w, h, rgb) = ppm(&bytes).expect("a P6 picture");
        let started = Instant::now();
        let text = reader.read(Picture::of(w, h, rgb).expect("whole"), Look::default()).expect("read").expect("not stopped");
        eprintln!("{path}: {} lines in {:?}", text.lines.len(), started.elapsed());
        let lines: Vec<String> = text.lines.iter().map(|l| format!("{{\"text\":{:?},\"sure\":{:.3},\"corners\":{:?}}}", l.text, l.sure, l.corners)).collect();
        println!("{{\"file\":{path:?},\"lines\":[{}]}}", lines.join(","));
    }
}
