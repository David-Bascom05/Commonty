//! Recognition on the CPU with the pinned small model (docs/design/dictation.md, Models).
use commonty_ai_engine::{Error, SAMPLE_RATE, Whisper};
mod common;
use common::{jfk, whisper_model as model, words};

#[test]
fn recognises_a_known_sentence_with_ordered_timestamps() {
    let mut w = Whisper::open(&model(), false).unwrap();
    let pcm = jfk();
    let r = w.transcribe(&pcm, Some("en"), 4).unwrap();
    let text = words(&r.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "));
    assert!(text.contains("ask not what your country can do for you"), "got: {text}");
    assert_eq!(r.language, "en");
    let secs = pcm.len() as u64 * 1000 / SAMPLE_RATE as u64;
    let mut last = 0;
    for s in &r.segments {
        assert!(s.start_ms >= last && s.end_ms >= s.start_ms && s.end_ms <= secs + 1000, "{s:?}");
        last = s.start_ms;
    }
}

#[test]
fn silence_has_no_words_and_bad_input_is_refused() {
    let mut w = Whisper::open(&model(), false).unwrap();
    let r = w.transcribe(&vec![0.0f32; SAMPLE_RATE * 2], Some("en"), 4).unwrap();
    let text = words(&r.segments.iter().map(|s| s.text.as_str()).collect::<String>());
    assert!(text.trim().len() < 12, "silence produced: {text}");
    assert_eq!(w.transcribe(&[], Some("en"), 4).err(), Some(Error::Audio));
    assert_eq!(w.transcribe(&[0.0; 100], Some("en\0x"), 4).err(), Some(Error::Language));
    assert_eq!(w.transcribe(&[0.0; 100], Some("../../x"), 4).err(), Some(Error::Language));
}
