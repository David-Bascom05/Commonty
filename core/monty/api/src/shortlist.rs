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

/// Keyword score: each query word counts once for a title hit (a prefix
/// counts too) and a little for a description hit.
fn keyword(q: &[String], title: &[String], desc: &[String]) -> f32 {
    let mut s = 0.0;
    for w in q {
        if title.iter().any(|t| t == w) {
            s += 2.0;
        } else if w.len() >= 2 && title.iter().any(|t| t.starts_with(w.as_str())) {
            s += 1.2;
        }
        if desc.iter().any(|t| t == w) {
            s += 0.5;
        }
    }
    s / (q.len().max(1) as f32 * 2.0)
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
    let mut hits: Vec<Hit> = store
        .items(space)
        .filter_map(|item| {
            let k = keyword(&q, &tokens(&item.title), &tokens(&item.description));
            let e = match (&qv, embedder) {
                (Some(qv), Some(e)) => cosine(qv, &e.embed(&format!("{} {}", item.title, item.description))),
                _ => 0.0,
            };
            let score = if embedder.is_some() { 0.6 * k + 0.4 * e } else { k };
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
