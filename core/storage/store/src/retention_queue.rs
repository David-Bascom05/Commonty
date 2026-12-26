//! When the retention daemon next looks at each pending retirement, and how
//! much one round of it does. The journal (`retention_lifecycle`) stays the
//! authority: the queue only says where to look, an entry that names nothing
//! pending is dropped, and a lost one is put back from the journal. Nothing
//! here decides that anything may go.
use std::{io, path::Path, time::Duration};

const DIR: &str = ".retained-v1/due";
/// One directory of entries per hour. An entry is put in the first hour that
/// begins no earlier than its time, so all of an hour's entries are due once
/// the hour is, and the next due one is found without reading the others.
const BUCKET: u64 = 3600;
/// What a round may spend before it stops for the daemon to rest as long: in
/// time, and in bytes read. A box's disks and authority lock are its people's
/// first.
#[derive(Clone, Copy)]
pub struct Budget { pub time: Duration, pub bytes: u64 }
pub const ROUND: Budget = Budget { time: Duration::from_secs(2), bytes: 64 * 1024 * 1024 };
/// Items in hand at once: each may hold a canonical-reference audit open
/// (`retention::collect_object` keeps at most this many).
pub const IN_HAND: usize = 32;

pub(crate) fn bucket(at: u64) -> u64 { at.div_ceil(BUCKET).saturating_mul(BUCKET) }

/// Look at `key` at `at` (0: as soon as can be). Not flushed: what a crash
/// loses is put back from the journal.
pub(crate) fn add(root: &Path, key: &str, at: u64) -> io::Result<()> {
    let directory = crate::retention::checked(root, &format!("{DIR}/{}", bucket(at)))?;
    std::fs::create_dir_all(&directory)?;
    let entry = directory.join(key);
    match std::fs::File::create_new(&entry) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    // the box's accounting of its disk looks at them again
    for changed in [root.join(DIR).as_path(), &directory, &entry] { crate::note_change(changed); }
    Ok(())
}

