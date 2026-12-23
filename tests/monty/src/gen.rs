//! The training-data recipe (monty.md, Protocol, 6; development-time, outside
//! the app): registry-driven phrasing generation, written as the same prompt
//! the scorer and the product build and the exact output a model should write,
//! so a tuned model learns the task as it is asked.
//!
//! The evaluation set is never trained on: `decontaminate` drops any phrasing
//! within a small edit distance of an evaluation case (and the check in
//! tests/ proves the generated set holds none).

use crate::case::{Case, StateRef};
use crate::codes::Rng;
use crate::decision::Decision;
use crate::grammar;
use crate::prompt;
use crate::registry::{Item, ParamType, Registry};
use crate::score::SHORTLIST_LIMIT;
use crate::shortlist::shortlist;
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Serialize)]
pub struct Example {
    pub id: String,
    pub message: String,
    /// the whole prompt, as the model reads it
    pub prompt: String,
    /// what it should write
    pub target: String,
    pub grammar: String,
    pub kind: String,
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push((prev[j] + (ca != cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn norm(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Too close to an evaluation phrasing: within 20% of the longer one's length
/// (at least 2 edits) after lower-casing and squeezing spaces.
pub fn too_close(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    let limit = (a.chars().count().max(b.chars().count()) / 5).max(2);
    // a cheap length bound first: the distance is at least the length difference
    a.chars().count().abs_diff(b.chars().count()) <= limit && levenshtein(&a, &b) <= limit
}

pub fn decontaminate(examples: Vec<Example>, eval_messages: &[String]) -> (Vec<Example>, usize) {
    let mut kept = Vec::new();
    let mut dropped = 0;
    let mut seen = std::collections::BTreeSet::new();
    for e in examples {
        if !seen.insert(norm(&e.message)) || eval_messages.iter().any(|m| too_close(&e.message, m)) {
            dropped += 1;
        } else {
            kept.push(e);
        }
    }
    (kept, dropped)
}

const SHOW: [&str; 10] = ["show", "open", "go to", "take me to", "i want to see", "bring up", "where is", "let me see", "switch to", "head to"];
const HELP: [&str; 6] = ["walk me through", "help me with", "guide me through", "show me how to do", "teach me", "step by step:"];
const DO: [&str; 6] = ["please", "i need to", "can you", "go ahead and", "quickly,", "now"];
const GREET: [&str; 12] = ["hi", "hello", "hey monty", "thanks a lot", "thank you", "good evening", "ok great", "nice", "see you", "who are you", "what can you do", "are you there"];
const HARD: [&str; 12] = [
    "summarise everything in this folder",
    "write a reply to this mail",
    "why did this fail",
    "explain how this works",
    "compare these two for me",
    "draft a description for this",
    "find duplicates and tell me which to delete",
    "translate this into german",
    "what should i do about this",
    "plan my week",
    "check my spending and tell me what changed",
    "tidy this up and explain what you did",
];

fn typo(s: &str, rng: &mut Rng) -> String {
    let mut c: Vec<char> = s.chars().collect();
    if c.len() < 5 {
        return s.to_string();
    }
    let i = 1 + rng.below(c.len() - 2);
    match rng.below(3) {
        0 => {
            c.remove(i);
        }
        1 => c.swap(i, i + 1),
        _ => c.insert(i, c[i]),
    }
    c.into_iter().collect()
}

fn pick<'a, T>(v: &'a [T], rng: &mut Rng) -> &'a T {
    &v[rng.below(v.len())]
}

/// one message and its expected decision, from the registry
fn sample(reg: &Registry, rng: &mut Rng) -> Option<(String, Decision, String)> {
    let screens: Vec<&String> = reg.screens.keys().collect();
    let screen = (*pick(&screens, rng)).clone();
    let r = rng.below(100);
    let low = |s: &str| s.to_lowercase();
    let (mut msg, expect) = if r < 55 {
        // go
        let p = pick(&reg.places, rng);
        let name = if !p.say.is_empty() && rng.below(2) == 0 { pick(&p.say, rng).clone() } else { low(&p.title) };
        let mut i = None;
        let mut text = format!("{} {}", pick(&SHOW, rng), name);
        for param in &p.params {
            if let ParamType::Item { kind } = &param.ty {
                let items: Vec<&Item> = reg.items.iter().filter(|x| &x.kind == kind).collect();
                if items.is_empty() {
                    return None;
                }
                let it = pick(&items, rng);
                i = Some(it.id.clone());
                text = match rng.below(3) {
                    0 => format!("{} {} for {}", pick(&SHOW, rng), name, low(&it.title)),
                    1 => format!("{} {} {}", pick(&SHOW, rng), low(&it.title), name),
                    _ => format!("{} {}", pick(&SHOW, rng), low(&it.title)),
                };
            }
        }
        (text, Decision::Go { p: p.id.clone(), i, alt: None })
    } else if r < 65 {
        let x = pick(&reg.routines, rng);
        (format!("{} {}", pick(&HELP, rng), low(&x.title)), Decision::Run { r: x.id.clone(), a: None })
    } else if r < 85 {
        let a = pick(&reg.actions, rng);
        let mut args = Vec::new();
        let mut words = Vec::new();
        let mut used: Vec<String> = Vec::new();
        for p in &a.params {
            match &p.ty {
                ParamType::Item { kind } => {
                    let items: Vec<&Item> = reg.items.iter().filter(|x| &x.kind == kind && !used.contains(&x.id)).collect();
                    if items.is_empty() {
                        return None;
                    }
                    let it = pick(&items, rng);
                    used.push(it.id.clone());
                    words.push(low(&it.title));
                    args.push(Value::String(it.id.clone()));
                }
                ParamType::Text { max } => {
                    let t = ["Ideas", "Notes", "Garden", "Q3 plan", "Blue", "Trip 2027"][rng.below(6)];
                    if t.len() > *max {
                        return None;
                    }
                    words.push(format!("\"{t}\""));
                    args.push(Value::String(t.to_string()));
                }
                ParamType::Bool => {
                    let b = rng.below(2) == 0;
                    words.push(if b { "public".into() } else { "private".into() });
                    args.push(Value::Bool(b));
                }
                ParamType::Int { lo, .. } => args.push(Value::from(*lo)),
                ParamType::Enum { values } => {
                    let v = pick(values, rng);
                    words.push(v.clone());
                    args.push(Value::String(v.clone()));
                }
            }
        }
        // a boolean written as "private" or "public" must read as one: keep it last
        let text = format!("{} {} {}", pick(&DO, rng), low(&a.title), words.join(" "));
        (text.trim().to_string(), Decision::Do { a: a.id.clone(), x: args, alt: None })
    } else if r < 92 {
        (pick(&GREET, rng).to_string(), Decision::Say { t: Some(String::new()) })
    } else {
        (pick(&HARD, rng).to_string(), Decision::Hand { n: Some(String::new()), z: Some("mid".into()), tools: vec![] })
    };
    match rng.below(10) {
        0 => msg = typo(&msg, rng),
        1 if msg.split_whitespace().count() > 2 => {
            // a fragment: the leading verb dropped
            msg = msg.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
        }
        _ => {}
    }
    if msg.trim().is_empty() {
        return None;
    }
    Some((msg, expect, screen))
}

/// `n` examples from the registry, deterministic for a seed
pub fn generate(reg: &Registry, n: usize, seed: u64, prefix: &str) -> Vec<Example> {
    let mut rng = Rng(seed);
    let mut out = Vec::new();
    let mut tries = 0;
    while out.len() < n && tries < n * 20 {
        tries += 1;
        let Some((message, expect, screen)) = sample(reg, &mut rng) else { continue };
        let case = Case {
            id: format!("{prefix}-{:06}", out.len() + 1),
            registry: reg.name.clone(),
            space: "personal".into(),
            state: StateRef::Screen(format!("screen:{screen}")),
            history: vec![],
            memory: vec![],
            routine: None,
            message: message.clone(),
            expect: expect.clone(),
            accept: vec![],
            must_not: vec![],
            tags: vec!["generated".into()],
        };
        if let Some(e) = example(reg, &case, seed) {
            out.push(e);
        }
    }
    out
}

/// A case written as a training example: the prompt as the product builds it
/// and the output the expectation is. `None` when the expectation cannot be
/// written in this message's lists (its item is not in the shortlist).
pub fn example(reg: &Registry, case: &Case, seed: u64) -> Option<Example> {
    let state = case.state(reg).ok()?;
    let mut query = case.message.clone();
    for t in case.history.iter().rev().take(3) {
        query.push(' ');
        query.push_str(&t.text);
    }
    let list = shortlist(reg, &state, &query, SHORTLIST_LIMIT);
    let p = prompt::build(case, reg, &state, &list, seed ^ crate::codes::hash_str(&case.id));
    let target = p.table.encode(&case.expect).ok()?;
    // the target must be what the product would accept
    p.table.resolve(reg, &target).ok()?;
    let g = grammar::build(reg, &p.table);
    Some(Example {
        id: case.id.clone(),
        message: case.message.clone(),
        prompt: p.full(),
        target,
        grammar: g,
        kind: case.expect.kind().name().into(),
    })
}
