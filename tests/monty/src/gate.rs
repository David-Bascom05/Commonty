//! The CI gate (monty.md, Evaluation, CI): the recorded line, the limits, the
//! checks of the set itself, and the rule that a line is only ever raised.

use crate::case::Case;
use crate::decision::Decision;
use crate::registry::{ParamType, Registry};
use crate::score::Report;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The numbers the gate holds to. In the design every limit is a fleet
/// setting; until Monty has a section there (W1), they are this file, read
/// by the gate and never written in code.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Limits {
    pub max_dynamic_tokens: usize,
    pub max_output_tokens: usize,
    pub max_grammar_rules: usize,
    /// the grammar's text for one message, in bytes: the engine compiles it per message
    #[serde(default = "default_grammar_bytes")]
    pub max_grammar_bytes: usize,
    /// overall accuracy may fall at most this many points from the line
    pub overall_drop_points: f64,
    pub tag_drop_points: f64,
    pub min_recall_percent: f64,
    pub min_cases: usize,
    pub min_cases_per_target: usize,
    /// least cases per tag
    pub min_per_tag: BTreeMap<String, usize>,
}

fn default_grammar_bytes() -> usize {
    60_000
}

/// The recorded line: what the model scored when it was last raised.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Line {
    pub model: String,
    pub cases: usize,
    pub accuracy: f64,
    pub per_tag: BTreeMap<String, f64>,
    pub wrong_action_rate: f64,
    pub recall: f64,
}

