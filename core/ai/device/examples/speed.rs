//! How fast a model answers on this computer: loaded, to the first word, and
//! words a second. On the graphics card with `--features vulkan`:
//!   cargo run --release -p commonty-ai-device --features vulkan --example speed -- <file.gguf> [threads]
use commonty_ai_engine::Ggml;
use commonty_ai_runtime::backend::{Backend, Event, Flow, Job, Limits, LoadSpec, Message, Role};
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("a model's file");
    let gpu = commonty_ai_engine::gpu();
    println!("graphics card: {}", gpu.as_ref().map_or("none", |g| g.0.as_str()));
    let engine = Ggml::new();
    let began = Instant::now();
    let layers = if gpu.is_some() { 999 } else { 0 };
    let threads = std::env::args().nth(2).map_or_else(commonty_ai_device::models::cores, |n| n.parse().expect("a number of threads"));
    let spec = LoadSpec { sha256: String::new(), context: 8_192, slots: 1, gpu_layers: Some(layers), cpu_moe: 0, threads };
    engine.load(&spec, path.as_ref(), None).expect("the model loads");
    println!("loaded in {:.1} s", began.elapsed().as_secs_f32());
    let ask = |text: &str, most| Job::Generate { messages: vec![Message::text(Role::User, text)], tools: vec![], limits: Limits { max_output: most, ..Limits::default() }, slot: None };
    // about a page: 500 words
    let page = include_str!("../../../../docs/design/ai.md");
    let page = page.split_whitespace().take(500).collect::<Vec<_>>().join(" ");
    let long = format!("{page}\n\nSay in three sentences what this text is about.");
    for (what, text) in [("a short question", "How do I descale a kettle?"), ("a page of text", long.as_str())] {
        let (began, mut first, mut all) = (Instant::now(), None, String::new());
        engine
            .run(&ask(text, 120), &mut |e| {
                if let Event::Text { text } = e {
                    if !text.trim().is_empty() {
                        first.get_or_insert_with(|| began.elapsed());
                    }
                    all.push_str(&text);
                }
                Flow::Go
            })
            .expect("an answer");
        let (first, whole) = (first.unwrap_or_default().as_secs_f32(), began.elapsed().as_secs_f32());
        println!("{what}, {} words: first word after {first:.2} s, {:.1} words a second", text.split_whitespace().count(), all.split_whitespace().count() as f32 / (whole - first));
    }
}
