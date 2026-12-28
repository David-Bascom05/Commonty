// What a member chose to hear of (git.md, Notifications), among their own
// private files, so every device of theirs goes by it: an empty file for each
// choice, its name saying it, which a list of names tells without asking a box
//   git/~heard/<place>/watch-<word>        how a repository is watched
//   git/~heard/<place>/<number>-<word>     one thread: "follow" or "mute"
// A place is "owner/repo" (the repository's key), or an organisation's record
// and the repository's id in it, which a new name does not change.

use super::Watch;
use crate::storage::Storage;
use std::collections::BTreeMap;

const DIR: &str = "git/~heard/";

/// What was said of one place
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub watch: Option<Watch>,
    // a thread's number, and whether all of it is heard or nothing
    pub threads: BTreeMap<u64, bool>,
}

fn thread_word(follow: bool) -> &'static str {
    if follow { "follow" } else { "mute" }
}

// of two devices' choices for one thing the later counts, then the name
fn read(c: &dyn Storage, under: &str) -> BTreeMap<String, Said> {
    let mut files: Vec<(u64, String)> = c.list().into_iter().filter(|l| !l.conflict && l.path.starts_with(under)).map(|l| (l.time, l.path)).collect();
    files.sort();
    let mut out: BTreeMap<String, Said> = BTreeMap::new();
    for (_, path) in files {
        let Some((place, said)) = path[DIR.len()..].rsplit_once('/') else { continue };
        let Some((what, word)) = said.split_once('-') else { continue };
        let at = out.entry(place.to_string()).or_default();
        match (what, what.parse::<u64>(), word) {
            ("watch", _, w) => at.watch = Watch::of(w).or(at.watch),
            (_, Ok(n), "follow" | "mute") => {
                at.threads.insert(n, word == "follow");
            }
            _ => {}
        }
    }
    out
}

/// Every choice, by place
pub fn all(c: &dyn Storage) -> BTreeMap<String, Said> {
    read(c, DIR)
}

/// The choices of one place
pub fn of(c: &dyn Storage, place: &str) -> Said {
    read(c, &format!("{DIR}{place}/")).remove(place).unwrap_or_default()
}

// one thing said in a word, or no longer: the new word first, so stopped
// between the two it is the later that counts
fn say(c: &mut dyn Storage, place: &str, what: &str, word: Option<&str>) -> Result<(), String> {
    let start = format!("{DIR}{place}/{what}-");
    let new = word.map(|w| format!("{start}{w}"));
    let old: Vec<String> = c.list().into_iter().map(|l| l.path).filter(|p| p.starts_with(&start)).collect();
    if let Some(n) = new.as_ref().filter(|n| !old.contains(n)) {
        c.put(n, b"")?;
    }
    for o in old.into_iter().filter(|o| Some(o) != new.as_ref()) {
        c.delete(&o)?;
    }
    Ok(())
}

/// How a place is watched from now on
pub fn watch(c: &mut dyn Storage, place: &str, w: Watch) -> Result<(), String> {
    say(c, place, "watch", Some(&w.word()))
}

/// One thread followed or muted; None: as its repository is watched
pub fn thread(c: &mut dyn Storage, place: &str, number: u64, follow: Option<bool>) -> Result<(), String> {
    say(c, place, &number.to_string(), follow.map(thread_word))
}

/// What was said of a repository goes with it to its new name
pub fn renamed(c: &mut dyn Storage, from: &str, to: &str) -> Result<(), String> {
    if from == to {
        return Ok(());
    }
    let said = of(c, from);
    if let Some(w) = said.watch {
        watch(c, to, w)?;
    }
    for (n, follow) in said.threads {
        thread(c, to, n, Some(follow))?;
    }
    forget(c, from)
}

/// A repository is gone: a later one of its name is as any new one
pub fn forget(c: &mut dyn Storage, place: &str) -> Result<(), String> {
    let under = format!("{DIR}{place}/");
    let there: Vec<String> = c.list().into_iter().map(|l| l.path).filter(|p| p.starts_with(&under)).collect();
    for p in there {
        c.delete(&p)?;
    }
    Ok(())
}
