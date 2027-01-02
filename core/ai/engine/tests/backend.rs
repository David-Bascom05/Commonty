//! The engine through the runtime's backend interface, as the scheduler uses it.
use commonty_ai_engine::Ggml;
use commonty_ai_runtime::backend::{Backend, Error, Event, Finish, Flow, Job, Limits, LoadSpec, Message, Role};
mod common;
use common::{chat_model, jfk, whisper_model, words};

fn spec(sha: &str, context: u32) -> LoadSpec {
    LoadSpec { sha256: sha.into(), context, slots: 1, gpu_layers: Some(0), cpu_moe: 0, threads: 4 }
}

fn transcribe(pcm: Vec<f32>) -> Job {
    Job::Transcribe { pcm, languages: vec!["en".into()], context: vec![] }
}

#[test]
fn transcribes_when_a_whisper_model_is_loaded_and_chats_when_a_chat_model_is() {
    let b = Ggml::new();
    assert_eq!(b.run(&transcribe(jfk()), &mut |_| Flow::Go).err(), Some(Error::NotLoaded));

    b.load(&spec("w", 0), &whisper_model(), None).unwrap();
    assert_eq!(b.describe().model.as_deref(), Some("w"));
    let mut text = String::new();
    let done = b
        .run(&transcribe(jfk()), &mut |e| {
            if let Event::Segment { start, end, text: t, lang } = e {
                assert!(end >= start);
                assert_eq!(lang.as_deref(), Some("en"));
                text.push_str(&t);
                text.push(' ');
            }
            Flow::Go
        })
        .unwrap();
    assert!(words(&text).contains("ask not what your country can do for you"), "{text}");
    assert_eq!(done.finish, Finish::Stop);
    let chat = Job::Generate { messages: vec![Message::text(Role::User, "hi")], tools: vec![], limits: Limits::default(), slot: None, shape: None, start: false };
    assert!(matches!(b.run(&chat, &mut |_| Flow::Go), Err(Error::Unsupported(_))));

    // the caller can stop a transcription after its first segment
    let mut seen = 0;
    let done = b.run(&transcribe(jfk()), &mut |_| { seen += 1; Flow::Stop }).unwrap();
    assert_eq!((seen, done.finish), (1, Finish::Stopped));

    b.load(&spec("c", 1024), &chat_model(), None).unwrap();
    let mut answer = String::new();
    let job = Job::Generate {
        messages: vec![Message::text(Role::System, "You answer briefly."), Message::text(Role::User, "Say hello.")],
        tools: vec![],
        limits: Limits { max_output: 16, ..Limits::default() },
        slot: None,
            shape: None,
            start: false,
        };
    b.run(&job, &mut |e| {
        if let Event::Text { text } = e { answer.push_str(&text) }
        Flow::Go
    })
    .unwrap();
    assert!(!answer.trim().is_empty());
    assert!(matches!(b.run(&transcribe(jfk()), &mut |_| Flow::Go), Err(Error::Unsupported(_))));
    assert!(matches!(b.run(&Job::Embed { texts: vec![] }, &mut |_| Flow::Go), Err(Error::Unsupported(_))));

    b.unload();
    assert_eq!(b.describe().model, None);
    assert_eq!(b.run(&job, &mut |_| Flow::Go).err(), Some(Error::NotLoaded));
}

#[test]
fn files_that_are_not_models_are_refused_at_load() {
    let b = Ggml::new();
    let d = std::env::temp_dir().join(format!("ce-notmodel-{}", std::process::id()));
    std::fs::write(&d, b"this is some text, not a model").unwrap();
    assert!(matches!(b.load(&spec("x", 0), &d, None), Err(Error::Engine(_))));
    // with an audio part it is the speech model that is asked for, and a file that is not one is refused the same way
    assert!(matches!(b.load(&spec("x", 0), &d, Some(&d)), Err(Error::Engine(_))));
    assert!(matches!(b.load(&spec("x", 0), std::path::Path::new("/nonexistent"), None), Err(Error::Engine(_))));
    std::fs::remove_file(&d).unwrap();
    assert_eq!(b.describe().model, None);
}
