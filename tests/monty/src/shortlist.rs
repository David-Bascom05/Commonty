//! STAND-IN for W2's `index.shortlist(query, space, limit)` (keyword and
//! embedding search over titles and descriptions, monty.md, The index). This
//! one is keyword only, so the harness can measure recall now; the real one
//! replaces it behind the same signature.

use crate::registry::{Item, ItemRef, Registry, State};

pub const STOP: [&str; 40] = [
    "the", "a", "an", "of", "to", "my", "me", "i", "in", "on", "is", "are", "and", "for", "with", "do", "does", "how",
    "what", "where", "can", "you", "please", "show", "open", "go", "see", "who", "has", "this", "that", "it", "all",
    "from", "at", "by", "up", "into", "as", "be",
];

pub fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !STOP.contains(w))
        .map(|w| w.to_string())
        .collect()
}

/// a typed word matches an indexed word when one starts the other (four
/// letters at least: "tax" is a fragment of "taxes", "taxs" of "taxes")
fn near(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let n = a.chars().count().min(b.chars().count());
    n >= 3 && (b.starts_with(a) || a.starts_with(b) || common_prefix(a, b) >= 4.min(n))
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

pub fn score(query: &[String], item: &Item) -> f64 {
    let title = words(&item.title);
    let desc = words(&item.description);
    let mut s = 0.0;
    for q in query {
        if title.iter().any(|t| near(q, t)) {
            s += 2.0;
        } else if desc.iter().any(|t| near(q, t)) || near(q, &item.kind) {
            s += 0.5;
        }
    }
    s
}

/// The shortlist for one message: what the screen has selected, then what it
/// shows, then keyword hits, at most `limit` in all.
pub fn shortlist(reg: &Registry, state: &State, message: &str, limit: usize) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let push = |item: &Item, out: &mut Vec<Item>| {
        if out.len() < limit && !out.iter().any(|o| o.id == item.id) {
            out.push(item.clone());
        }
    };
    let by_ref = |r: &ItemRef| reg.item(&r.id).cloned();
    for r in state.selection.iter().chain(state.visible.iter()) {
        if let Some(i) = by_ref(r) {
            push(&i, &mut out);
        }
    }
    let q = words(message);
    let mut scored: Vec<(f64, &Item)> = reg.items.iter().map(|i| (score(&q, i), i)).filter(|(s, _)| *s > 0.0).collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap().then_with(|| a.1.id.cmp(&b.1.id)));
    for (_, i) in scored {
        push(i, &mut out);
    }
    out
}
