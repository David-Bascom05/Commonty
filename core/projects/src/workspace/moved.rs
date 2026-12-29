//! A person's own team moved into a space (docs/design/projects.md, A team
//! moved into a space). A shared team's changes name their author by account
//! key and its ids are made from it, so what the team holds is written again
//! there, each change with its own time. The team it was stays where it is,
//! marked with where it went: nothing shows it while the new one is held.
use super::*;
use crate::rules::{comment_id, issue_id, occurrence_id, team_id, template_id, update_id};
use crate::store::{cost_id, rate_id, time_id, Change, Stamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MOVED: &str = "moved";

/// Where a team went, and what of it is there: up to which change of each
/// device that wrote in it
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Moved {
    to: String,
    space: String,
    seen: BTreeMap<String, u64>,
    #[serde(default)]
    money: BTreeMap<String, u64>,
}

fn upto(t: &Team) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for c in t.changes().iter().filter(|c| c.key.field != MOVED) {
        let at = out.entry(format!("{:016x}", c.stamp.peer)).or_insert(0);
        *at = c.stamp.lamport.max(*at);
    }
    out
}

fn moved(t: &Team) -> Option<Moved> {
    serde_json::from_value(t.reg(&Key::new(Entity::Team, "", MOVED))?.value.clone()).ok()
}

/// What of a team its new one is handed: what nobody was told of before stays
/// behind, which is all that is deleted, and every text as it read before it
/// was written again. What an issue went through comes along
fn to_share(team: &Team, had: &BTreeMap<String, u64>, names: &Names, to: &Team) -> Vec<Change> {
    let yes = |e: Entity, id: &str, f: &str| team.reg(&Key::new(e, id, f)).is_some_and(|r| r.value == json!(true));
    let of = |c: &Change| match c.key.entity {
        Entity::Comment | Entity::Time | Entity::Cost => team_issue(team, c),
        _ => None,
    };
    let gone = |c: &Change| {
        let own = match c.key.entity {
            Entity::Issue | Entity::Comment | Entity::Time | Entity::Cost | Entity::View | Entity::Project | Entity::Update => yes(c.key.entity, &c.key.id, "deleted"),
            Entity::Relation | Entity::Link => yes(c.key.entity, &c.key.id, "removed"),
            _ => false,
        };
        let update = || team.reg(&Key::new(Entity::Comment, &c.key.id, "created"))?.value.get("update")?.as_str().map(|u| yes(Entity::Update, u, "deleted"));
        own || of(c).is_some_and(|i| yes(Entity::Issue, &i, "deleted")) || c.key.entity == Entity::Comment && update() == Some(true)
    };
    let versions: HashSet<Stamp> = team.changes().iter().filter(|c| c.key.entity == Entity::Issue && c.key.field == "created").filter_map(|c| serde_json::from_value(c.value.get("version")?.clone()).ok()).collect();
    let told = |f: &str| f.starts_with("label:") || ["status", "priority", "assignee", "project", "milestone", "cycle", "parent", "due", "start", "estimate"].contains(&f);
    let mut all: Vec<Change> = vec![];
    for c in team.changes() {
        // this team's own marks stay with it
        if c.key.entity == Entity::Team && (["founder", MOVED].contains(&c.key.field.as_str()) || crate::store::is_sent(&c.key.field)) {
            continue;
        }
        if had.get(&format!("{:016x}", c.stamp.peer)).is_some_and(|l| c.stamp.lamport <= *l) {
            continue;
        }
        let stands = team.reg(&c.key).is_some_and(|r| r.stamp == c.stamp);
        let went = c.key.entity == Entity::Issue && told(&c.key.field) || versions.contains(&c.stamp);
        if !stands && !went {
            continue;
        }
        if gone(c) {
            // taken away since it went there: taken away there too
            let there = ["deleted", "removed"].contains(&c.key.field.as_str()) && to.ids(c.key.entity).contains(&names.id(&c.key.id));
            if !there {
                continue;
            }
        }
        let mut c = c.clone();
        if c.key.entity == Entity::Comment && c.key.field == "created" && team.reg(&Key::new(Entity::Comment, &c.key.id, "text")).is_some() {
            c.value["text"] = json!("");
        }
        if c.key.entity == Entity::Update && c.key.field == "update" && team.reg(&Key::new(Entity::Update, &c.key.id, "edited")).is_some_and(|r| !r.value.is_null()) {
            c.value["text"] = json!("");
        }
        all.push(c);
    }
    all.sort_by_key(|c| c.stamp);
    all
}

