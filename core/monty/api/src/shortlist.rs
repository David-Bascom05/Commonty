//! The shortlist: `shortlist(query, space, limit)` is keyword and embedding
//! search over titles and descriptions. It only narrows thousands of things
//! to a dozen candidates; the decision model, not the shortlist, picks
//! (monty.md, Navigation). Fully automatic and fast, never shown to the
//! member (David, 2026-12-21).
//!
//! No model is in this crate: the embedding comes from an [`Embedder`] (the
//! catalogue's embedding model, on the decision model's route rule, passed in
//! by W1). [`HashEmbedder`] is the deterministic stand-in for tests.

use crate::index::IndexItem;
use crate::store::IndexStore;

pub trait Embedder {
    /// A unit-length vector, of one fixed length, for the same text always.
    fn embed(&self, text: &str) -> Vec<f32>;
}

/// Character trigrams hashed into 64 buckets. Not a language model: it makes
/// "taxes" near "tax" and nothing more, which is all a test needs.
pub struct HashEmbedder;

impl Embedder for HashEmbedder {
    fn embed(&self, text: &str) -> Vec<f32> {
        let mut v = vec![0f32; 64];
        let t: Vec<char> = format!("  {}  ", text.to_lowercase()).chars().collect();
        for w in t.windows(3) {
            let mut h: u32 = 2166136261;
            for c in w {
                h = (h ^ *c as u32).wrapping_mul(16777619);
            }
            v[(h % 64) as usize] += 1.0;
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if n > 0.0 {
            v.iter_mut().for_each(|x| *x /= n);
        }
        v
    }
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

/// How well one query word matches: a title word, a title prefix, or a word
/// of the description.
fn word_hit(w: &str, title: &[String], desc: &[String]) -> f32 {
    let mut h = 0.0;
    if title.iter().any(|t| t == w) {
        h += 2.0;
    } else if w.len() >= 2 && title.iter().any(|t| t.starts_with(w)) {
        h += 1.2;
    }
    if desc.iter().any(|t| t == w) {
        h += 0.5;
    }
    h
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>().max(0.0)
}

pub struct Hit<'a> {
    pub item: &'a IndexItem,
    pub score: f32,
}

/// At most `limit` items of one space, best first. Ties go to the more
/// recently updated, then by id, so the same query gives the same list.
/// Without an embedder it is the keyword search alone.
pub fn shortlist<'a>(
    store: &'a IndexStore,
    query: &str,
    space: &'a str,
    limit: usize,
    embedder: Option<&dyn Embedder>,
) -> Vec<Hit<'a>> {
    let q = tokens(query);
    if q.is_empty() || limit == 0 {
        return vec![];
    }
    let qv = embedder.map(|e| e.embed(query));
    let docs: Vec<(&IndexItem, Vec<String>, Vec<String>)> = store
        .items(space)
        .map(|i| (i, tokens(&i.title), tokens(&i.description)))
        .collect();
    // a word most things have ("folder") says little; a rare one says a lot
    let n = docs.len().max(1) as f32;
    let weights: Vec<f32> = q
        .iter()
        .map(|w| {
            let df = docs
                .iter()
                .filter(|(_, t, d)| word_hit(w, t, d) > 0.0)
                .count() as f32;
            (1.0 + n / (1.0 + df)).ln()
        })
        .collect();
    let wsum: f32 = weights.iter().sum::<f32>().max(f32::MIN_POSITIVE);
    let mut hits: Vec<Hit> = docs
        .iter()
        .filter_map(|(item, t, d)| {
            let k = q
                .iter()
                .zip(&weights)
                .map(|(w, wt)| wt * word_hit(w, t, d))
                .sum::<f32>()
                / (wsum * 2.0);
            let e = match (&qv, embedder) {
                (Some(qv), Some(e)) => cosine(
                    qv,
                    &e.embed(&format!("{} {}", item.title, item.description)),
                ),
                _ => 0.0,
            };
            let score = if embedder.is_some() {
                0.6 * k + 0.4 * e
            } else {
                k
            };
            // nothing in common is not a candidate, however many items there are
            (k > 0.0 || e > 0.35).then_some(Hit { item, score })
        })
        .collect();
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.item.updated.cmp(&a.item.updated))
            .then(a.item.id.cmp(&b.item.id))
    });
    hits.truncate(limit);
    hits
}
