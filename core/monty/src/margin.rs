//! The margin check (monty.md): the model chooses, and its own uncertainty is
//! read instead of ignored. Code decides, never the model. An action is never
//! run on a low margin, whatever the rules say.

use crate::backend::ChoicePoint;

/// Fleet settings, tuned per model on the evaluation set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thresholds {
    pub p_hi: f64,
    pub p_lo: f64,
    pub p_two: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds { p_hi: 0.80, p_lo: 0.15, p_two: 0.30 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Clear,
    /// two choices each above `p_two`, in order
    TwoFit { field: String, first: String, second: String },
    /// nothing clearly best: the top three, in order
    Unclear { field: String, top: Vec<String> },
}

fn sorted(p: &ChoicePoint) -> Vec<(String, f64)> {
    let mut v = p.options.clone();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    v
}

pub fn check_point(p: &ChoicePoint, t: &Thresholds) -> Verdict {
    let v = sorted(p);
    let top = v.first().map(|x| x.1).unwrap_or(0.0);
    let second = v.get(1).map(|x| x.1).unwrap_or(0.0);
    if v.len() <= 1 {
        return Verdict::Clear; // only one thing was possible
    }
    if top >= t.p_hi && second < t.p_lo {
        return Verdict::Clear;
    }
    if top > t.p_two && second > t.p_two {
        return Verdict::TwoFit { field: p.field.clone(), first: v[0].0.clone(), second: v[1].0.clone() };
    }
    Verdict::Unclear { field: p.field.clone(), top: v.iter().take(3).map(|x| x.0.clone()).collect() }
}

/// The worst verdict over all the choosing fields: Unclear over TwoFit over Clear.
pub fn check(points: &[ChoicePoint], t: &Thresholds) -> Verdict {
    let mut worst = Verdict::Clear;
    for p in points {
        match check_point(p, t) {
            Verdict::Clear => {}
            v @ Verdict::Unclear { .. } => return v,
            v @ Verdict::TwoFit { .. } => {
                if worst == Verdict::Clear {
                    worst = v;
                }
            }
        }
    }
    worst
}