pub(crate) fn remove(root: &Path, key: &str, bucket: u64) -> io::Result<()> {
    let directory = crate::retention::checked(root, &format!("{DIR}/{bucket}"))?;
    match crate::nofollow::remove_file(directory.join(key)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    // refused while it holds anything else
    let _ = crate::nofollow::remove_dir(directory);
    Ok(())
}

/// Up to `max` entries due at `now`, as (bucket, key), the longest due first.
/// New retirements (bucket 0, not yet anchored in signed time) take no more
/// than half while others wait, so neither holds the other back.
pub(crate) fn due(root: &Path, now: u64, max: usize) -> io::Result<Vec<(u64, String)>> {
    let base = crate::retention::checked(root, DIR)?;
    let entries = match crate::nofollow::read_dir(&base) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    // at most one per hour of the 90 days ahead, and a few behind
    let mut buckets = Vec::new();
    for entry in entries {
        if let Ok(bucket) = entry?.file_name().to_string_lossy().parse::<u64>() {
            if bucket <= now { buckets.push(bucket); }
        }
    }
    buckets.sort_unstable();
    let (mut new, mut old) = (Vec::new(), Vec::new());
    for bucket in buckets {
        let into = if bucket == 0 { &mut new } else { &mut old };
        if into.len() >= max { if bucket == 0 { continue; } break; }
        let directory = base.join(bucket.to_string());
        let before = into.len();
        for entry in crate::nofollow::read_dir(&directory)? {
            into.push((bucket, entry?.file_name().to_string_lossy().into_owned()));
            if into.len() >= max { break; }
        }
        if into.len() == before { let _ = crate::nofollow::remove_dir(&directory); }
    }
    Ok(share(new, old, max))
}
fn share<T>(mut new: Vec<T>, mut old: Vec<T>, max: usize) -> Vec<T> {
    new.truncate(max - old.len().min(max / 2));
    old.truncate(max - new.len());
    new.extend(old);
    new
}
/// How long the daemon rests after a round that took `worked`: as long again
/// while more is due, so half the time is left to people.
pub fn rest(round: &Round, worked: Duration, every: Duration) -> Duration {
    match round {
        Round::More => worked.min(ROUND.time),
        Round::Waiting => Duration::from_millis(25),
        Round::Idle => every,
    }
}

/// What became of one item.
pub enum Step {
    /// done, or put off to a later time
    Moved,
    /// still in hand: an audit it waits for is not through
    Waiting,
    /// signed time cannot be had now: no use asking for the next item
    Stop,
}

/// The daemon's work as a round sees it: the box's journal, and in tests a
/// simulated one over years.
pub trait Work {
    type Item;
    /// up to `max` due items
    fn take(&mut self, max: usize) -> io::Result<Vec<Self::Item>>;
    fn step(&mut self, item: &Self::Item) -> Step;
    /// the round's budget is spent
    fn spent(&mut self) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Round {
    /// nothing due: sleep until the next round
    Idle,
    /// all in hand waits for an audit: come back shortly
    Waiting,
    /// the budget is spent and more is due: rest as long, then go on
    More,
}

/// One round: due items until none is left or the budget is spent; at least
/// one, however small the budget.
pub fn round<W: Work>(work: &mut W) -> io::Result<Round> {
    loop {
        let items = work.take(IN_HAND)?;
        if items.is_empty() { return Ok(Round::Idle); }
        let mut moved = false;
        for item in &items {
            match work.step(item) {
                Step::Moved => moved = true,
                Step::Waiting => {}
                Step::Stop => return Ok(Round::Idle),
            }
            if work.spent() { return Ok(Round::More); }
        }
        if !moved { return Ok(Round::Waiting); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, VecDeque};

    #[test]
    fn due_entries_come_oldest_first_and_new_ones_take_half_at_most() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for i in 0..40 { add(root, &format!("new{i}"), 0).unwrap(); }
        for (key, at) in [("third", 9 * BUCKET), ("first", 1), ("second", 2 * BUCKET), ("later", 100 * BUCKET)] { add(root, key, at).unwrap(); }
        let got = due(root, 50 * BUCKET, 8).unwrap();
        let keys: Vec<&str> = got.iter().map(|(_, k)| k.as_str()).collect();
        assert_eq!(keys.iter().filter(|k| k.starts_with("new")).count(), 5, "{keys:?}");
        assert_eq!(&keys[5..], ["first", "second", "third"]);
        // never before its time: an entry's hour begins no earlier than it
        assert!(due(root, 1, 8).unwrap().iter().all(|(b, _)| *b == 0));
        for (bucket, key) in due(root, u64::MAX - BUCKET, 100).unwrap() { remove(root, &key, bucket).unwrap(); }
        assert!(due(root, u64::MAX - BUCKET, 100).unwrap().is_empty());
        assert_eq!(std::fs::read_dir(root.join(DIR)).unwrap().count(), 0, "empty hours are dropped");
    }

    // What one item costs a box, in ms: a signed time asked of the public
    // operators; reclaiming a version, with its share of the pin audit, the
    // walk for other names and the accounting passes a disk of a million
    // entries takes (measured apart, and rounded up several times over).
    const ASK: u64 = 300;
    const VERSION: u64 = 1500;
    const DAY: u64 = 86400;
    const NINETY: u64 = 90 * DAY;
    /// (id, the commit whose retirement must be done first)
    #[derive(Clone, Copy)]
    struct Task { id: u64, after: Option<u64>, due: Option<u64>, version: bool }
    #[derive(Default)]
    struct Box_ {
        now_ms: u64,
        spent_ms: u64,
        queue: BTreeMap<u64, VecDeque<Task>>,
        commits: std::collections::HashSet<u64>,
        worst: u64,
        gone: u64,
        /// taken and not yet moved: still in the queue, as on a disk
        hand: VecDeque<Task>,
    }
    impl Box_ {
        fn now(&self) -> u64 { self.now_ms / 1000 }
        fn work(&mut self, ms: u64) { self.now_ms += ms; self.spent_ms += ms; }
        fn put(&mut self, at: u64, task: Task) { self.queue.entry(bucket(at)).or_default().push_back(task); }
        /// what a round left in hand is where it was
        fn put_back(&mut self) {
            while let Some(t) = self.hand.pop_back() { self.queue.entry(bucket(t.due.unwrap_or(0))).or_default().push_front(t); }
        }
    }
    impl Work for Box_ {
        type Item = Task;
        fn take(&mut self, max: usize) -> io::Result<Vec<Task>> {
            self.put_back();
            let now = self.now();
            let mut new = Vec::new();
            let mut old = Vec::new();
            let due: Vec<u64> = self.queue.range(..=now).map(|(b, _)| *b).collect();
            for bucket in due {
                let into = if bucket == 0 { &mut new } else { &mut old };
                let entries = self.queue.get_mut(&bucket).unwrap();
                while into.len() < max { match entries.pop_front() { Some(t) => into.push(t), None => break } }
                if entries.is_empty() { self.queue.remove(&bucket); }
            }
            let taken = share(new.clone(), old.clone(), max);
            // what was not taken stays where it was
            for t in new.into_iter().chain(old) {
                if !taken.iter().any(|x| x.id == t.id) { let at = t.due.unwrap_or(0); self.queue.entry(bucket(at)).or_default().push_front(t); }
            }
            let mut taken = taken;
            taken.sort_by_key(|t| t.version);
            self.hand = taken.iter().copied().collect();
            Ok(taken)
        }
        fn step(&mut self, task: &Task) -> Step {
            let task = *task;
            self.hand.retain(|t| t.id != task.id);
            let now = self.now();
            match task.due {
                None => {
                    self.work(ASK);
                    let due = self.now() + NINETY;
                    self.put(due, Task { due: Some(due), ..task });
                }
                Some(due) if due > now => self.put(due, task),
                Some(due) => {
                    self.work(ASK);
                    if task.after.is_some_and(|c| self.commits.contains(&c)) {
                        self.put(now + ((now - due) / 2).clamp(600, DAY), task);
                    } else {
                        if task.version { self.work(VERSION); } else { self.commits.remove(&task.id); }
                        self.gone += 1;
                        self.worst = self.worst.max(self.now() - due);
                    }
                }
            }
            Step::Moved
        }
        fn spent(&mut self) -> bool { self.spent_ms >= ROUND.time.as_millis() as u64 }
    }

    /// 1,000 saves a day, all members and every mail and import batch counted,
    /// five retirements each, for two years and the 90 days after: everything
    /// is gone within a day of coming due, and nothing before. A fifth of each
    /// day's saves come in one import.
    #[test]
    fn a_thousand_saves_a_day_for_two_years_are_gone_within_a_day_of_due() {
        const SAVES: u64 = 1000;
        const DAYS: u64 = 730;
        let every = Duration::from_secs(60);
        let mut disk = Box_::default();
        let (mut saves, mut ids) = (0u64, 0u64);
        let next_save = |saves: u64| {
            let (day, n) = (saves / SAVES, saves % SAVES);
            // 800 through the day, 200 at once at noon
            1 + day * DAY + if n < 200 { DAY / 2 } else { (n - 200) * (DAY / 800) }
        };
        let mut order: Vec<u64> = (0..SAVES).map(next_save).collect();
        order.sort_unstable();
        let at = |saves: u64| order[(saves % SAVES) as usize] + (saves / SAVES) * DAY;
        while saves < SAVES * DAYS || !disk.queue.is_empty() {
            while saves < SAVES * DAYS && at(saves) <= disk.now() {
                // two commits and three versions, one waiting for each commit
                let first = ids;
                for (n, (version, after)) in [(false, None), (false, None), (true, Some(first)), (true, Some(first + 1)), (true, None)].into_iter().enumerate() {
                    disk.put(0, Task { id: first + n as u64, after, due: None, version });
                }
                disk.commits.extend([first, first + 1]);
                ids += 5;
                saves += 1;
            }
            disk.spent_ms = 0;
            let started = disk.now_ms;
            let done = round(&mut disk).unwrap();
            disk.put_back();
            let worked = Duration::from_millis(disk.now_ms - started);
            disk.now_ms += rest(&done, worked, every).as_millis() as u64;
            assert!(disk.now() < (DAYS + 92) * DAY, "{} waiting after the last came due", disk.queue.values().map(VecDeque::len).sum::<usize>());
        }
        assert_eq!(disk.gone, SAVES * DAYS * 5);
        eprintln!("longest from due to gone: {} s", disk.worst);
        assert!(disk.worst <= DAY, "from due to gone: {} s", disk.worst);
    }
}
