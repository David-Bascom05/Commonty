//! Undo (docs/design/projects.md, Undo): each action's writes are held with
//! what stood before them, until the lock. Undoing writes the old values
//! again, as changes like any other: they sync, they are judged, and nothing
//! is taken out of the log. A field somebody else changed since is left as
//! they have it. What an action made is marked deleted, never erased
use crate::notify::{NoteState, Personal};
use crate::store::{Entity, Key, Stamp};
use crate::Workspace;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// How many actions back undo goes
const MOST: usize = 100;

/// One register an action wrote
pub(crate) struct Wrote {
    pub team: String,
    /// in the team's money records
    pub money: bool,
    pub key: Key,
    pub before: Option<Value>,
    /// the write that stood there
    pub was: Option<Stamp>,
    pub value: Value,
    pub stamp: Stamp,
}

/// A team, whether its money records, what goes back there, and the writes
type Set<'a> = (usize, bool, Vec<&'a Wrote>, Vec<(Key, Value)>);

/// One action, as undo needs it
struct Step {
    wrote: Vec<Wrote>,
    /// the person's own file before and after
    you: Option<Box<(Personal, Personal)>>,
}

#[derive(Default)]
pub(crate) struct Undo {
    /// what the action under way wrote, while there is one to undo
    pub(crate) now: Option<Vec<Wrote>>,
    done: Vec<Step>,
    undone: Vec<Step>,
}

/// Not a person's change to take back: looks at things (a note read by
/// opening it too, how a list is shown), timers, and a new team
fn passes(what: &str, a: &Value) -> bool {
    let read = what == "note" && a.get("action").and_then(|x| x.as_str()) == Some("read");
    read || matches!(what, "home" | "inbox" | "alarms" | "previews" | "newTeam" | "moveTeam" | "followGit" | "mergedHere" | "timerStart" | "shape" | "draft" | "remind")
}

/// Actions that change the person's own file
fn yours(what: &str) -> bool {
    matches!(what, "note" | "readAll" | "subscribe" | "subscribeProject" | "favourite" | "mute" | "setReach" | "saveView" | "deleteView" | "undo" | "redo")
}

/// What undo puts back of the person's own file: not the notes themselves
fn slim(p: &Personal) -> Personal {
    Personal { v: p.v, subs: p.subs.clone(), projects: p.projects.clone(), state: p.state.clone(), settings: p.settings.clone(), views: p.views.clone(), ..Default::default() }
}

/// The field whose first write makes a record, and the one that takes it away
fn made(key: &Key) -> Option<&'static str> {
    let gone = match (key.entity, key.field.as_str()) {
        (Entity::Relation, "relation") | (Entity::Link, "link") => "removed",
        (Entity::Issue | Entity::Comment | Entity::Time | Entity::Cost, "created")
        | (Entity::Update, "update")
        | (Entity::View, "view" | "issue" | "initiative" | "project")
        | (Entity::Field, "def")
        | (Entity::Label | Entity::Status | Entity::Project | Entity::Milestone, "name") => "deleted",
        _ => return None,
    };
    Some(gone)
}

/// The writes that take `w` back
fn back(wrote: &[Wrote]) -> Vec<(&Wrote, Key, Value)> {
    let new: HashSet<(&str, bool, Entity, &str)> = wrote.iter().filter(|w| w.before.is_none() && made(&w.key).is_some()).map(|w| (w.team.as_str(), w.money, w.key.entity, w.key.id.as_str())).collect();
    let mut out = vec![];
    let mut seen = HashSet::new();
    for w in wrote.iter().rev() {
        let of = (w.team.as_str(), w.money, w.key.entity, w.key.id.as_str());
        // a number stays its issue's: written down, it still finds it
        if w.key.entity == Entity::Issue && w.key.field == "number" {
            continue;
        }
        if new.contains(&of) {
            if let (None, Some(gone)) = (&w.before, made(&w.key)) {
                out.push((w, Key::new(w.key.entity, &w.key.id, gone), json!(true)));
            }
            continue;
        }
        let value = match &w.before {
            // Git's word for a status was for then: what comes back is the person's
            Some(v) if w.key.field == "status" => json!(crate::links::status_of(v)),
            Some(v) => v.clone(),
            // a recurring issue's record names its author, so it is stopped
            None if w.key.entity == Entity::Template => {
                let mut v = w.value.clone();
                v["stopped"] = json!(true);
                v
            }
            // unset, which for some switches means on
            None => Value::Null,
        };
        // written twice by one action: the last write's place, and what stood
        // before the first
        if seen.insert((of, w.key.field.as_str())) {
            out.push((w, w.key.clone(), value));
        } else if let Some(o) = out.iter_mut().find(|(o, k, _)| o.team == w.team && o.money == w.money && *k == w.key) {
            o.2 = value;
        }
    }
    out
}

impl Undo {
    /// A team that is put away takes its steps with it
    pub(crate) fn forget(&mut self, team: &str) {
        for steps in [&mut self.done, &mut self.undone] {
            steps.retain(|s| s.wrote.iter().all(|w| w.team != team));
        }
    }

    // what stood before `of` stands again under new stamps, held from `from`
    // on: the steps that wrote it know it by those
    fn stands_again(&mut self, of: &[&Wrote], from: usize) {
        let new: HashMap<(Key, Stamp), Stamp> = self.now.iter().flat_map(|n| &n[from..]).zip(of).filter(|(n, w)| n.key == w.key).filter_map(|(n, w)| Some(((w.key.clone(), w.was?), n.stamp))).collect();
        let Some(like) = of.first() else { return };
        for x in self.done.iter_mut().chain(&mut self.undone).flat_map(|s| &mut s.wrote).filter(|x| x.team == like.team && x.money == like.money) {
            if let Some(s) = new.get(&(x.key.clone(), x.stamp)) {
                x.stamp = *s;
            }
        }
    }
}