// the issue a comment, a time or a cost is of
fn team_issue(team: &Team, c: &Change) -> Option<String> {
    Some(team.reg(&Key::new(c.key.entity, &c.key.id, "created"))?.value.get("issue")?.as_str()?.to_string())
}

/// What each thing and person of a team is called where it goes
struct Names {
    was: String,
    me: String,
    ids: HashMap<String, String>,
    versions: HashMap<Stamp, Stamp>,
    // the custom fields that hold a person
    people: Vec<String>,
}

impl Names {
    fn person(&self, v: &str) -> String {
        if v == self.was { self.me.clone() } else { v.into() }
    }

    fn id(&self, id: &str) -> String {
        self.ids.get(id).cloned().unwrap_or_else(|| id.into())
    }

    fn of(team: &Team, money: Option<&Team>, was: &str, me: &str) -> Names {
        let mut n = Names { was: was.into(), me: me.into(), ids: HashMap::new(), versions: HashMap::new(),
            people: team.field_defs().into_iter().filter(|f| f.kind == FieldKind::Person).map(|f| format!("custom:{}", f.id)).collect() };
        let all = || team.changes().iter().chain(money.into_iter().flat_map(|m| m.changes()));
        for c in all() {
            let text = |k: &str| c.value.get(k).and_then(|x| x.as_str());
            let author = text("author").unwrap_or(&c.author);
            let made = match (c.key.entity, c.key.field.as_str(), text("nonce")) {
                (Entity::Issue, "created", Some(x)) => Some((issue_id(&c.author, x), issue_id(&n.person(&c.author), x))),
                (Entity::Comment, "created", Some(x)) => Some((comment_id(&c.author, x), comment_id(&n.person(&c.author), x))),
                (Entity::Update, "update", Some(x)) => Some((update_id(&c.author, x), update_id(&n.person(&c.author), x))),
                (Entity::Time, "created", Some(x)) => Some((time_id(&c.author, x), time_id(&n.person(&c.author), x))),
                (Entity::Cost, "created", Some(x)) => Some((cost_id(&c.author, x), cost_id(&n.person(&c.author), x))),
                (Entity::Template, _, Some(x)) => Some((template_id(author, x), template_id(&n.person(author), x))),
                (Entity::Rate, _, _) => text("from").and_then(Date::parse).zip(text("person")).map(|(d, p)| (rate_id(p, d), rate_id(&n.person(p), d))),
                _ => None,
            };
            n.ids.extend(made.filter(|m| m.0 == c.key.id));
        }
        // recurring issues are named after their template, links after both
        for c in all().filter(|c| c.key.entity == Entity::Issue && c.key.field == "created") {
            let of = c.value.get("template").and_then(|t| t.as_str()).zip(c.value.get("day").and_then(|d| d.as_str()).and_then(Date::parse));
            if let Some((t, day)) = of.filter(|(t, day)| occurrence_id(t, *day) == c.key.id) {
                let to = occurrence_id(&n.id(t), day);
                n.ids.insert(c.key.id.clone(), to);
            }
        }
        for c in all().filter(|c| c.key.entity == Entity::Link && c.key.field == "link") {
            let mut v = c.value.clone();
            renamed(&mut v, &n.ids);
            if let Some(to) = crate::links::id_of(&v) {
                n.ids.insert(c.key.id.clone(), to);
            }
        }
        n
    }

