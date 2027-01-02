//! A person's game servers shown to their friends (docs/design/games.md,
//! Friends' servers). Nothing is shown unless its owner chose it, for that
//! server. A friend is told a server's name and game, no more; one who wants to
//! join says so, and only then goes on the server's invite list, so that no
//! friend learns from it who the owner's other friends are.
//!
//! Each time a server is turned on it is shown under a new id. A wish to join
//! names that id, so one from before it was turned off opens nothing.

use crate::item::MOST_TEXT;
use crate::{Key, DAY};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Servers one person shows at once: what one item holds
pub const MOST_SHOWN: usize = 16;
/// A server's name and a game's id, at most
pub const MOST_NAME: usize = 64;
/// A friend is told again after this, so one who was away longer than a box
/// keeps an item hears of it too
pub const AGAIN: u64 = 7 * DAY;

/// One server as a friend is told of it
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    /// its name on its owner's network
    pub name: String,
    /// its game's id in the catalogue
    pub game: String,
    /// 32 bytes in hex, what a wish to join names
    pub id: String,
}

impl Shown {
    pub fn id(&self) -> Option<[u8; 32]> {
        let mut k = [0; 32];
        hex::decode_to_slice(&self.id, &mut k).ok()?;
        Some(k)
    }
    fn good(&self) -> bool {
        let plain = |s: &str| !s.is_empty() && s.len() <= MOST_NAME && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        plain(&self.name) && plain(&self.game) && self.id().is_some()
    }
}

/// The text beside `Say::Servers`
pub fn text(shown: &[Shown]) -> Result<Vec<u8>, String> {
    let t = serde_json::to_vec(shown).map_err(|e| e.to_string())?;
    if shown.len() > MOST_SHOWN || t.len() > MOST_TEXT {
        return Err(format!("Friends can see at most {MOST_SHOWN} of your servers."));
    }
    Ok(t)
}

/// Read as a stranger wrote it: anything odd and none of it counts
pub fn parse(text: &[u8]) -> Option<Vec<Shown>> {
    let v: Vec<Shown> = serde_json::from_slice(text).ok()?;
    (v.len() <= MOST_SHOWN && v.iter().all(Shown::good)).then_some(v)
}

/// The owner's choice for one server
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub on: bool,
    pub at: u64,
    pub shown: Shown,
}

/// How far a friend's joining is
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// said so, and not on the invite list yet
    Wants,
    /// put on the invite list for this, and off it when this ends
    In,
    /// taken off again: turned off, or no longer friends
    Out,
    /// the owner took them off: not let in again, nor shown it
    Kept,
}

/// One friend at one server, under the id it was shown by
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joining {
    pub id: String,
    pub step: Step,
    pub at: u64,
}

/// What a person chose to show, and who joined by it. Each of their devices
/// keeps its own, read together (`merge`)
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mine {
    /// by the server's name
    pub choices: BTreeMap<String, Choice>,
    /// by the server's name and the friend's account in hex
    pub joining: BTreeMap<String, BTreeMap<String, Joining>>,
}

/// What is to be done to one server's invite list
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Todo {
    pub add: Vec<String>,
    pub take: Vec<String>,
}

impl Mine {
    /// The later choice; of two at once the one that shows less. Of one
    /// friend's joining under one id, what the owner took off stays off
    pub fn merge(&mut self, other: &Mine) {
        for (name, c) in &other.choices {
            let order = |c: &Choice| (c.at, !c.on, c.shown.id.clone());
            match self.choices.get(name) {
                Some(mine) if order(mine) >= order(c) => {}
                _ => {
                    self.choices.insert(name.clone(), c.clone());
                }
            }
        }
        for (name, all) in &other.joining {
            for (who, j) in all {
                self.take(name, who, j);
            }
        }
    }

    fn take(&mut self, name: &str, who: &str, j: &Joining) {
        let all = self.joining.entry(name.into()).or_default();
        let better = all.get(who).is_none_or(|mine| {
            let order = |x: &Joining| (x.id == j.id && mine.id == j.id && x.step == Step::Kept, x.at, x.step, x.id.clone());
            order(j) > order(mine)
        });
        if better {
            all.insert(who.into(), j.clone());
        }
    }

    /// Shown to friends from now on, or no longer. The server's record as it
    /// is after, to keep
    pub fn choose(&self, name: &str, game: &str, on: bool, now: u64) -> Result<Choice, String> {
        let had = self.choices.get(name);
        let at = had.map_or(now, |c| now.max(c.at + 1));
        let shown = match had {
            // the same id for as long as it stays on
            Some(c) if c.on == on || !on => c.shown.clone(),
            _ => Shown { name: name.into(), game: game.into(), id: hex::encode(crate::random::<32>()?) },
        };
        if !shown.good() {
            return Err("That server cannot be shown.".into());
        }
        if on && !had.is_some_and(|c| c.on) {
            let mut all: Vec<Shown> = self.choices.values().filter(|c| c.on).map(|c| c.shown.clone()).collect();
            all.push(shown.clone());
            text(&all)?;
        }
        Ok(Choice { on, at, shown })
    }

    fn step(&self, name: &str, who: &str, id: &str) -> Option<Step> {
        self.joining.get(name)?.get(who).filter(|j| j.id == id).map(|j| j.step)
    }

    /// What this friend is told of: what is on, without what the owner took
    /// them off
    pub fn told(&self, friend: &Key) -> Vec<Shown> {
        let who = hex::encode(friend);
        let on = self.choices.values().filter(|c| c.on);
        on.filter(|c| self.step(&c.shown.name, &who, &c.shown.id) != Some(Step::Kept)).map(|c| c.shown.clone()).take(MOST_SHOWN).collect()
    }

    /// A friend wants to join what was shown under `id`: the server's name and
    /// their joining, to keep. None when it is not shown so now, or to them
    pub fn wants(&self, friend: &Key, id: &[u8; 32], now: u64) -> Option<(String, Joining)> {
        let (who, id) = (hex::encode(friend), hex::encode(id));
        let c = self.choices.values().find(|c| c.on && c.shown.id == id)?;
        let new = match self.step(&c.shown.name, &who, &id) {
            None => true,
            // friends again since
            Some(Step::Out) => true,
            Some(Step::Wants | Step::In | Step::Kept) => false,
        };
        new.then(|| (c.shown.name.clone(), Joining { id, step: Step::Wants, at: now }))
    }

    /// How it stands for someone the owner took off the server: they do not get
    /// in by this showing again. None when it is not shown
    pub fn keep_off(&self, name: &str, now: u64) -> Option<Joining> {
        let c = self.choices.get(name).filter(|c| c.on)?;
        Some(Joining { id: c.shown.id.clone(), step: Step::Kept, at: now })
    }

    /// Who is to be put on or taken off the invite list of `name`, given who is
    /// a friend now
    pub fn todo(&self, name: &str, friend: &dyn Fn(&str) -> bool) -> Todo {
        let on = self.choices.get(name).filter(|c| c.on).map(|c| c.shown.id.as_str());
        let mut t = Todo::default();
        for (who, j) in self.joining.get(name).into_iter().flatten() {
            let stands = on == Some(j.id.as_str()) && friend(who);
            match j.step {
                Step::Wants if stands => t.add.push(who.clone()),
                Step::Wants | Step::In if !stands => t.take.push(who.clone()),
                _ => {}
            }
        }
        t
    }
}