impl Workspace {
    /// One action, its writes held for undo
    pub(crate) fn held(&mut self, a: &Value, act: impl FnOnce(&mut Workspace) -> Result<Value, String>) -> Result<Value, String> {
        let what = a.get("do").and_then(|d| d.as_str()).unwrap_or("");
        if passes(what, a) {
            return act(self);
        }
        self.undo.now = Some(vec![]);
        let you = yours(what).then(|| slim(&self.personal));
        let out = act(self);
        let wrote = self.undo.now.take().unwrap_or_default();
        let you = you.map(|b| Box::new((b, slim(&self.personal)))).filter(|y| y.0 != y.1);
        if wrote.is_empty() && you.is_none() {
            return out;
        }
        let step = Step { wrote, you };
        if what == "undo" {
            self.undo.undone.push(step);
            return out;
        }
        if what != "redo" {
            self.undo.undone.clear();
        }
        self.undo.done.push(step);
        if self.undo.done.len() > MOST {
            self.undo.done.remove(0);
        }
        out
    }

    /// The last action taken back, or (`redo`) the last one undone done again.
    /// Its answer names the issues it changed
    pub(crate) fn step_back(&mut self, redo: bool, now: i64) -> Result<Value, String> {
        loop {
            let Some(step) = (if redo { self.undo.undone.pop() } else { self.undo.done.pop() }) else {
                return Err(if redo { "Nothing to redo" } else { "Nothing to undo" }.into());
            };
            // one save a team, however many issues the action changed
            let (mut theirs, mut keys, mut n) = (false, vec![], 0);
            let mut sets: Vec<Set> = vec![];
            for (w, key, value) in back(&step.wrote) {
                let Ok(t) = self.at(&w.team) else { continue };
                let team = if w.money { self.extras.money.get(&w.team) } else { Some(&self.teams[t].team) };
                let Some(r) = team.and_then(|x| x.reg(&w.key)) else { continue };
                if r.stamp != w.stamp {
                    // changed since: by this device, an action undone already;
                    // by another, theirs stays
                    theirs |= r.device != self.device;
                    continue;
                }
                let at = sets.iter().position(|s| s.0 == t && s.1 == w.money).unwrap_or_else(|| {
                    sets.push((t, w.money, vec![], vec![]));
                    sets.len() - 1
                });
                sets[at].2.push(w);
                sets[at].3.push((key, value));
            }
            for (t, money, of, writes) in sets {
                n += writes.len();
                let from = self.undo.now.as_ref().map_or(0, |n| n.len());
                let id = self.teams[t].team.id.clone();
                if money {
                    self.money_write(&id, now, writes)?;
                } else {
                    self.write(t, now, writes);
                }
                self.undo.stands_again(&of, from);
                for w in of.iter().filter(|w| !money && w.key.entity == Entity::Issue) {
                    if let Some(k) = self.teams[t].team.issue(&w.key.id).map(|i| self.key(t, &i)).filter(|k| !keys.contains(k)) {
                        keys.push(k);
                    }
                }
            }
            if let Some(you) = &step.you {
                if self.you_back(&you.0, &you.1, now) {
                    n += 1;
                    self.save_personal()?;
                }
            }
            if n > 0 {
                return Ok(json!({ "keys": keys }));
            }
            if theirs {
                return Err("Changed on another device since, so it stays".into());
            }
        }
    }

    // what the person's own file held `before` an action, put back where
    // nothing else changed it since. Whether anything was
    fn you_back(&mut self, before: &Personal, after: &Personal, now: i64) -> bool {
        let p = &mut self.personal;
        let was = p.clone();
        for (id, s) in &after.state {
            let b = before.state.get(id);
            if b != Some(s) && p.state.get(id) == Some(s) {
                p.state.insert(id.clone(), b.cloned().unwrap_or_else(NoteState::default));
            }
        }
        for (mine, b, a) in [(&mut p.subs, &before.subs, &after.subs), (&mut p.projects, &before.projects, &after.projects)] {
            for (id, s) in a {
                if b.get(id) == Some(s) || !mine.get(id).is_some_and(|m| (m.on, m.manual) == (s.on, s.manual)) {
                    continue;
                }
                // one never chosen before was the other way: written, as an
                // entry taken out would come back from another device
                let old = b.get(id).cloned().unwrap_or(crate::notify::Sub { on: !s.on, ..s.clone() });
                mine.insert(id.clone(), crate::notify::Sub { at: now.max(s.at + 1), ..old });
            }
        }
        let set = |s: &crate::notify::Settings| (s.reach.clone(), s.muted.clone(), s.off.clone());
        if set(&before.settings) != set(&after.settings) && set(&p.settings) == set(&after.settings) {
            p.settings = crate::notify::Settings { at: now.max(p.settings.at + 1), ..before.settings.clone() };
        }
        for (id, v) in &after.views {
            let b = before.views.get(id);
            let at = p.views.get(id).filter(|m| m.2 == v.2).map(|m| m.0);
            if let (Some(at), true) = (at, b != Some(v)) {
                p.views.insert(id.clone(), (now.max(at + 1), v.1.clone(), b.and_then(|b| b.2.clone())));
            }
        }
        *p != was
    }
}