    fn change(&self, c: &Change) -> (Key, Value) {
        let (mut key, mut v) = (c.key.clone(), c.value.clone());
        renamed(&mut v, &self.ids);
        let whose = |v: &mut Value, k: &str| {
            if let Some(Value::String(p)) = v.get_mut(k) {
                *p = self.person(p);
            }
        };
        let one = |v: &mut Value| {
            if let Value::String(p) = v {
                *p = self.person(p);
            }
        };
        match (key.entity, key.field.as_str()) {
            (Entity::Issue, "created") => {
                whose(&mut v, "assignee");
                let version = v.get("version").and_then(|s| serde_json::from_value::<Stamp>(s.clone()).ok()).and_then(|s| self.versions.get(&s));
                if let Some(s) = version {
                    v["version"] = json!(s);
                }
            }
            (Entity::Issue, "assignee") | (Entity::Project, "lead") => one(&mut v),
            (Entity::Issue, f) if self.people.iter().any(|p| p == f) => one(&mut v),
            (Entity::Project, f) => {
                if let Some(p) = f.strip_prefix("member:") {
                    key.field = format!("member:{}", self.person(p));
                }
            }
            (Entity::Comment | Entity::Update, f) => {
                if let Some(p) = f.strip_prefix(crate::rules::REACT) {
                    key.field = format!("{}{}", crate::rules::REACT, self.person(p));
                }
            }
            (Entity::View, "issue") => whose(&mut v, "assignee"),
            (Entity::View, "project") => {
                v.get_mut("members").and_then(|m| m.as_array_mut()).into_iter().flatten().for_each(one);
                v.get_mut("issues").and_then(|i| i.as_array_mut()).into_iter().flatten().for_each(|i| whose(i, "assignee"));
            }
            (Entity::Template, _) => ["author", "assignee"].iter().for_each(|k| whose(&mut v, k)),
            (Entity::Time | Entity::Rate, _) => whose(&mut v, "person"),
            (Entity::Person, _) => key.id = self.person(&key.id),
            _ => {}
        }
        key.id = self.id(&key.id);
        (key, v)
    }
}

impl Workspace {
    /// Whether the team is held, shown or put away
    pub fn holds(&self, team: &str) -> bool {
        self.teams.iter().chain(&self.past).any(|e| e.team.id == team)
    }

    /// The person's own team `id`, written into `space` (whose people come
    /// from `in_space`, as a new team's do). The team's new id
    pub(super) fn move_team(&mut self, id: &str, space: &str, now: i64) -> Result<String, String> {
        let t = self.at(id)?;
        if !self.teams[t].space.is_empty() {
            return Err("This team is in a space already".into());
        }
        let prefix = self.teams[t].team.settings().prefix;
        if self.teams.iter().any(|e| e.space == space && e.team.settings().prefix == prefix) {
            return Err(format!("{prefix} is taken in this space: give this team another prefix first"));
        }
        let (me, access) = (self.in_space)(space).ok_or("That space is not here")?;
        // from the team's own id: two devices that both move it make one
        let to = team_id(&me, id);
        if !self.holds(&to) {
            let log = (self.new_log)(&to, space, false);
            let at = self.open_team_as(&to, space, &me, access, log, now);
            self.write(at, now, vec![(Key::new(Entity::Team, "", "founder"), json!(id))]);
            let mine = crate::local::LocalAccess::with(vec![(Person { account: me.clone(), name: self.name_of(&me), kind: Kind::Person }, Rung::Owner)]);
            mine.add_device(&me, &self.device);
            self.open_money(&to, (self.new_log)(&to, space, true), mine, now);
        }
        let t = self.at(id)?;
        self.write(t, now, vec![(Key::new(Entity::Team, "", MOVED), json!(Moved { to: to.clone(), space: space.into(), ..Default::default() }))]);
        self.settle_moved(now);
        self.undo.forget(id);
        Ok(to)
    }

    /// Teams that went to a space: put away while the new one is held, and
    /// what another device still wrote in the old one written into the new
    pub fn settle_moved(&mut self, now: i64) {
        self.settle_teams(now);
        self.follow_moved();
    }

    fn settle_teams(&mut self, now: i64) {
        let all = std::mem::take(&mut self.teams).into_iter().chain(std::mem::take(&mut self.past)).collect::<Vec<_>>();
        let held: HashSet<String> = all.iter().map(|e| e.team.id.clone()).collect();
        // an own team only: nobody else's change sends a shared one anywhere
        let went = |e: &Entry| e.space.is_empty() && moved(&e.team).is_some_and(|m| m.to != e.team.id && held.contains(&m.to));
        (self.past, self.teams) = all.into_iter().partition(went);
        for mut e in std::mem::take(&mut self.past) {
            self.bring(&mut e, now);
            self.past.push(e);
        }
    }

