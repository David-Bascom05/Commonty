//! How quickly and how well a box's model answers as Monty on this computer,
//! asked as the app asks a box, with the places, tours and actions the app has:
//!   cargo run --release -p commonty-ai-box --example monty -- <file.gguf> [every nth case of tests/monty/eval]
use commonty_ai_device::models;
use commonty_ai_engine::Ggml;
use commonty_ai_runtime::backend::{Backend, Event, Flow, LoadSpec};
use commonty_monty::backend::{Generate, GenerateError, GenerateRequest, Generation};
use commonty_monty::decide::{decide, Input, Outcome, Settings};
use commonty_monty::decision::Decision;
use commonty_monty::extras::{Extras, NoReference};
use commonty_monty::route::Route;
use commonty_monty::types::{AppState, Registry};
use std::cell::Cell;
use std::time::{Duration, Instant};

struct Box_ {
    engine: Ggml,
    first: Cell<Duration>,
    read: Cell<u32>,
}

impl Generate for Box_ {
    fn generate(&self, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
        let ask = commonty_monty::backend::ask(r).to_string();
        let job = commonty_ai_box::ask::job(ask.as_bytes(), 1.0, 1.0).map_err(|e| GenerateError::Failed(e.into()))?;
        let (began, mut text, mut choices) = (Instant::now(), String::new(), vec![]);
        self.first.set(Duration::ZERO);
        let done = self
            .engine
            .run(&job, &mut |e| {
                match e {
                    Event::Text { text: t } if !t.is_empty() => {
                        text += &t;
                        // an answer's first word
                        if self.first.get().is_zero() {
                            self.first.set(began.elapsed());
                        }
                        said(&t);
                    }
                    Event::Choice { options } => choices.push(commonty_monty::backend::choice(options)),
                    _ => {}
                }
                Flow::Go
            })
            .map_err(|e| GenerateError::Failed(e.to_string()))?;
        self.read.set(done.usage.prompt);
        Ok(Generation { text, choices, prompt_tokens: done.usage.prompt as usize, output_tokens: done.usage.output as usize })
    }
}

fn what(o: &Outcome) -> String {
    let one = |d: &Decision| match d {
        Decision::Go { target, .. } => target.place.clone(),
        Decision::Run { routine, .. } => routine.clone(),
        Decision::Do { action, args, .. } => format!("{action} {args:?}"),
        d => format!("{d:?}"),
    };
    match o {
        Outcome::Decided { decision, .. } => one(decision),
        Outcome::Buttons { options, .. } => options.iter().map(one).collect::<Vec<_>>().join(" | "),
        o => format!("{o:?}"),
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let every: usize = args.get(2).map_or(20, |n| n.parse().expect("a number"));
    let live = commonty_monty_all::live().expect("the registry");
    let mut reg: Registry = commonty_monty::adapt::registry(&live.available(&commonty_monty_all::space()));
    // what the panel can do now
    reg.places.retain(|p| live.manifests().iter().flat_map(|m| &m.places).any(|q| q.id == p.id && q.params.is_empty()) && !["passwords.trash", "passwords.generator"].contains(&p.id.as_str()));
    reg.routines.clear();
    reg.actions.clear();
    let mut b = Box_ { engine: Ggml::new(), first: Cell::default(), read: Cell::default() };
    let began = Instant::now();
    let spec = LoadSpec { sha256: String::new(), context: 8_192, slots: 1, gpu_layers: Some(0), cpu_moe: 0, threads: models::cores() };
    b.engine.load(&spec, args[1].as_ref(), None).expect("the model loads");
    println!("loaded in {:.1} s", began.elapsed().as_secs_f32());
    let settings = Settings::on_a_box();
    let state = AppState { app: "files".into(), place: "files.home".into(), title: "files".into(), ..Default::default() };
    let ask = |b: &Box_, message: &str| {
        let i = Input { registry: &reg, state: &state, shortlist: &[], memory: &[], history: &[], routine: None, message, allowed_tools: &[], seed: 7, today: 1, roll: 1 };
        let began = Instant::now();
        let o = decide(b, Route::OwnBox, &settings, &mut Extras::new(), &NoReference, &i, &mut |_| true);
        (o, b.first.get().as_secs_f32(), began.elapsed().as_secs_f32())
    };
    let (_, first, _) = ask(&b, "hi");
    println!("the start read, and the first word of the first answer: {first:.1} s; {} tokens in all", b.read.get());
    // as after five quiet minutes: the model let go, what it read of the start kept
    let kept = b.engine.take_start().expect("a start");
    b.engine = Ggml::new();
    let began = Instant::now();
    b.engine.load(&spec, args[1].as_ref(), None).expect("the model loads");
    b.engine.give_start(&kept);
    let (_, first, whole) = ask(&b, "hi");
    println!("let go, and asked again: {:.1} s to the first word; {} MB kept", began.elapsed().as_secs_f32() - whole + first, kept.len() / 1_000_000);
    let mut words = vec![];
    for m in ["How do I boil an egg?", "What can you do?", "Write a short birthday note for my sister Anna.", "Was ist die Hauptstadt von Australien?", "Was ist die Hauptstadt von Kanada?", "Wie hoch ist der Mont Blanc?", "What is the capital of Australia?", "Quelle est la capitale de la Suisse ?", "Wie lange kocht man Nudeln?", "¿Cuál es el río más largo de España?", "How many legs does a spider have?", "Schreib einen kurzen Gruß an meine Nachbarin.", "Combien de jours a une année bissextile ?", "do I have any unread mail?", "how do I share an album with my mum?", "what is on this page?"] {
        let (o, first, whole) = ask(&b, m);
        let said = what(&o);
        println!("{first:.2} s, {:.1} words a second: {m}\n    {said}", said.split_whitespace().count() as f32 / (whole - first));
        words.push(first);
    }
    // the cases about places and tours this app has, with nothing else to know
    let mut cases = vec![];
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tests/monty/eval");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect();
    files.sort();
    for f in files {
        for l in std::fs::read_to_string(f).unwrap().lines() {
            let c: serde_json::Value = serde_json::from_str(l).unwrap();
            let (e, bare) = (&c["expect"], ["history", "memory", "routine"].iter().all(|k| c[*k].is_null()));
            let id = e["p"].as_str().or(e["r"].as_str());
            let known = commonty_monty::short::EXAMPLES.iter().any(|x| x.0 == c["message"]);
            if let Some(id) = id.filter(|id| bare && !known && e["i"].is_null() && e["alt"].is_null() && (reg.place(id).is_some() || reg.routine(id).is_some())) {
                let also: Vec<String> = c["accept"].as_array().into_iter().flatten().filter_map(|a| a["p"].as_str().or(a["r"].as_str())).map(String::from).collect();
                cases.push((c["message"].as_str().unwrap().to_string(), id.to_string(), also));
            }
        }
    }
    let cases: Vec<_> = cases.into_iter().step_by(every).collect();
    let (mut right, mut offered, mut times) = (0, 0, vec![]);
    for (m, id, also) in &cases {
        let (o, _, whole) = ask(&b, m);
        let said = what(&o);
        let all: Vec<&str> = said.split(" | ").collect();
        if all.len() == 1 && (all[0] == id || also.iter().any(|a| a == all[0])) {
            right += 1;
        } else if all.contains(&id.as_str()) {
            offered += 1;
        } else {
            println!("    {m:?}: {said:.90}, not {id}");
        }
        times.push(whole);
    }
    println!("{} cases: {right} right, {offered} offered as a button; {:.2} s to a decision", cases.len(), median(times));
    println!("first word of an answer: {:.2} s", median(words));
}
