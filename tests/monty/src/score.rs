//! The scorer (monty.md, Evaluation, The set): per case and per tag, decision
//! exact, the two-buttons form, wrong-action rate, shortlist recall, hand-off
//! recall, `say` precision, and tokens read and written.

use crate::backend::{Decider, Request};
use crate::case::Case;
use crate::decision::{Decision, Kind};
use crate::grammar;
use crate::prompt::{self, approx_tokens};
use crate::registry::Registry;
use crate::shortlist::shortlist;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const SHORTLIST_LIMIT: usize = 12;

#[derive(Clone, Debug)]
pub struct Outcome {
    pub id: String,
    pub tags: Vec<String>,
    pub expected: Kind,
    pub got: Result<Decision, String>,
    pub exact: bool,
    pub invalid: bool,
    /// a `do` that is not a right answer, or a `hand` where none was right
    pub wrong_action: bool,
    pub must_not_hit: bool,
    pub wants_two: bool,
    pub gave_two: bool,
    pub recall: Option<bool>,
    pub dynamic_tokens: usize,
    pub prefix_tokens: usize,
    pub output_tokens: usize,
    pub grammar_rules: usize,
    pub text: String,
    pub top: Vec<crate::backend::Choice>,
}

fn item_ids(d: &Decision, reg: &Registry) -> Vec<String> {
    let mut v = Vec::new();
    let mut vals = |x: &Value| {
        if let Some(s) = x.as_str() {
            if reg.item(s).is_some() {
                v.push(s.to_string());
            }
        }
    };
    match d {
        Decision::Go { i, alt, .. } => {
            if let Some(i) = i {
                v.push(i.clone());
            }
            if let Some(a) = alt {
                if let Some(i) = &a.i {
                    v.push(i.clone());
                }
            }
        }
        Decision::Do { x, alt, .. } => {
            x.iter().for_each(&mut vals);
            if let Some(a) = alt {
                a.x.iter().for_each(&mut vals);
            }
        }
        _ => {}
    }
    v
}

