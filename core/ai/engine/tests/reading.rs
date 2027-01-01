//! Text in pictures: PP-OCRv6 small on this engine says what it says in the runtime it was published for (ONNX Runtime;
//! `data/reading.txt` holds its answers), and a made-up page is read whole
mod common;
use commonty_ai_engine::any::Net;
use commonty_ai_engine::reading::{open, Files};
use commonty_ai_reading::{reader::Look, Picture, Text};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

#[test]
fn the_networks_say_what_the_original_says() {
    let [finds, reads, _] = common::reading_model();
    let said: Vec<(&str, usize, f32)> = include_str!("data/reading.txt")
        .lines()
        .map(|l| {
            let mut w = l.split(' ');
            (w.next().unwrap(), w.next().unwrap().parse().unwrap(), w.next().unwrap().parse().unwrap())
        })
        .collect();
    for (which, path, high, wide) in [("det", finds, 320, 480), ("rec", reads, 48, 416)] {
        let input: Vec<f32> = (0..3 * high * wide).map(|i| ((i * 7919) % 257) as f32 / 128.0 - 1.0).collect();
        let mut net = Net::open(&path, 2, Arc::default()).unwrap();
        // what it keeps of a first run must not change the second
        for _ in 0..2 {
            let out = net.run([1, 3, high, wide], &input).unwrap().unwrap();
            let mut seen = 0;
            for (_, at, v) in said.iter().filter(|s| s.0 == which) {
                assert!((out.data[*at] - v).abs() < 2e-4, "{which} at {at}: {} and not {v}", out.data[*at]);
                seen += 1;
            }
            assert!(seen > 100);
        }
    }
}

fn read(hurry: &Arc<AtomicI32>) -> Option<Text> {
    let [finds, reads, letters] = common::reading_model();
    let mut png = png::Decoder::new(std::io::Cursor::new(include_bytes!("data/page.png")));
    png.set_transformations(png::Transformations::EXPAND);
    let mut png = png.read_info().unwrap();
    let mut rgb = vec![0; png.output_buffer_size().unwrap()];
    let info = png.next_frame(&mut rgb).unwrap();
    let mut reader = open(&Files { finds: &finds, reads: &reads, letters: &letters }, 2, hurry).unwrap();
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
    let hurry = Arc::new(AtomicI32::new(0));
    hurry.store(1, Ordering::SeqCst);
    assert_eq!(read(&hurry), None);
}
