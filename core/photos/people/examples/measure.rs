//! How well faces of known people are put together: reads lines of `person photo seconds clear numbers...` (a person of
//! `-` is nobody known) and says what share of each person's photos is in one group, and of each group in the wrong one.
//!   cargo run --release -p commonty-photos-people --example measure <surely> <maybe> [groups.txt] < faces.txt
use commonty_photos_people::group::{group, Limits, One};
use std::collections::{BTreeMap, BTreeSet};
use std::io::BufRead;

fn main() {
    let a: Vec<f32> = std::env::args().skip(1).take(2).map(|a| a.parse().unwrap()).collect();
    let (mut ones, mut who) = (Vec::new(), Vec::new());
    for l in std::io::stdin().lock().lines() {
        let l = l.unwrap();
        let p: Vec<&str> = l.split_whitespace().collect();
        let numbers = p[4..].iter().map(|n| n.parse().unwrap()).collect();
        let photo = p[1].parse().unwrap();
        ones.push(One { photo, at: p[2].parse().unwrap(), event: photo, clear: p[3].parse().unwrap(), numbers, ..One::default() });
        who.push(p[0].to_string());
    }
    let began = std::time::Instant::now();
    let g = group(&ones, Limits { surely: a[0], maybe: a[1] }, &BTreeSet::new(), &mut || true).unwrap();
    let took = began.elapsed();
    // the groups themselves, a line each, where a file is named for them
    if let Some(to) = std::env::args().nth(3) {
        let lines: Vec<String> = g.groups.iter().map(|g| g.faces.iter().map(usize::to_string).collect::<Vec<_>>().join(" ")).collect();
        std::fs::write(to, lines.join("\n")).unwrap();
    }
    let mut all: BTreeMap<&str, usize> = BTreeMap::new();
    who.iter().filter(|w| *w != "-").for_each(|w| *all.entry(w).or_default() += 1);
    let mut best: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut wrong, mut grouped) = (0, 0);
    for g in g.groups.iter().filter(|g| g.faces.len() > 1) {
        let mut n: BTreeMap<&str, usize> = BTreeMap::new();
        g.faces.iter().filter(|f| who[**f] != "-").for_each(|f| *n.entry(&who[*f]).or_default() += 1);
        let (sum, most) = (n.values().sum::<usize>(), n.values().max().copied().unwrap_or(0));
        grouped += sum;
        wrong += sum - most;
        n.iter().filter(|(_, c)| **c == most).for_each(|(w, c)| { let b = best.entry(w).or_default(); *b = (*b).max(*c) });
    }
    let some: Vec<(&&str, &usize)> = all.iter().filter(|(_, n)| **n >= 3).collect();
    let share = some.iter().map(|(w, n)| best.get(**w).copied().unwrap_or(1) as f32 / **n as f32).sum::<f32>() / some.len() as f32;
    println!("{} faces, {} people with three or more: {:.3} of each in one group, {wrong} of {grouped} in a wrong one ({:.4}); {} groups, {} questions, {took:.1?}",
        ones.len(), some.len(), share, wrong as f32 / grouped.max(1) as f32, g.groups.iter().filter(|g| g.faces.len() > 1).count(), g.questions.len());
}
