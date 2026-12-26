//! A recording to the text that is typed: recognised by the engine, cleaned
//! by the engine's chat model behind the guard, as Dictation runs it.
//! The small test model may or may not pass the guard; either way the
//! sentence must come out, and a failed guard must say so.
use commonty_ai_engine::Ggml;
use commonty_ai_runtime::backend::{Backend, Event, Flow, Job, Limits, LoadSpec};
use commonty_voice::pipeline::{Mode, Note, process};
use commonty_voice::vocab::Vocabulary;
mod common;
use common::{chat_model, jfk, whisper_model, words};

fn spec(context: u32) -> LoadSpec {
    LoadSpec { sha256: "t".into(), context, slots: 1, gpu_layers: Some(0), cpu_moe: 0, threads: 4 }
}

#[test]
fn a_recording_becomes_typed_text_through_both_models() {
    let ears = Ggml::new();
    ears.load(&spec(0), &whisper_model(), None).unwrap();
    let brain = Ggml::new();
    brain.load(&spec(2048), &chat_model(), None).unwrap();

    let mut raw = String::new();
    ears.run(&Job::Transcribe { pcm: jfk(), languages: vec!["en".into()], context: vec![], so_far: false, tell: false }, &mut |e| {
        if let Event::Segment { text, .. } = e {
            raw.push_str(&text);
            raw.push(' ');
        }
        Flow::Go
    })
    .unwrap();

    let mut cleaner = |messages: &[commonty_ai_runtime::backend::Message]| {
        let job = Job::Generate { messages: messages.to_vec(), tools: vec![], limits: Limits { max_output: 200, ..Limits::default() }, slot: None };
        let mut answer = String::new();
        brain.run(&job, &mut |e| {
            if let Event::Text { text } = e { answer.push_str(&text) }
            Flow::Go
        })
        .ok()?;
        Some(answer)
    };
    let out = process(&raw, Mode::Clean, &Vocabulary::default(), Some(&mut cleaner));
    assert!(words(&out.text).contains("ask not what your country can do for you"), "typed: {:?}", out.text);
    match out.note {
        None => {}
        Some(Note::CleanedLookedWrong(_)) => assert!(words(&out.text).contains("ask not what your country")),
        Some(other) => panic!("{other:?}"),
    }

    // raw mode never asks the model
    let raw_out = process(&raw, Mode::Raw, &Vocabulary::default(), None);
    assert_eq!(raw_out.text.trim(), raw.trim());
}