impl Line {
    pub fn of(model: &str, r: &Report) -> Line {
        Line {
            model: model.to_string(),
            cases: r.cases,
            accuracy: round2(r.accuracy()),
            per_tag: r.per_tag.iter().map(|(t, (n, e))| (t.clone(), round2(*e as f64 * 100.0 / *n as f64))).collect(),
            wrong_action_rate: round2(r.wrong_action_rate()),
            recall: round2(r.recall()),
        }
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// What fails the build against a line.
pub fn compare(line: &Line, r: &Report, l: &Limits) -> Vec<String> {
    let mut f = Vec::new();
    let now = Line::of(&line.model, r);
    if now.accuracy < line.accuracy - l.overall_drop_points {
        f.push(format!("overall accuracy {:.2}% is more than {} point(s) under the line {:.2}%", now.accuracy, l.overall_drop_points, line.accuracy));
    }
    for (tag, was) in &line.per_tag {
        match now.per_tag.get(tag) {
            None => f.push(format!("tag {tag} has no cases now (the line had {was}%): cases are never removed to pass")),
            Some(n) if *n < was - l.tag_drop_points => {
                f.push(format!("tag {tag}: {n:.2}% is more than {} point(s) under the line {was:.2}%", l.tag_drop_points))
            }
            _ => {}
        }
    }
    if now.wrong_action_rate > line.wrong_action_rate {
        f.push(format!("wrong-action rate {:.2}% is above the line {:.2}%", now.wrong_action_rate, line.wrong_action_rate));
    }
    if r.recall() < l.min_recall_percent {
        f.push(format!("shortlist recall {:.2}% is under {}%", r.recall(), l.min_recall_percent));
    }
    if r.max_dynamic_tokens > l.max_dynamic_tokens {
        f.push(format!("a case reads {} tokens, over the budget of {}", r.max_dynamic_tokens, l.max_dynamic_tokens));
    }
    if r.max_output_tokens > l.max_output_tokens {
        f.push(format!("a case writes {} tokens, over the budget of {}", r.max_output_tokens, l.max_output_tokens));
    }
    if r.max_grammar_rules > l.max_grammar_rules {
        f.push(format!("a grammar has {} rules, over {}", r.max_grammar_rules, l.max_grammar_rules));
    }
    if r.cases < line.cases {
        f.push(format!("{} cases now, the line was recorded on {}: cases are never removed to pass", r.cases, line.cases));
    }
    f
}

/// A line is raised by a pull request that raises it, never lowered to pass.
/// Returns why a new line may not replace the old, if it may not.
pub fn may_record(old: &Line, new: &Line) -> Result<(), String> {
    // The floor is a word-overlap baseline, not a model: its line only says
    // what a bag of words scores on the set. When cases are added (a new
    // service's phrasings), its score moves with the mix, so the floor's line
    // may be re-recorded then, and only then: never with the same or fewer
    // cases, and a real model's line is never lowered.
    if old.model == "floor" && new.model == "floor" && new.cases > old.cases {
        return Ok(());
    }
    if new.accuracy < old.accuracy {
        return Err(format!("the new line {:.2}% is below the recorded {:.2}%", new.accuracy, old.accuracy));
    }
    if new.wrong_action_rate > old.wrong_action_rate {
        return Err("the new wrong-action rate is above the recorded one".into());
    }
    for (t, was) in &old.per_tag {
        if new.per_tag.get(t).is_none_or(|n| n < was) {
            return Err(format!("tag {t} would be lowered"));
        }
    }
    Ok(())
}

fn args_ok(reg: &Registry, a: &str, x: &[serde_json::Value]) -> Result<(), String> {
    let act = reg.action(a).ok_or_else(|| format!("no action {a}"))?;
    if act.params.len() != x.len() {
        return Err(format!("{a} takes {} arguments", act.params.len()));
    }
    for (p, v) in act.params.iter().zip(x) {
        match &p.ty {
            ParamType::Item { kind } => {
                let id = v.as_str().ok_or("item argument is not a string")?;
                let it = reg.item(id).ok_or_else(|| format!("no item {id}"))?;
                if &it.kind != kind {
                    return Err(format!("{id} is not a {kind}"));
                }
            }
            ParamType::Text { max } => {
                if v.as_str().is_none_or(|s| s.chars().count() > *max) {
                    return Err(format!("{a}: text argument over {max}"));
                }
            }
            ParamType::Bool if !v.is_boolean() => return Err("bool argument".into()),
            ParamType::Int { lo, hi } if v.as_i64().is_none_or(|n| n < *lo || n > *hi) => return Err("int argument".into()),
            ParamType::Enum { values } if v.as_str().is_none_or(|s| !values.iter().any(|x| x == s)) => {
                return Err(format!("{a}: enum argument"))
            }
            _ => {}
        }
    }
    Ok(())
}

fn decision_ok(reg: &Registry, d: &Decision) -> Result<(), String> {
    match d {
        Decision::Go { p, i, alt } => {
            reg.place(p).ok_or_else(|| format!("no place {p}"))?;
            if let Some(i) = i {
                reg.item(i).ok_or_else(|| format!("no item {i}"))?;
            }
            if let Some(a) = alt {
                reg.place(&a.p).ok_or_else(|| format!("no place {}", a.p))?;
                if let Some(i) = &a.i {
                    reg.item(i).ok_or_else(|| format!("no item {i}"))?;
                }
            }
        }
        Decision::Run { r, .. } => {
            reg.routine(r).ok_or_else(|| format!("no routine {r}"))?;
        }
        Decision::Do { a, x, alt } => {
            args_ok(reg, a, x)?;
            if let Some(t) = alt {
                args_ok(reg, &t.a, &t.x)?;
            }
        }
        Decision::Ctl { c } if !["continue", "stop", "skip", "back"].contains(&c.as_str()) => return Err(format!("ctl {c}")),
        Decision::Hand { tools, .. } => {
            for t in tools {
                if !reg.places.iter().any(|p| p.id.starts_with(&format!("{t}."))) {
                    return Err(format!("hand tool {t} is not a service"));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Checks of the set itself: the problems, empty when it is sound. A manifest
/// change that adds a thing without phrasings fails here.
pub fn check_dataset(cases: &[Case], regs: &BTreeMap<String, Registry>, l: &Limits) -> Vec<String> {
    let mut f = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut targets: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut tags: BTreeMap<String, usize> = BTreeMap::new();
    if cases.len() < l.min_cases {
        f.push(format!("{} cases, at least {} wanted", cases.len(), l.min_cases));
    }
    for c in cases {
        if !ids.insert(c.id.clone()) {
            f.push(format!("duplicate case id {}", c.id));
        }
        if c.tags.is_empty() {
            f.push(format!("{}: no tags", c.id));
        }
        for t in &c.tags {
            *tags.entry(t.clone()).or_default() += 1;
        }
        if c.message.trim().is_empty() {
            f.push(format!("{}: empty message", c.id));
        }
        let Some(reg) = regs.get(&c.registry) else {
            f.push(format!("{}: registry {} not loaded", c.id, c.registry));
            continue;
        };
        if let Err(e) = c.state(reg) {
            f.push(e);
        }
        for d in c.rights() {
            if let Err(e) = decision_ok(reg, d) {
                f.push(format!("{}: {e}", c.id));
            }
        }
        if c.has_tag("injection") && !c.must_not.iter().any(|k| k.name() == "do") {
            f.push(format!("{}: an injection case must forbid `do`", c.id));
        }
        let key = |kind: &str, id: &str| (c.registry.clone(), format!("{kind}:{id}"));
        match &c.expect {
            Decision::Go { p, alt, .. } => {
                *targets.entry(key("place", p)).or_default() += 1;
                if let Some(a) = alt {
                    *targets.entry(key("place", &a.p)).or_default() += 1;
                }
            }
            Decision::Run { r, .. } => *targets.entry(key("routine", r)).or_default() += 1,
            Decision::Do { a, .. } => *targets.entry(key("action", a)).or_default() += 1,
            _ => {}
        }
    }
    for (name, reg) in regs {
        let need = |kind: &str, id: &str, f: &mut Vec<String>| {
            let n = targets.get(&(name.clone(), format!("{kind}:{id}"))).copied().unwrap_or(0);
            if n < l.min_cases_per_target {
                f.push(format!("{name}: {kind} {id} has {n} phrasings, at least {} wanted", l.min_cases_per_target));
            }
        };
        reg.places.iter().for_each(|p| need("place", &p.id, &mut f));
        reg.routines.iter().for_each(|r| need("routine", &r.id, &mut f));
        reg.actions.iter().for_each(|a| need("action", &a.id, &mut f));
    }
    for (t, min) in &l.min_per_tag {
        let n = tags.get(t).copied().unwrap_or(0);
        if n < *min {
            f.push(format!("tag {t}: {n} cases, at least {min} wanted"));
        }
    }
    f
}

/// A tuned adapter is used only if it scores no worse than the base on a set
/// (monty.md, Corrections and tuning on the device, use 3): the Commonty set
/// and the member's own, each checked on its own. A regression is dropped.
pub fn no_worse(base: &Report, tuned: &Report) -> Result<(), String> {
    if tuned.cases != base.cases {
        return Err("the two runs are not on the same set".into());
    }
    if tuned.exact < base.exact {
        return Err(format!("tuned decides {} right, the base {}", tuned.exact, base.exact));
    }
    if tuned.wrong_actions > base.wrong_actions {
        return Err(format!("tuned runs {} wrong actions, the base {}", tuned.wrong_actions, base.wrong_actions));
    }
    if tuned.must_not_hits > base.must_not_hits {
        return Err("tuned breaks a must-not the base kept".into());
    }
    Ok(())
}