    fn bring(&mut self, old: &mut Entry, now: i64) {
        let Some(m) = moved(&old.team) else { return };
        let was = old.team.id.clone();
        let (seen, money) = (upto(&old.team), self.extras.money.get(&was).map(upto).unwrap_or_default());
        if m.seen == seen && m.money == money {
            return;
        }
        let Ok(t) = self.at(&m.to) else { return };
        let (me, dev, pos) = (self.teams[t].me.clone(), self.device.clone(), self.teams[t].team.access().position());
        let mut names = Names::of(&old.team, self.extras.money.get(&was), &old.me, &me);
        let first = m.seen.is_empty();
        for c in to_share(&old.team, &m.seen, &names, &self.teams[t].team) {
            let (key, mut v) = names.change(&c);
            // changed since where it is now: that stands
            if !first && self.teams[t].team.reg(&key).is_some_and(|r| r.at > c.at || r.value == v) {
                continue;
            }
            if key.entity == Entity::Issue && key.field == "number" {
                let Some(n) = c.value.get("n").and_then(|n| n.as_u64()).filter(|n| *n > 0) else { continue };
                // a block of this number alone: the ones between were an
                // issue's that did not come along, and are given to no other
                v = numbers::claim(n, &Block { team: m.to.clone(), first: n, last: n, device: dev.clone(), sig: "local".into() });
            }
            for w in self.teams[t].team.write(&dev, &me, pos, c.at, vec![(key, v)]) {
                if w.key.entity == Entity::Template {
                    names.versions.insert(c.stamp, w.stamp);
                }
            }
        }
        if let Some(from) = self.extras.money.get(&was) {
            if let Some(to) = self.extras.money.get(&m.to) {
                let all = to_share(from, &m.money, &names, to);
                let to = self.extras.money.get_mut(&m.to).expect("it was just read");
                for c in all {
                    to.write(&dev, &me, 0, c.at, vec![names.change(&c)]);
                }
            }
        }
        // the other teams' relations to its issues, and the person's own file
        for o in (0..self.teams.len()).filter(|o| *o != t) {
            let team = &self.teams[o].team;
            let w: Vec<(Key, Value)> = team.ids(Entity::Relation).into_iter().filter_map(|id| {
                let key = Key::new(Entity::Relation, &id, "relation");
                let was = &team.reg(&key)?.value;
                let mut v = was.clone();
                renamed(&mut v, &names.ids);
                if let Some(Value::String(team)) = v.get_mut("team").filter(|x| *x == &json!(old.team.id)) {
                    *team = m.to.clone();
                }
                (v != *was).then_some((key, v))
            }).collect();
            if !w.is_empty() {
                self.write(o, now, w);
            }
        }
        names.ids.insert(was, m.to.clone());
        self.personal_moved(&names.ids);
        let mark = Moved { seen, money, ..m };
        old.team.write(&dev, &old.me, 0, now, vec![(Key::new(Entity::Team, "", MOVED), json!(mark))]);
    }

    // what the person follows, was told of and starred, under the new ids
    fn personal_moved(&mut self, ids: &HashMap<String, String>) {
        let Ok(v) = serde_json::from_slice::<Value>(&self.personal.to_bytes()) else { return };
        let mut new = v.clone();
        renamed(&mut new, ids);
        if new == v {
            return;
        }
        if let Ok(p) = serde_json::from_value(new) {
            self.personal = p;
            // not written now: kept, and tried again at the next notice
            if let Err(e) = self.save_personal() {
                eprintln!("projects: your own file: {e}");
            }
        }
    }
}

// the ids of 32 digits in `v`, as keys and within them too
fn renamed(v: &mut Value, ids: &HashMap<String, String>) {
    let of = |s: &str| {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while !rest.is_empty() {
            let run = rest.find(|c: char| !matches!(c, '0'..='9' | 'a'..='f')).unwrap_or(rest.len());
            let (id, after) = rest.split_at(run);
            out.push_str(ids.get(id).map_or(id, |s| s.as_str()));
            let other = after.find(|c: char| matches!(c, '0'..='9' | 'a'..='f')).unwrap_or(after.len());
            out.push_str(&after[..other]);
            rest = &after[other..];
        }
        out
    };
    match v {
        Value::String(s) => *s = of(s),
        Value::Array(all) => all.iter_mut().for_each(|x| renamed(x, ids)),
        Value::Object(o) => {
            *o = std::mem::take(o).into_iter().map(|(k, mut x)| {
                renamed(&mut x, ids);
                (of(&k), x)
            }).collect();
        }
        _ => {}
    }
}
