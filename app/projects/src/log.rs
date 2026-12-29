//! A team's change log on core's saves (docs/design/layers.md, Saving): each
//! device writes files of its own, `projects/teams/<team>/<peer>/<n>` (and
//! `projects/money/...` for the team's money), so no two devices ever write
//! one name, and reads everybody's. Records can take its place behind
//! `commonty_projects::store::Log`
use commonty_app_device::saves::{NotSaved, Saves, Stamp as SaveStamp};
use commonty_projects::store::{Change, Inserted, Log, MemoryLog, Stamp};
use serde::{Deserialize, Serialize};

/// A longer file is neither written nor read. Projects' own: what core's saves
/// can take at once may grow, and other devices still read only up to this
pub const MOST_BYTES: usize = 1 << 20;
/// A file is written anew with each change until it is this long: what one
/// change costs to send
pub const FULL: usize = 64 << 10;
/// What is written at once (an import) fills a new file up to this
pub const MOST: usize = MOST_BYTES - (64 << 10);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name {
    pub team: String,
    pub money: bool,
    /// a team shared with others (together.rs): under a name no version ever
    /// showed in Files or let a person's folder have
    pub shared: bool,
    /// one project of a shared team, given to a guest (given.rs): anyone's
    /// changes, as its writer handed them on
    pub given: Option<String>,
    pub peer: u64,
    pub n: u64,
}

impl Name {
    pub fn parse(name: &str) -> Option<Name> {
        // what Files hides and what is read here are one rule
        if !commonty_app_core::apps::own_file(name) {
            return None;
        }
        let mut given = None;
        let (team, rest, money, shared) = if let Some(n) = name.strip_prefix(".commonty/projects/") {
            let (team, rest) = n.split_once('/')?;
            let rest = match rest.strip_prefix("g/") {
                Some(r) => {
                    let (project, rest) = r.split_once('/')?;
                    given = Some(project.to_string());
                    rest
                }
                None => rest.strip_prefix("s/")?,
            };
            (team, rest, false, true)
        } else {
            let (kind, n) = name.strip_prefix("projects/")?.split_once('/')?;
            let (team, rest) = n.split_once('/')?;
            (team, rest, kind == "money", false)
        };
        let mut parts = rest.split('/');
        let out = Name { team: team.into(), money, shared, given, peer: u64::from_str_radix(parts.next()?, 16).ok()?, n: parts.next()?.parse().ok()? };
        // written this way and no other: a copy's name is not one
        (parts.next().is_none() && out.to_string() == name).then_some(out)
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(project) = &self.given {
            return write!(f, ".commonty/projects/{}/g/{project}/{:016x}/{}", self.team, self.peer, self.n);
        }
        if self.shared {
            return write!(f, ".commonty/projects/{}/s/{:016x}/{}", self.team, self.peer, self.n);
        }
        write!(f, "projects/{}/{}/{:016x}/{}", if self.money { "money" } else { "teams" }, self.team, self.peer, self.n)
    }
}

/// What one file holds
#[derive(Serialize, Deserialize)]
pub struct Part {
    pub v: u32,
    pub team: String,
    pub space: String,
    pub changes: Vec<Change>,
}

impl Part {
    /// A file's text; an Err for what this app cannot read whole
    pub fn read(name: &Name, bytes: &[u8]) -> Result<Part, String> {
        #[derive(Deserialize)]
        struct Version {
            v: u32,
        }
        let v: Version = serde_json::from_slice(bytes).map_err(|e| format!("{name}: {e}"))?;
        if v.v != 1 {
            return Err("Projects was changed by a newer version of the app: update this one".into());
        }
        let p: Part = serde_json::from_slice(bytes).map_err(|e| format!("{name}: {e}"))?;
        if p.team != name.team || (name.given.is_none() && p.changes.iter().any(|c| c.stamp.peer != name.peer)) {
            return Err(format!("{name} holds another's changes"));
        }
        Ok(p)
    }
}

pub struct SavedLog {
    held: MemoryLog,
    saves: Saves,
    space: String,
    // the file being written: its name, what is in it, and its save
    at: Name,
    part: Vec<Change>,
    size: usize,
    stamp: Option<SaveStamp>,
    // written on this device and in no file yet
    unkept: Vec<Change>,
}

impl SavedLog {
    /// A log with nothing in it, whose next file is `at`
    pub fn new(saves: Saves, space: &str, at: Name) -> SavedLog {
        SavedLog { held: MemoryLog::default(), saves, space: space.into(), at, part: vec![], size: 0, stamp: None, unkept: vec![] }
    }

    /// What a file holds, taken in. This device's last file is written on
    /// with `on`, unless it is full or has another text beside it (None)
    pub fn take(&mut self, name: &Name, part: Part, on: Option<SaveStamp>) {
        for c in &part.changes {
            self.held.insert(c.clone());
        }
        if name.peer != self.at.peer || name.n < self.at.n {
            return;
        }
        let size = part.changes.iter().map(SavedLog::size_of).sum();
        if on.is_some() && size < FULL {
            self.at.n = name.n;
            (self.part, self.size, self.stamp) = (part.changes, size, on);
        } else {
            self.at.n = name.n + 1;
            (self.part, self.size, self.stamp) = (vec![], 0, None);
        }
    }

    pub fn size_of(c: &Change) -> usize {
        serde_json::to_vec(c).map_or(0, |b| b.len() + 1)
    }
}

impl Log for SavedLog {
    fn insert(&mut self, c: Change) -> Inserted {
        let out = self.held.insert(c.clone());
        if matches!(out, Inserted::New(_)) && c.stamp.peer == self.at.peer {
            self.unkept.push(c);
        }
        out
    }

    fn changes(&self) -> &[Change] {
        self.held.changes()
    }

    fn find(&self, stamp: Stamp) -> Option<&Change> {
        self.held.find(stamp)
    }

    fn keep(&mut self) -> Result<(), String> {
        while !self.unkept.is_empty() {
            let most = if self.part.is_empty() { MOST } else { FULL };
            let (mut size, mut take) = (self.size, 0);
            for c in &self.unkept {
                let n = SavedLog::size_of(c);
                if size + n > most && !(self.part.is_empty() && take == 0) {
                    break;
                }
                size += n;
                take += 1;
            }
            if take == 0 {
                self.at.n += 1;
                (self.part, self.size, self.stamp) = (vec![], 0, None);
                continue;
            }
            let changes: Vec<Change> = self.part.iter().chain(&self.unkept[..take]).cloned().collect();
            let part = Part { v: 1, team: self.at.team.clone(), space: self.space.clone(), changes };
            let bytes = serde_json::to_vec(&part).map_err(|e| e.to_string())?;
            // the others would pass it by
            if bytes.len() > MOST_BYTES {
                return Err(NotSaved::TooLarge.to_string());
            }
            self.stamp = Some(self.saves.save(&self.at.to_string(), &bytes, self.stamp).map_err(|e| e.to_string())?);
            self.part = part.changes;
            self.size = size;
            self.unkept.drain(..take);
        }
        Ok(())
    }
}
