use commonty_movies_core::subtitles::{mkv_text, parse_text, vtt, Cue};
use proptest::prelude::*;

#[test]
fn srt_becomes_webvtt() {
    let srt = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>Hello</i> there\r\n{\\an8}second line\r\n\r\n2\r\n00:01:02,000 --> 00:01:04,250\r\nA --> B\r\n\r\nbroken\r\nnot a cue\r\n";
    let cues = parse_text(srt.as_bytes());
    assert_eq!(cues, [
        Cue { start_ms: 1500, end_ms: 3000, text: "Hello there\nsecond line".into() },
        Cue { start_ms: 62_000, end_ms: 64_250, text: "A --> B".into() },
    ]);
    let out = vtt(&cues);
    assert!(out.starts_with("WEBVTT\n\n00:00:01.500 --> 00:00:03.000\nHello there\nsecond line\n\n"), "{out}");
    assert!(!out.contains("A --> B"), "an arrow in the text never ends a cue");
}

#[test]
fn webvtt_reads_with_its_settings() {
    let v = "WEBVTT\n\n00:05.000 --> 00:06.000 align:start\nshort form\n\nNOTE a comment\n\n01:00:00.000 --> 01:00:01.000\nan hour in\n";
    let cues = parse_text(v.as_bytes());
    assert_eq!(cues.len(), 2);
    assert_eq!((cues[0].start_ms, cues[1].start_ms), (5000, 3_600_000));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]
    #[test]
    fn any_text_never_panics(b in proptest::collection::vec(any::<u8>(), 0..2048)) {
        let cues = parse_text(&b);
        let out = vtt(&cues);
        prop_assert!(out.starts_with("WEBVTT"));
        let _ = mkv_text(&b);
    }
}
