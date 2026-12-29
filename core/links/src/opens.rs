//! Links that open so many times and then no more, as this door counts them. An
//! opening is a browser's: it makes up a number for it, and with that number
//! what it opened is given to it again for a while, so that an answer cut short
//! costs nobody the link, until the door stops. It is written down before the first byte is sent, so
//! that a box that stops in between does not give it once more.
//!
//! A promise an honest box keeps, not a lock: whoever opened it has it.

use crate::door::{read, write};
use crate::link::Key;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// Beside the openings' own file.
const AWAY: &str = "opens-away";
/// Openings a link may be made for.
pub const MOST_OPENS: u32 = 10;
/// Openings a door remembers, of all members: past it nothing more is opened.
const MOST_HELD: usize = 200_000;
/// Openings a door remembers besides, of members it dropped. With those above
/// the file stays well under what is read at the start.
const MOST_AWAY: usize = 100_000;
/// Bytes of either file.
const MOST_READ: u64 = 64 << 20;
/// How long a browser gets what it opened again, in seconds.
pub const LASTS: u64 = 600;

/// By link: the SHA-256 of each opening's number, and when it was by the clock
/// of the door that runs. None: before that door began, so nobody knows how long
/// ago, and it is given to nobody again.
type All = BTreeMap<String, Vec<(String, Option<u64>)>>;

/// By account, hex: the opened links of members this door dropped to make room.
type Away = BTreeMap<String, BTreeSet<String>>;

fn lasts(at: Option<u64>, now: u64) -> bool {
    at.is_some_and(|at| now.saturating_sub(at) < LASTS)
}

pub struct Opens {
    file: PathBuf,
    held: Mutex<All>,
    /// Locked after `held`, never before.
    away: Mutex<Away>,
}

