//! Text in pictures: a made-up page is read whole by PP-OCRv6 small on this engine (that its networks say what they say in the
//! runtime they were published for is in tests/net.rs)
mod common;
use commonty_ai_engine::reading::{open, Files};
use commonty_ai_reading::{reader::Look, Picture, Text};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn read(stop: &Arc<AtomicBool>) -> Option<Text> {
    let [finds, reads, letters] = common::reading_model().map(|p| std::fs::read(p).unwrap());
    let mut png = png::Decoder::new(std::io::Cursor::new(include_bytes!("data/page.png")));
    png.set_transformations(png::Transformations::EXPAND);
    let mut png = png.read_info().unwrap();
    let mut rgb = vec![0; png.output_buffer_size().unwrap()];
    let info = png.next_frame(&mut rgb).unwrap();
    let mut reader = open(&Files { finds: &finds, reads: &reads, letters: &letters }, 2, stop).unwrap();
    reader.read(Picture::of(info.width as usize, info.height as usize, &rgb).unwrap(), Look::default()).unwrap()
}

#[test]
fn a_page_is_read_also_on_its_side_and_upside_down() {
    let text = read(&Arc::default()).unwrap();
    let mut lines: Vec<&str> = text.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(lines[..4], ["Green Lane Bakery", "14 March 2026, 18:30", "Call 555-010-4477", "河滨公园禁止骑车"]);
    lines.sort_unstable();
    for one in ["on its side", "upside down"] {
        assert!(lines.binary_search(&one).is_ok(), "{one}: {lines:?}");
    }
}

#[test]
fn what_is_read_ends_at_once_when_something_else_is_wanted() {
    let stop = Arc::new(AtomicBool::new(false));
    stop.store(true, Ordering::SeqCst);
    assert_eq!(read(&stop), None);
}
