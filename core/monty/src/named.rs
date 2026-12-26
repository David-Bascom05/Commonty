//! A message that is only the name of a page (monty.md, A page's name alone):
//! opened at once, with no model asked
use crate::decision::{Decision, Target};
use crate::types::Registry;

/// Asked before a place's name, and after it
const BEFORE: &[&str] = &["okay so ", "please ", "uh ", "open up ", "open ", "go to ", "take me to ", "show me ", "show ", "the ", "my "];
const AFTER: &[&str] = &[" please", " page", " tab"];

/// A name alone, as people type it: "Open my inbox, please" is "inbox"
fn bare(text: &str) -> String {
    let low = text.to_lowercase().replace(',', " ");
    let words: Vec<&str> = low.split_whitespace().collect();
    let words = words.join(" ");
    let mut t = words.trim_matches(|c: char| !c.is_alphanumeric());
    while let Some(rest) = BEFORE.iter().find_map(|b| t.strip_prefix(b)).or_else(|| AFTER.iter().find_map(|a| t.strip_suffix(a))) {
        t = rest.trim();
    }
    t.to_string()
}

/// The one place a message names and says nothing else about: opened at once,
/// with no model asked. A name two places share, or none has, is the model's
pub fn named(reg: &Registry, message: &str) -> Option<Decision> {
    let asked = bare(message);
    let mut those = reg.places.iter().filter(|p| !asked.is_empty() && std::iter::once(&p.title).chain(&p.aliases).any(|n| bare(n) == asked));
    let one = those.next().filter(|_| those.next().is_none())?;
    Some(Decision::Go { target: Target { place: one.id.clone(), item: None }, alt: None })
}
