//! Likely doubles: two entries that seem to be one person. Only ever offered,
//! never joined by itself. A family shares a phone and a firm an address, so
//! what they share counts only where the names can be one person's
use crate::names::fold;
use crate::{Kind, Person};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    Email,
    Phone,
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Double {
    /// places in the list given, the lower first
    pub a: usize,
    pub b: usize,
    /// the strongest reason
    pub why: Why,
}

// something this many entries share says nothing about who they are
const SHARED_BY: usize = 20;
// the digits that tell a phone whether or not its country is written
const DIGITS: usize = 9;

/// Each likely pair once, in the list's order
pub fn doubles(people: &[Person]) -> Vec<Double> {
    let names: Vec<Vec<String>> = people.iter().map(|p| words(if p.name.trim().is_empty() { &p.org } else { &p.name })).collect();
    let mut by: HashMap<(Why, String), Vec<usize>> = HashMap::new();
    for (i, p) in people.iter().enumerate() {
        let mut keys: Vec<(Why, String)> = p.ways.iter().filter_map(key).collect();
        // one word ("Mum", "Peter") is no name to go by
        if names[i].len() > 1 {
            keys.push((Why::Name, names[i].join(" ")));
        }
        keys.sort_unstable();
        keys.dedup();
        for k in keys {
            by.entry(k).or_default().push(i);
        }
    }
    let mut found: BTreeMap<(usize, usize), Why> = BTreeMap::new();
    for ((why, _), at) in by {
        if at.len() > SHARED_BY {
            continue;
        }
        for (n, &a) in at.iter().enumerate() {
            for &b in &at[n + 1..] {
                if one_person(&people[a], &names[a], &people[b], &names[b]) {
                    let w = found.entry((a, b)).or_insert(why);
                    *w = why.min(*w);
                }
            }
        }
    }
    found.into_iter().map(|((a, b), why)| Double { a, b, why }).collect()
}

// the words of a name, in any order: "Miller, Ann" is "Ann Miller"
fn words(name: &str) -> Vec<String> {
    let mut w: Vec<String> = fold(name).split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect();
    w.sort_unstable();
    w
}

fn key(w: &crate::Way) -> Option<(Why, String)> {
    match w.kind {
        Kind::Email => w.value.contains('@').then(|| (Why::Email, w.value.trim().to_lowercase())),
        Kind::Phone => {
            let digits: Vec<char> = w.value.chars().filter(char::is_ascii_digit).collect();
            // a short number is the same in every town
            (digits.len() >= 7).then(|| (Why::Phone, digits[digits.len().saturating_sub(DIGITS)..].iter().collect()))
        }
        Kind::Postal | Kind::Link => None,
    }
}

fn one_person(a: &Person, an: &[String], b: &Person, bn: &[String]) -> bool {
    let day = |p: &Person| p.birthday.get(p.birthday.len().saturating_sub(5)..).unwrap_or("").to_string();
    if !a.birthday.is_empty() && !b.birthday.is_empty() && day(a) != day(b) {
        return false;
    }
    let (few, many) = if an.len() <= bn.len() { (an, bn) } else { (bn, an) };
    // nothing in one that the other lacks; an initial stands for its word
    few.iter().all(|w| many.iter().any(|m| m == w || (w.chars().count() == 1 && m.starts_with(w.as_str())) || (m.chars().count() == 1 && w.starts_with(m.as_str()))))
}
