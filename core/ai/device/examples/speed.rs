//! How fast a model answers on this computer: loaded, to the first word, and
//! words a second, in a process of its own as in the app. On the graphics card with `--features vulkan`:
//!   cargo run --release -p commonty-ai-device --features vulkan --example speed -- <file.gguf>
use commonty_ai_device::worker::{serve, this_program, Worker, FLAG};
use commonty_ai_runtime::backend::{Event, Flow, Job, Limits, Message, Role};
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("a model's file");
    if path == FLAG {
        std::process::exit(serve());
    }
    let engine = Worker::new(this_program());
    let turn = engine.turn();
    let gpu = turn.hardware().expect("the engine starts").gpu;
    println!("graphics card: {}", gpu.as_ref().map_or("none", |g| g.0.as_str()));
    let began = Instant::now();
    turn.load("", path.as_ref(), true).expect("the model loads");
    println!("loaded in {:.1} s", began.elapsed().as_secs_f32());
    let ask = |text: &str, most| Job::Generate { messages: vec![Message::text(Role::User, text)], tools: vec![], limits: Limits { max_output: most, ..Limits::default() }, slot: None, shape: None, start: false };
    // about a page: 500 words
    let page = include_str!("../../../../docs/design/ai.md");
    let page = page.split_whitespace().take(500).collect::<Vec<_>>().join(" ");
    let long = format!("{page}\n\nSay in three sentences what this text is about.");
    for (what, text) in [("a short question", "How do I descale a kettle?"), ("a page of text", long.as_str())] {
        let (began, mut first, mut all) = (Instant::now(), None, String::new());
        let mut said = |e| {
            if let Event::Text { text } = e {
                if !text.trim().is_empty() {
                    first.get_or_insert_with(|| began.elapsed());
                }
                all.push_str(&text);
            }
            Flow::Go
        };
        turn.run(&ask(text, 120), &mut said).expect("an answer");
        let (first, whole) = (first.unwrap_or_default().as_secs_f32(), began.elapsed().as_secs_f32());
        println!("{what}, {} words: first word after {first:.2} s, {:.1} words a second", text.split_whitespace().count(), all.split_whitespace().count() as f32 / (whole - first));
    }
    // pasted, read while the question is typed, and sent when that is done
    let Job::Generate { messages, limits, .. } = ask(&page, 120) else { return };
    let began = Instant::now();
    turn.run(&Job::Read { messages, limits }, &mut |_| Flow::Go).expect("read");
    println!("the page read ahead: {:.1} s", began.elapsed().as_secs_f32());
    let (began, mut first) = (Instant::now(), None);
    turn.run(&ask(&long, 120), &mut |e| {
        if matches!(e, Event::Text { .. }) {
            first.get_or_insert_with(|| began.elapsed());
        }
        Flow::Go
    })
    .expect("an answer");
    println!("then sent: first word after {:.2} s", first.unwrap_or_default().as_secs_f32());
}