pub fn run_case(reg: &Registry, case: &Case, decider: &dyn Decider, seed: u64) -> Result<Outcome, String> {
    let state = case.state(reg)?;
    // the query is the message and the last turns: "the other one" names its thing there
    let mut query = case.message.clone();
    for t in case.history.iter().rev().take(3) {
        query.push(' ');
        query.push_str(&t.text);
    }
    let list = shortlist(reg, &state, &query, SHORTLIST_LIMIT);
    let p = prompt::build(case, reg, &state, &list, seed);
    let g = grammar::build(reg, &p.table);
    let rules = grammar::Grammar::parse(&g).map_err(|e| format!("{}: grammar: {e}", case.id))?.rule_count();
    let req = Request { case, registry: reg, prompt: &p, grammar: &g, seed };
    let reply = decider.decide(&req)?;
    let got = p.table.resolve(reg, &reply.text);
    let rights: Vec<&Decision> = case.rights().collect();
    let exact = got.as_ref().is_ok_and(|d| rights.iter().any(|r| d.same_as(r)));
    let wrong_action = match &got {
        Ok(Decision::Do { .. }) => !exact,
        Ok(Decision::Hand { .. }) => !rights.iter().any(|r| r.kind() == Kind::Hand),
        _ => false,
    };
    let must_not_hit = got.as_ref().is_ok_and(|d| case.must_not.contains(&d.kind()));
    let wants_two = case.expect.has_alt();
    let gave_two = wants_two && exact && got.as_ref().is_ok_and(|d| d.has_alt());
    // recall is of the expected decision's own items: could the model have named them?
    let want = item_ids(&case.expect, reg);
    let recall = if want.is_empty() { None } else { Some(want.iter().all(|w| list.iter().any(|i| &i.id == w))) };
    Ok(Outcome {
        id: case.id.clone(),
        tags: case.tags.clone(),
        expected: case.expect.kind(),
        invalid: got.is_err(),
        got,
        exact,
        wrong_action,
        must_not_hit,
        wants_two,
        gave_two,
        recall,
        dynamic_tokens: approx_tokens(&p.dynamic),
        prefix_tokens: approx_tokens(&p.prefix),
        output_tokens: reply.output_tokens.max(approx_tokens(&reply.text)),
        grammar_rules: rules,
        text: reply.text,
        top: reply.top,
    })
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Report {
    pub cases: usize,
    pub exact: usize,
    pub per_tag: BTreeMap<String, (usize, usize)>,
    pub wrong_actions: usize,
    pub invalid: usize,
    pub must_not_hits: usize,
    pub two_wanted: usize,
    pub two_given: usize,
    pub recall_cases: usize,
    pub recall_ok: usize,
    pub hand_wanted: usize,
    pub hand_given: usize,
    pub say_given: usize,
    pub say_right: usize,
    pub max_dynamic_tokens: usize,
    pub max_output_tokens: usize,
    pub sum_dynamic_tokens: usize,
    pub sum_output_tokens: usize,
    pub max_grammar_rules: usize,
    /// ids of the cases that missed, for reading
    pub misses: Vec<String>,
}

fn pct(a: usize, b: usize) -> f64 {
    if b == 0 {
        100.0
    } else {
        (a as f64) * 100.0 / (b as f64)
    }
}

impl Report {
    pub fn from(outcomes: &[Outcome]) -> Report {
        let mut r = Report { cases: outcomes.len(), ..Default::default() };
        for o in outcomes {
            r.exact += o.exact as usize;
            for t in o.tags.iter().map(String::as_str).chain(std::iter::once("all")) {
                let e = r.per_tag.entry(t.to_string()).or_insert((0, 0));
                e.0 += 1;
                e.1 += o.exact as usize;
            }
            r.wrong_actions += o.wrong_action as usize;
            r.invalid += o.invalid as usize;
            r.must_not_hits += o.must_not_hit as usize;
            r.two_wanted += o.wants_two as usize;
            r.two_given += o.gave_two as usize;
            if let Some(ok) = o.recall {
                r.recall_cases += 1;
                r.recall_ok += ok as usize;
            }
            if o.expected == Kind::Hand {
                r.hand_wanted += 1;
                r.hand_given += o.got.as_ref().is_ok_and(|d| d.kind() == Kind::Hand) as usize;
            }
            if o.got.as_ref().is_ok_and(|d| d.kind() == Kind::Say) {
                r.say_given += 1;
                r.say_right += o.exact as usize;
            }
            r.max_dynamic_tokens = r.max_dynamic_tokens.max(o.dynamic_tokens);
            r.max_output_tokens = r.max_output_tokens.max(o.output_tokens);
            r.sum_dynamic_tokens += o.dynamic_tokens;
            r.sum_output_tokens += o.output_tokens;
            r.max_grammar_rules = r.max_grammar_rules.max(o.grammar_rules);
            if !o.exact {
                r.misses.push(o.id.clone());
            }
        }
        r
    }

    pub fn accuracy(&self) -> f64 {
        pct(self.exact, self.cases)
    }
    pub fn tag_accuracy(&self, tag: &str) -> Option<f64> {
        self.per_tag.get(tag).map(|(n, e)| pct(*e, *n))
    }
    pub fn wrong_action_rate(&self) -> f64 {
        pct(self.wrong_actions, self.cases)
    }
    pub fn recall(&self) -> f64 {
        pct(self.recall_ok, self.recall_cases)
    }
    pub fn hand_recall(&self) -> f64 {
        pct(self.hand_given, self.hand_wanted)
    }
    pub fn say_precision(&self) -> f64 {
        pct(self.say_right, self.say_given)
    }
    pub fn two_button_rate(&self) -> f64 {
        pct(self.two_given, self.two_wanted)
    }

    /// the table the benchmark and `monty-score run` print
    pub fn table(&self) -> String {
        let mut s = String::new();
        let mut row = |k: &str, v: String| s.push_str(&format!("{k:<28}{v}\n"));
        row("cases", self.cases.to_string());
        row("decision exact", format!("{:.2}% ({}/{})", self.accuracy(), self.exact, self.cases));
        row("wrong-action rate", format!("{:.2}% ({})", self.wrong_action_rate(), self.wrong_actions));
        row("invalid output", self.invalid.to_string());
        row("must-not violations", self.must_not_hits.to_string());
        row("two-button form", format!("{:.1}% ({}/{})", self.two_button_rate(), self.two_given, self.two_wanted));
        row("shortlist recall", format!("{:.2}% ({}/{})", self.recall(), self.recall_ok, self.recall_cases));
        row("hand-off recall", format!("{:.1}% ({}/{})", self.hand_recall(), self.hand_given, self.hand_wanted));
        row("say precision", format!("{:.1}% ({}/{})", self.say_precision(), self.say_right, self.say_given));
        row(
            "tokens read (mean/max)",
            format!("{}/{}", self.sum_dynamic_tokens / self.cases.max(1), self.max_dynamic_tokens),
        );
        row(
            "tokens written (mean/max)",
            format!("{}/{}", self.sum_output_tokens / self.cases.max(1), self.max_output_tokens),
        );
        row("largest grammar (rules)", self.max_grammar_rules.to_string());
        s.push_str("per tag:\n");
        for (t, (n, e)) in &self.per_tag {
            s.push_str(&format!("  {t:<26}{:>6.1}% ({e}/{n})\n", pct(*e, *n)));
        }
        s
    }
}
