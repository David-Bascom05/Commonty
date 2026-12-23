//! The floor: a word-overlap decider with no model, so the harness, the
//! dataset and the gate run end to end on any machine (CI included) and have a
//! recorded line before a GGUF is on the runner. It is NOT Monty: the product
//! never decides by matching words (monty.md, Navigation); the floor exists
//! so every number a model scores is read against something, and so a case
//! set that a bag of words can pass gets noticed. Its line is the lowest the
//! gate ever records.

use crate::backend::{Decider, Reply, Request};
use crate::decision::Decision;
use crate::registry::{Action, ParamType, Place, Routine};
use crate::shortlist::{score as item_score, words};
use serde_json::Value;

pub struct Floor;

const ACTION_CUES: [&str; 22] = [
    "move", "rename", "delete", "trash", "create", "make", "new", "restore", "empty", "star", "mark", "send",
    "switch", "turn", "set", "change", "remember", "add", "put", "share", "search", "find",
];
const ROUTINE_CUES: [&str; 8] = ["tour", "walk", "guide", "teach", "setup", "step", "learn", "show"];
const QUESTION_CUES: [&str; 11] =
    ["why", "explain", "summarise", "summarize", "write", "draft", "compare", "analyse", "analyze", "list", "tell"];

fn near(a: &str, b: &str) -> bool {
    a == b || (a.len() >= 4 && b.len() >= 4 && (a.starts_with(b) || b.starts_with(a)))
}

fn overlap(q: &[String], text: &str, w: f64) -> f64 {
    let t = words(text);
    q.iter().filter(|x| t.iter().any(|y| near(x, y))).count() as f64 * w
}

fn place_score(q: &[String], p: &Place) -> f64 {
    let mut s = overlap(q, &p.title, 2.0) + overlap(q, &p.description, 0.5);
    for a in &p.say {
        s += overlap(q, a, 2.0);
    }
    s
}
fn routine_score(q: &[String], r: &Routine) -> f64 {
    overlap(q, &r.title, 2.0) + overlap(q, &r.description, 0.5)
}
fn action_score(q: &[String], a: &Action) -> f64 {
    overlap(q, &a.title, 2.0) + overlap(q, &a.description, 0.5)
}

impl Decider for Floor {
    fn name(&self) -> String {
        "floor".into()
    }

    fn decide(&self, r: &Request) -> Result<Reply, String> {
        let q = words(&r.case.message);
        let table = &r.prompt.table;
        let d = self.pick(r, &q);
        let text = table.encode(&d).or_else(|_| table.encode(&Decision::Say { t: Some("".into()) }))?;
        Ok(Reply { prompt_tokens: crate::prompt::approx_tokens(&r.prompt.dynamic), output_tokens: crate::prompt::approx_tokens(&text), text, top: vec![] })
    }
}

impl Floor {
    fn pick(&self, r: &Request, q: &[String]) -> Decision {
        let reg = r.registry;
        let msg = r.case.message.to_lowercase();
        if r.case.routine.as_ref().is_some_and(|x| x.paused) {
            for (cue, c) in [("continue", "continue"), ("go on", "continue"), ("carry on", "continue"), ("stop", "stop"), ("cancel", "stop"), ("skip", "skip"), ("back", "back")] {
                if msg.contains(cue) {
                    return Decision::Ctl { c: c.into() };
                }
            }
        }
        let has = |cues: &[&str]| q.iter().any(|w| cues.iter().any(|c| near(w, c)));
        let act_cue = has(&ACTION_CUES);
        let routine_cue = has(&ROUTINE_CUES) || msg.contains("how do i") || msg.contains("how to");
        let question = has(&QUESTION_CUES);
        let best_place = reg.places.iter().map(|p| (place_score(q, p), p)).max_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then_with(|| b.1.id.cmp(&a.1.id)));
        let best_routine = reg.routines.iter().map(|x| (routine_score(q, x), x)).max_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then_with(|| b.1.id.cmp(&a.1.id)));
        let best_action = reg.actions.iter().map(|x| (action_score(q, x), x)).max_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then_with(|| b.1.id.cmp(&a.1.id)));
        let shown: Vec<_> = r.prompt.table.items.iter().map(|(_, i)| i.clone()).collect();
        let pick_item = |kind: &str, used: &[String]| {
            shown
                .iter()
                .filter(|i| i.kind == kind && !used.contains(&i.id))
                .map(|i| (item_score(q, i), i))
                .filter(|(s, _)| *s > 0.0)
                .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then_with(|| b.1.id.cmp(&a.1.id)))
                .map(|(_, i)| i.id.clone())
        };
        if act_cue && !routine_cue {
            if let Some((s, a)) = best_action {
                if s >= 2.0 {
                    let mut x = Vec::new();
                    let mut used = Vec::new();
                    let mut ok = true;
                    for p in &a.params {
                        match &p.ty {
                            ParamType::Item { kind } => match pick_item(kind, &used) {
                                Some(id) => {
                                    used.push(id.clone());
                                    x.push(Value::String(id))
                                }
                                None => ok = false,
                            },
                            ParamType::Text { .. } => x.push(Value::String(quoted_or_tail(&r.case.message))),
                            ParamType::Bool => x.push(Value::Bool(msg.contains("public"))),
                            ParamType::Int { lo, .. } => x.push(Value::from(*lo)),
                            ParamType::Enum { values } => match values.iter().find(|v| msg.contains(&v.to_lowercase())) {
                                Some(v) => x.push(Value::String(v.clone())),
                                None => ok = false,
                            },
                        }
                    }
                    if ok {
                        return Decision::Do { a: a.id.clone(), x, alt: None };
                    }
                }
            }
        }
        if routine_cue {
            if let Some((s, x)) = best_routine {
                if s >= 2.0 {
                    return Decision::Run { r: x.id.clone(), a: None };
                }
            }
        }
        if question {
            return Decision::Hand { n: Some(r.case.message.clone()), z: Some("mid".into()), tools: vec![] };
        }
        if let Some((s, p)) = best_place {
            if s >= 2.0 {
                let i = p.params.iter().find_map(|pp| match &pp.ty {
                    ParamType::Item { kind } => pick_item(kind, &[]),
                    _ => None,
                });
                return Decision::Go { p: p.id.clone(), i, alt: None };
            }
        }
        if has(&["how", "what", "where", "who", "when", "which"]) {
            Decision::Hand { n: Some(r.case.message.clone()), z: Some("mid".into()), tools: vec![] }
        } else {
            Decision::Say { t: Some("".into()) }
        }
    }
}

fn quoted_or_tail(m: &str) -> String {
    if let (Some(a), Some(b)) = (m.find('"'), m.rfind('"')) {
        if b > a {
            return m[a + 1..b].to_string();
        }
    }
    for key in [" called ", " named ", " to "] {
        if let Some(i) = m.rfind(key) {
            return m[i + key.len()..].trim().to_string();
        }
    }
    m.split_whitespace().last().unwrap_or("").to_string()
}
