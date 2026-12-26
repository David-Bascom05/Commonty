//! The box as a visitor of the sites it holds, for the days no device of the
//! member is on (docs/design/sites.md, A box is not trusted). It has no key and
//! judges nobody: what it saw is written for the box's storage to sign, and
//! the member's device looks for itself.

use crate::shown::Shown;
use commonty_sites::checks::{ask, verdict, Got, Verdict};
use commonty_sites::way::TUNNEL;
use commonty_storage_net::doubts::{self, Seen, DOUBT_FOR, MOST_DOUBTS};
use commonty_storage_net::wire::now;
use std::path::Path;
use std::time::Duration;

/// Each site about once in this time, by chance.
const ROUND: Duration = Duration::from_secs(30 * 60);
/// And never two requests closer than this, however many sites.
const APART: Duration = Duration::from_secs(5);
/// A box may show a new deployment before this one has it: an answer is held
/// against what this one has so much later too.
const PATIENCE: Duration = Duration::from_secs(10 * 60);

/// One look at `label`: the file that was answered with something the member
/// never signed. `wait` is called before an answer is found wrong.
pub fn look(shown: &Shown, label: &str, pick: u64, fetch: &dyn Fn(&str) -> Option<Got>, wait: &dyn Fn()) -> Option<String> {
    let wrong = |name: &str, got: &Got| {
        let kept = shown.sites.may_show(label);
        !kept.is_empty() && verdict(name, got, kept.iter().map(|d| &**d)) == Verdict::Wrong
    };
    let live = shown.sites.may_show(label).into_iter().next()?;
    for (at, name) in ask(&live, pick) {
        let Some(got) = fetch(&at).filter(|g| wrong(&name, g)) else { continue };
        wait();
        // taken down or suspended meanwhile is no doubt either
        if shown.sites.live().iter().any(|l| l == label) && wrong(&name, &got) {
            return Some(name);
        }
    }
    None
}

/// `new` among what was seen, the newest first; what is old goes.
pub fn keep(all: &mut Vec<Seen>, new: Seen) {
    all.retain(|s| new.at.saturating_sub(s.at) < DOUBT_FOR && (&s.label, &s.file) != (&new.label, &new.file));
    all.insert(0, new);
    all.truncate(MOST_DOUBTS);
}

fn random() -> u64 {
    let mut b = [0; 8];
    // the time is as good for a pick
    getrandom::getrandom(&mut b).map_or_else(|_| now(), |()| u64::from_le_bytes(b))
}

/// Looks for as long as the program runs, and writes what it saw beside
/// `doors`.
pub fn run(shown: &Shown, domain: &str, doors: &Path) {
    let to = &doubts::file(doors);
    let mut seen: Vec<Seen> = doubts::read(doors);
    loop {
        let sites = shown.sites.live();
        std::thread::sleep((ROUND / sites.len().max(1) as u32).max(APART));
        let Some(label) = sites.get(random() as usize % sites.len().max(1)) else { continue };
        let fetch = |at: &str| commonty_sites::checks::fetch(&format!("https://{label}.{domain}{at}"), TUNNEL.file).ok();
        if let Some(file) = look(shown, label, random(), &fetch, &|| std::thread::sleep(PATIENCE)) {
            eprintln!("commonty-site-box: {label} answered {file} with something else than was deployed");
            keep(&mut seen, Seen { label: label.clone(), file, at: now() });
            if let Err(e) = crate::shown::write(to, &seen) {
                eprintln!("commonty-site-box: {}: {e}", to.display());
            }
        }
    }
}
