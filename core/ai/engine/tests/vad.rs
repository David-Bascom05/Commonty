//! Voice activity detection with the pinned Silero model.
use commonty_ai_engine::{Error, SAMPLE_RATE, Vad, VadParams};
mod common;
use common::{jfk, vad_model};

#[test]
fn finds_the_speech_in_a_recording_and_none_in_silence() {
    let mut v = Vad::open(&vad_model(), 2).unwrap();
    let pcm = jfk();
    let secs = pcm.len() as f32 / SAMPLE_RATE as f32;
    let found = v.speech(&pcm, VadParams::default()).unwrap();
    assert!(!found.is_empty());
    let mut last_end = 0.0;
    for s in &found {
        assert!(s.start >= last_end && s.end > s.start && s.end <= secs + 0.5, "{s:?} of {secs}");
        last_end = s.end;
    }
    // most of the sample is the speech
    let spoken: f32 = found.iter().map(|s| s.end - s.start).sum();
    assert!(spoken > secs * 0.6, "{spoken} of {secs}");

    // two seconds of silence, then the speech, then silence: the speech is found after the lead-in
    let mut padded = vec![0.0f32; SAMPLE_RATE * 2];
    padded.extend_from_slice(&pcm);
    padded.extend(vec![0.0f32; SAMPLE_RATE * 2]);
    let found = v.speech(&padded, VadParams::default()).unwrap();
    assert!(found.first().unwrap().start > 1.5, "{found:?}");

    assert!(v.speech(&vec![0.0f32; SAMPLE_RATE * 3], VadParams::default()).unwrap().is_empty());
}

#[test]
fn bad_input_and_bad_models_are_refused() {
    assert_eq!(Vad::open(std::path::Path::new("/nonexistent.bin"), 1).err(), Some(Error::Model));
    let mut v = Vad::open(&vad_model(), 1).unwrap();
    assert_eq!(v.speech(&[], VadParams::default()).err(), Some(Error::Audio));
    assert_eq!(v.speech(&[0.0; 800], VadParams { threshold: 2.0, ..VadParams::default() }).err(), Some(Error::Audio));
}
