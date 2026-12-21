//! The margin check's thresholds, tuned on the set (monty.md, Margin check;
//! Evaluation, CI: "a model or registry change reruns the margin-threshold
//! tuning and records the thresholds with the model's list entry").
//!
//! W1 owns the check in the product; this is the same rule over a saved run,
//! so the thresholds are chosen on the set and not by hand. A code is several
//! tokens ("p", "1", "2"): the chosen path's probability is the product of the
//! chosen tokens', and the runner-up's is the best path that leaves the chosen
//! one at some token (a lower bound on the true runner-up, which the engine's
//! top-N per token cannot give exactly).

use crate::backend::Choice;
use crate::decision::Kind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conf {
    pub best: f64,
    pub second: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct Thresholds {
    pub p_hi: f64,
    pub p_lo: f64,
    pub p_two: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// the decision runs
    Decide,
    /// two buttons, neither runs until one is tapped
    Two,
    /// nothing is clearly best: buttons for `go` and `run`, a question for `do`
    Ask,
}

impl Thresholds {
    pub fn verdict(&self, c: Option<Conf>) -> Verdict {
        match c {
            // no code was chosen (`say`, `hand`, `ctl`): nothing to be unsure between
            None => Verdict::Decide,
            Some(c) if c.best >= self.p_hi && c.second < self.p_lo => Verdict::Decide,
            Some(c) if c.best > self.p_two && c.second > self.p_two => Verdict::Two,
            Some(_) => Verdict::Ask,
        }
    }
}

/// The least sure of the codes the model wrote (a place and an item, say).
pub fn confidence(text: &str, top: &[Choice]) -> Option<Conf> {
    let mut seen = String::new();
    let mut in_code = false;
    let mut cur: Option<(f64, f64)> = None; // (path prob, runner-up path prob) of this code
    let mut all: Vec<Conf> = Vec::new();
    for c in top {
        let before = seen.clone();
        seen.push_str(&c.token);
        let opens = ["\"p\":\"", "\"i\":\"", "\"a\":\"", "\"r\":\""].iter().any(|k| before.ends_with(k));
        if !in_code && opens {
            in_code = true;
            cur = Some((1.0, 0.0));
        }
        if in_code {
            let chosen = c.top.iter().find(|(t, _)| *t == c.token).map(|(_, lp)| lp.exp());
            let other = c.top.iter().filter(|(t, _)| *t != c.token).map(|(_, lp)| lp.exp()).fold(0.0, f64::max);
            let (path, run) = cur.unwrap();
            let chosen = chosen.unwrap_or(1.0);
            cur = Some((path * chosen, run.max(path * other)));
            if c.token.contains('"') {
                // the closing quote ends the code (its own choice is not part of it)
                in_code = false;
                if let Some((p, r)) = cur.take() {
                    all.push(Conf { best: p, second: r });
                }
            }
        }
    }
    let _ = text;
    if all.is_empty() {
        return None;
    }
    Some(Conf {
        best: all.iter().map(|c| c.best).fold(1.0, f64::min),
        second: all.iter().map(|c| c.second).fold(0.0, f64::max),
    })
}

#[derive(Clone, Debug)]
pub struct Record {
    pub kind: Option<Kind>,
    pub exact: bool,
    pub conf: Option<Conf>,
    pub expects_two: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Result {
    pub decided: usize,
    pub decided_right: usize,
    pub decided_wrong_action: usize,
    pub decided_wrong_go: usize,
    pub two: usize,
    pub two_on_expected_two: usize,
    pub asked: usize,
    pub cases: usize,
}

pub fn evaluate(th: &Thresholds, rs: &[Record]) -> Result {
    let mut r = Result { cases: rs.len(), ..Default::default() };
    for x in rs {
        match th.verdict(x.conf) {
            Verdict::Decide => {
                r.decided += 1;
                if x.exact {
                    r.decided_right += 1;
                } else if matches!(x.kind, Some(Kind::Do) | Some(Kind::Hand)) {
                    r.decided_wrong_action += 1;
                } else {
                    r.decided_wrong_go += 1;
                }
            }
            Verdict::Two => {
                r.two += 1;
                r.two_on_expected_two += x.expects_two as usize;
            }
            Verdict::Ask => r.asked += 1,
        }
    }
    r
}

/// The thresholds that, with the wrong-action rate at most `cap_percent`,
/// decide the most cases rightly; then the fewest wrong `go`s; then the most
/// two-button hits. Grid search: the space is small and the answer must be
/// the same on every machine.
pub fn tune(rs: &[Record], cap_percent: f64) -> Option<(Thresholds, Result)> {
    let steps = |lo: f64, hi: f64, n: usize| (0..=n).map(move |i| lo + (hi - lo) * i as f64 / n as f64);
    let mut best: Option<(Thresholds, Result)> = None;
    let key = |r: &Result| (r.decided_right as i64, -(r.decided_wrong_go as i64), r.two_on_expected_two as i64);
    for p_hi in steps(0.50, 0.99, 49) {
        for p_lo in steps(0.02, 0.45, 43) {
            for p_two in steps(0.15, 0.49, 34) {
                let th = Thresholds { p_hi: round(p_hi), p_lo: round(p_lo), p_two: round(p_two) };
                let r = evaluate(&th, rs);
                if (r.decided_wrong_action as f64) * 100.0 / (r.cases.max(1) as f64) > cap_percent {
                    continue;
                }
                if best.as_ref().is_none_or(|(_, b)| key(&r) > key(b)) {
                    best = Some((th, r));
                }
            }
        }
    }
    best
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}
