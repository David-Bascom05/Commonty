//! Text in pictures through the engine's own process, for real (docs/design/photos.md, Text in photos)
use commonty_ai_device::worker::{serve_to, TextFiles, Worker};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;
#[path = "../../engine/tests/common/mod.rs"]
mod common;
use common::{alone, as_engine, engine_out, reading_model};

/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(serve_to(&mut out));
    }
}

fn page() -> (usize, usize, Vec<u8>) {
    let i = image::load_from_memory(include_bytes!("../../engine/tests/data/page.png")).unwrap().to_rgb8();
    (i.width() as usize, i.height() as usize, i.into_raw())
}

fn ready() -> (Worker, TextFiles) {
    let [finds, reads, letters] = reading_model();
    let (w, files) = (Worker::new(Arc::new(as_engine)), TextFiles { finds, reads, letters });
    w.turn().reader(&files).unwrap();
    (w, files)
}

#[test]
fn a_picture_is_read_in_a_process_that_ends_when_it_is_told_to() {
    let _one = alone();
    let (w, h, rgb) = page();
    let none = Worker::new(Arc::new(as_engine));
    assert!(none.turn().read(w, h, &rgb, &|| true).is_err() && !none.running(), "a picture alone starts no process");
    let (worker, files) = ready();
    for _ in 0..2 {
        let text = worker.turn().read(w, h, &rgb, &|| true).unwrap().unwrap();
        assert!(text.joined().starts_with("Green Lane Bakery\n14 March 2026, 18:30"), "{}", text.joined());
    }
    // fewer bytes than the picture says: refused here, and the process is still in step
    assert!(worker.turn().read(w, h, &rgb[1..], &|| true).is_err());
    worker.turn().reader(&files).unwrap();
    assert!(worker.turn().read(w, h, &rgb, &|| true).unwrap().is_some());
    worker.end();
    assert!(!worker.running() && worker.turn().read(w, h, &rgb, &|| true).is_err());
}

#[test]
fn reading_gives_way_at_once_and_the_next_picture_is_read_whole() {
    let _one = alone();
    let (w, h, rgb) = page();
    let (worker, _) = ready();
    for after in [0, 1, 3, 10] {
        let asked = AtomicUsize::new(0);
        let wanted = std::cell::Cell::new(None);
        let go_on = || {
            let go = asked.fetch_add(1, Ordering::SeqCst) < after;
            if !go && wanted.get().is_none() {
                wanted.set(Some(Instant::now()));
            }
            go
        };
        let text = worker.turn().read(w, h, &rgb, &go_on).unwrap();
        let waited = wanted.get().map(|t| t.elapsed().as_millis());
        assert!(text.is_none() && waited.unwrap() < 500, "after {after}: {waited:?} ms");
        assert!(worker.turn().read(w, h, &rgb, &|| true).unwrap().is_some());
    }
}

// Threat: a file in the model's place that is broken ends no more than its own process
#[test]
fn a_broken_file_is_said_and_the_next_model_works() {
    let _one = alone();
    let (w, h, rgb) = page();
    let (worker, files) = ready();
    let broken = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("broken-{}", std::process::id()));
    std::fs::write(&broken, b"no model").unwrap();
    for bad in [TextFiles { finds: broken.clone(), ..files.clone() }, TextFiles { reads: broken.clone(), ..files.clone() }, TextFiles { letters: broken.clone(), ..files.clone() }] {
        assert!(worker.turn().reader(&bad).is_err());
    }
    worker.turn().reader(&files).unwrap();
    assert!(worker.turn().read(w, h, &rgb, &|| true).unwrap().is_some());
    std::fs::remove_file(broken).unwrap();
}
