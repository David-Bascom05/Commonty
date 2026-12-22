//! Judging a probe (docs/design/ai.md, Allowance, Earning): the controller
//! sends a box the model's fixed probe through its normal queue, and the
//! hour counts as available only if the answer is the expected one, in
//! time. The check is the controller's; it is here so the box and the
//! controller judge the same way.
use commonty_ai::provenance::hash;
use commonty_ai::runtime::list::Probe;

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    /// the answer is not the model's: a different model, quantisation or a tampered engine
    WrongAnswer,
    TooSlow,
    NoAnswer,
}

/// `answer` is what the box returned, `seconds` how long it took, `slowest`
/// what the box's benchmark allows for this probe
pub fn judge(p: &Probe, answer: Option<&str>, seconds: f64, slowest: f64) -> Verdict {
    let Some(text) = answer else { return Verdict::NoAnswer };
    if !seconds.is_finite() || seconds > slowest {
        return Verdict::TooSlow;
    }
    if hash(text.as_bytes()) == p.fingerprint { Verdict::Passed } else { Verdict::WrongAnswer }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(expected: &str) -> Probe {
        Probe { prompt: "Say one word.".into(), seed: 7, tokens: 8, fingerprint: hash(expected.as_bytes()) }
    }

    #[test]
    fn the_expected_answer_in_time_passes() {
        assert_eq!(judge(&probe("Hello"), Some("Hello"), 1.0, 2.0), Verdict::Passed);
    }

    #[test]
    fn a_different_answer_is_not_the_model_even_when_fast() {
        assert_eq!(judge(&probe("Hello"), Some("Hello."), 0.1, 2.0), Verdict::WrongAnswer);
    }

    #[test]
    fn slow_silent_and_nonsense_timings_do_not_pass() {
        let p = probe("Hello");
        assert_eq!(judge(&p, Some("Hello"), 3.0, 2.0), Verdict::TooSlow);
        assert_eq!(judge(&p, Some("Hello"), f64::NAN, 2.0), Verdict::TooSlow);
        assert_eq!(judge(&p, None, 0.1, 2.0), Verdict::NoAnswer);
    }
}
