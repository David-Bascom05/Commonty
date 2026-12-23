//! Scores: BLEU and chrF against a human reference, and how far behind the
//! speaker a translation runs.

use crate::text::is_han;
use crate::Lang;
use std::collections::HashMap;

/// BLEU's tokens, as sacrebleu's `zh` and `13a` cut them for ordinary text:
/// each Chinese character alone, punctuation apart from words
pub fn tokens(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let digit = |j: Option<usize>| j.and_then(|j| chars.get(j)).is_some_and(char::is_ascii_digit);
        let split = if is_han(c) || matches!(c as u32, 0x3000..=0x303F | 0xFF00..=0xFFEF) {
            true
        } else if c == '.' || c == ',' {
            // inside a number it is part of it
            !(digit(i.checked_sub(1)) && digit(Some(i + 1)))
        } else if c == '-' {
            digit(i.checked_sub(1))
        } else {
            c.is_ascii_punctuation() && c != '\''
        };
        if split {
            out.extend([' ', c, ' ']);
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().map(str::to_string).collect()
}

fn ngrams<T: std::hash::Hash + Eq + Clone>(t: &[T], n: usize) -> HashMap<&[T], usize> {
    let mut m = HashMap::new();
    for w in t.windows(n) {
        *m.entry(w).or_insert(0) += 1;
    }
    m
}

/// (matched, in the hypothesis, in the reference)
fn overlap<T: std::hash::Hash + Eq + Clone>(h: &[T], r: &[T], n: usize) -> (usize, usize, usize) {
    let (a, b) = (ngrams(h, n), ngrams(r, n));
    let matched = a.iter().map(|(k, &v)| v.min(b.get(k).copied().unwrap_or(0))).sum();
    (matched, a.values().sum(), b.values().sum())
}

/// Corpus BLEU, 0 to 100, over (hypothesis, reference) pairs
pub fn bleu(pairs: &[(&str, &str)]) -> f64 {
    let (mut matched, mut total, mut hyp, mut refr) = ([0; 4], [0; 4], 0, 0);
    for (h, r) in pairs {
        let (h, r) = (tokens(h), tokens(r));
        hyp += h.len();
        refr += r.len();
        for n in 0..4 {
            let (m, t, _) = overlap(&h, &r, n + 1);
            matched[n] += m;
            total[n] += t;
        }
    }
    if matched.contains(&0) {
        return 0.0;
    }
    let logs: f64 = (0..4).map(|n| (matched[n] as f64 / total[n] as f64).ln()).sum::<f64>() / 4.0;
    let brevity = if hyp < refr { (1.0 - refr as f64 / hyp as f64).exp() } else { 1.0 };
    100.0 * brevity * logs.exp()
}

/// chrF2, 0 to 100: character 1- to 6-grams, white space left out
pub fn chrf(pairs: &[(&str, &str)]) -> f64 {
    let mut sums = [(0usize, 0usize, 0usize); 6];
    for (h, r) in pairs {
        let cut = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<Vec<_>>();
        let (h, r) = (cut(h), cut(r));
        for (n, sum) in sums.iter_mut().enumerate() {
            let (m, a, b) = overlap(&h, &r, n + 1);
            *sum = (sum.0 + m, sum.1 + a, sum.2 + b);
        }
    }
    let (mut precision, mut recall, mut orders) = (0.0, 0.0, 0.0);
    for (m, a, b) in sums {
        if a > 0 && b > 0 {
            precision += m as f64 / a as f64;
            recall += m as f64 / b as f64;
            orders += 1.0;
        }
    }
    if precision + recall == 0.0 {
        return 0.0;
    }
    let (p, r) = (precision / orders, recall / orders);
    100.0 * 5.0 * p * r / (4.0 * p + r)
}

/// Length-adaptive average latency (LAAL), in milliseconds: how long after
/// its place in the source each unit came out. `at` are the times of the
/// units, from the start of speech; `speech_ms` how long the speech was.
pub fn laal(at: &[f64], speech_ms: f64, reference_units: usize) -> Option<f64> {
    if at.is_empty() {
        return None;
    }
    let step = speech_ms / at.len().max(reference_units) as f64;
    Some(at.iter().enumerate().map(|(i, t)| t - i as f64 * step).sum::<f64>() / at.len() as f64)
}

/// Yet another average latency (YAAL, Polák et al.), the measure of the
/// published systems: as `laal`, without what comes after the speech is over,
/// which waits for nothing
pub fn yaal(at: &[f64], speech_ms: f64, reference_units: usize) -> Option<f64> {
    let step = speech_ms / at.len().max(reference_units).max(1) as f64;
    let during: Vec<f64> = at.iter().enumerate().filter(|(_, t)| **t < speech_ms).map(|(i, t)| t - i as f64 * step).collect();
    (!during.is_empty()).then(|| during.iter().sum::<f64>() / during.len() as f64)
}

pub fn scored(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::Zh => "zh",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaal_leaves_out_what_follows_the_speech() {
        assert_eq!(yaal(&[500.0, 1000.0, 5000.0], 2000.0, 4), Some(500.0));
        assert_eq!(yaal(&[2500.0], 2000.0, 4), None);
    }

    #[test]
    fn tokens_of_both_languages() {
        assert_eq!(tokens("We paid $3,000.50, didn't we?"), ["We", "paid", "$", "3,000.50", ",", "didn't", "we", "?"]);
        assert_eq!(tokens("联合国COP29。"), ["联", "合", "国", "COP29", "。"]);
    }

    #[test]
    fn a_perfect_translation_and_a_wrong_one() {
        let same = [("the cat sat on the mat.", "the cat sat on the mat.")];
        assert!((bleu(&same) - 100.0).abs() < 1e-9 && (chrf(&same) - 100.0).abs() < 1e-9);
        let wrong = [("完全无关", "the cat sat on the mat")];
        assert_eq!((bleu(&wrong), chrf(&wrong)), (0.0, 0.0));
        assert_eq!(chrf(&[("", "")]), 0.0);
    }

    #[test]
    fn lag_is_measured_from_each_units_place() {
        // two units over 1 s of speech, out at 1.0 s and 1.5 s
        assert_eq!(laal(&[1000.0, 1500.0], 1000.0, 2), Some(1000.0));
        assert_eq!(laal(&[], 1000.0, 2), None);
    }
}