impl Opens {
    pub(crate) fn new(file: PathBuf) -> io::Result<Opens> {
        let mut held = match read(&file, MOST_READ) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => All::new(),
            // not read is not never opened
            Err(e) => return Err(e),
        };
        held.values_mut().flatten().for_each(|(_, at)| *at = None);
        let away = match read(&file.with_file_name(AWAY), MOST_READ) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Away::new(),
            Err(e) => return Err(e),
        };
        Ok(Opens { file, held: Mutex::new(held), away: Mutex::new(away) })
    }

    fn all(&self) -> MutexGuard<'_, All> {
        self.held.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether it was opened as often as it may be, and nobody who did still
    /// gets it.
    pub fn over(&self, link: &Key, most: u32, now: u64) -> bool {
        self.all().get(&hex::encode(link)).is_some_and(|o| o.len() >= most.min(MOST_OPENS) as usize && !o.iter().any(|(_, at)| lasts(*at, now)))
    }

    /// Whether what it holds is given to the browser of this number: counted
    /// the first time. An error: it cannot be written down, so not now.
    pub(crate) fn open(&self, link: &Key, number: &Key, most: u32, now: u64) -> io::Result<bool> {
        let (link, number) = (hex::encode(link), hex::encode(Sha256::digest(number)));
        let mut all = self.all();
        let had = all.get(&link).map_or(&[][..], |o| o.as_slice());
        if let Some((_, at)) = had.iter().find(|(n, _)| *n == number) {
            return Ok(lasts(*at, now));
        }
        if had.len() >= most.min(MOST_OPENS) as usize {
            return Ok(false);
        }
        // those of members who are away have room of their own
        let away: usize = self.gone().values().flatten().filter_map(|l| all.get(l)).map(Vec::len).sum();
        if all.values().map(Vec::len).sum::<usize>().saturating_sub(away) >= MOST_HELD {
            return Err(io::Error::other("too many openings are remembered"));
        }
        let mut next = all.clone();
        next.entry(link).or_default().push((number, Some(now)));
        write(&self.file, &serde_json::to_vec(&next)?)?;
        *all = next;
        Ok(true)
    }

    /// How often each of these was opened, of those that were, and when last by
    /// this door's clock: 0 for before it began.
    pub fn opened(&self, links: &mut dyn Iterator<Item = &String>) -> BTreeMap<String, (usize, u64)> {
        let all = self.all();
        links.filter_map(|l| Some((l.clone(), all.get(l).map(|o| (o.len(), o.iter().filter_map(|(_, at)| *at).max().unwrap_or(0)))?))).collect()
    }

    fn gone(&self) -> MutexGuard<'_, Away> {
        self.away.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn put(&self, away: &mut Away, next: Away) -> io::Result<()> {
        write(&self.file.with_file_name(AWAY), &serde_json::to_vec(&next)?)?;
        *away = next;
        Ok(())
    }

    /// Before a member is dropped: which of their links were opened is kept
    /// until they are back. An error: it is not, so the member stays.
    pub(crate) fn leave(&self, account: &Key, links: &mut dyn Iterator<Item = &String>) -> io::Result<()> {
        let all = self.all();
        let opened: BTreeSet<String> = links.filter(|l| all.contains_key(*l)).cloned().collect();
        let mut away = self.gone();
        if opened.is_empty() {
            return Ok(());
        }
        let mut next = away.clone();
        next.entry(hex::encode(account)).or_default().extend(opened);
        if next.values().flatten().filter_map(|l| all.get(l)).map(Vec::len).sum::<usize>() > MOST_AWAY {
            return Err(io::Error::other("too many openings of members who are away are remembered"));
        }
        self.put(&mut away, next)
    }

    /// Members whose index is here again: it says which of their links there are.
    pub(crate) fn back(&self, here: &dyn Fn(&str) -> bool) {
        let mut away = self.gone();
        if away.keys().any(|a| here(a)) {
            let next = away.iter().filter(|(a, _)| !here(a)).map(|(a, l)| (a.clone(), l.clone())).collect();
            // not written: kept a while longer
            let _ = self.put(&mut away, next);
        }
    }

    /// Forgets the links that are named no more, but for those of members who
    /// are away.
    pub(crate) fn keep(&self, named: &dyn Fn(&str) -> bool) {
        let mut all = self.all();
        let away: BTreeSet<String> = self.gone().values().flatten().cloned().collect();
        let named = |l: &str| named(l) || away.contains(l);
        if all.keys().all(|l| named(l)) {
            return;
        }
        let next: All = all.iter().filter(|(l, _)| named(l)).map(|(l, o)| (l.clone(), o.clone())).collect();
        if serde_json::to_vec(&next).is_ok_and(|b| write(&self.file, &b).is_ok()) {
            *all = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(a: usize, b: usize) -> Key {
        let mut k = [7; 32];
        k[..8].copy_from_slice(&(a as u64).to_be_bytes());
        k[8..16].copy_from_slice(&(b as u64).to_be_bytes());
        k
    }

    /// `links` of member `a`, each opened `each` times.
    fn opened(opens: &Opens, a: usize, links: usize, each: usize) -> Vec<String> {
        let names: Vec<String> = (0..links).map(|l| hex::encode(key(a, l))).collect();
        let one = |n| (hex::encode(key(n, a)), Some(1_000_000_000_000));
        opens.all().extend(names.iter().map(|l| (l.clone(), (0..each).map(one).collect())));
        names
    }

    #[test]
    fn a_door_starts_again_with_as_many_openings_as_it_may_hold() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("opens");
        // however often each link was opened
        for each in [MOST_OPENS as usize, 1] {
            let _ = (std::fs::remove_file(&file), std::fs::remove_file(dir.path().join(AWAY)));
            let opens = Opens::new(file.clone()).unwrap();
            // one member after another is dropped, until no more may be
            let room = MOST_AWAY / (1000 * each);
            for a in 0..=room {
                let names = opened(&opens, a, 1000, each);
                assert_eq!(opens.leave(&key(a, 0), &mut names.iter()).is_ok(), a < room, "{a} of {room}, {each} openings a link");
            }
            // and those who are here open as many as they may
            opens.all().retain(|l, _| !l.starts_with(&hex::encode(key(room, 0))[..16]));
            opened(&opens, usize::MAX, MOST_HELD / each - 1, each);
            for n in 0..each {
                assert!(opens.open(&key(1, usize::MAX), &key(n, 1), MOST_OPENS, 5).unwrap());
            }
            assert!(opens.open(&key(2, usize::MAX), &key(1, 1), 1, 5).is_err(), "no more than it may");
            let size = std::fs::metadata(&file).unwrap().len();
            assert!(size < MOST_READ, "{size} bytes");
            drop(opens);
            assert!(Opens::new(file.clone()).unwrap().over(&key(0, 0), each as u32, 5), "it is still known");
        }
    }
}
