//! A person's Projects on one device: their teams, the device's number
//! blocks, the search index, and the window's actions (`projects`, app.md:
//! small commands in, what changed out). Everything is drawn from what the
//! device holds; nothing here waits on the network
use crate::date::Date;
use crate::filter::{self, Ctx, Filter};
use crate::links;
use crate::model::*;
use crate::numbers::{self, Block, Keeper};
use crate::rules;
use crate::search::Index;
use crate::store::{peer_of, Access, BlockCheck, Entity, Key, Log, MemoryLog, Person, Team, NOW};
use crate::undo::Wrote;
use crate::views::{self, Group, Names, Order};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

mod extras;
mod issue_moved;
mod moved;
pub use extras::State;

/// asks for a block of numbers for a team while online
type GiveBlock = Box<dyn FnMut(&str, u64) -> Option<Block> + Send>;
/// the log of a new team: its id, its space, and whether it is the team's money
type NewLog = Box<dyn Fn(&str, &str, bool) -> Box<dyn Log> + Send>;
/// who the person is in a new team of a space, and what its access record
/// says; None: as in their own teams
type InSpace = Box<dyn Fn(&str) -> Option<(String, Arc<dyn Access>)> + Send>;
/// what a window needs to name things: statuses, labels, projects, milestones, cycles, people, prefix
type CtxParts = (Vec<Status>, Vec<Label>, Vec<Project>, Vec<Milestone>, Vec<Cycle>, Vec<Person>, String);

/// How long another device of the same person has to give its own issue a new
/// number, in seconds, before this one does
const RENUMBER_AFTER: i64 = 600;

pub const MAX_TITLE: usize = 500;
pub const MAX_TEXT: usize = 100_000;
pub const MAX_NAME: usize = 100;
pub const MAX_SUMMARY: usize = 300;
/// The most issues of a project's template, its most bytes, and how far its
/// days go from its start
const MOST_PLANNED: usize = 500;
const MOST_TEMPLATE: usize = 512 << 10;
const MOST_DAYS: i32 = 3660;

pub struct Entry {
    pub team: Team,
    /// the space it is in: "" for the person's own, else the organisation's id
    pub space: String,
    /// the person as this team's changes name them: a shared team names
    /// everyone by their account's key
    pub me: String,
    pub keeper: Keeper,
    indexed: u64,
}

pub struct Workspace {
    pub me: String,
    pub device: String,
    pub teams: Vec<Entry>,
    /// own teams that went to a space, put away (moved.rs)
    past: Vec<Entry>,
    index: Index,
    ids: Box<dyn FnMut() -> String + Send>,
    access: Arc<dyn Access>,
    blocks: Arc<dyn BlockCheck>,
    /// gives this device a block of numbers while it is online (the users
    /// Worker, once the store is on Pages' engine; in memory, the device)
    pub give_block: GiveBlock,
    /// a block is asked for before the last one is used up. Not where devices
    /// give themselves blocks: one nobody else has seen would be given twice
    pub block_ahead: bool,
    /// where a new team's changes are kept
    pub new_log: NewLog,
    pub in_space: InSpace,
    /// Git, Pages, Files and Photos as this device holds them (links.rs)
    pub git: Arc<dyn crate::links::GitView>,
    pub library: Arc<dyn crate::links::Library>,
    /// the person's own file: subscriptions, inbox, settings (notify.rs)
    pub personal: crate::notify::Personal,
    pub personal_file: Box<dyn crate::notify::PersonalFile>,
    /// the file could not be read: it is left as it is, never written over
    pub(crate) personal_unread: bool,
    /// a change the file has not taken yet
    pub(crate) personal_unsaved: bool,
    pub(crate) seen: HashMap<String, crate::notify::Seen>,
    /// the inbox's notes said outside the app already; None before the first look
    pub(crate) said: Option<std::collections::HashSet<String>>,
    // when each issue was last told of outside the app, and the notes that
    // wait to be told with what else comes of it
    pub(crate) told_at: HashMap<String, i64>,
    pub(crate) untold: std::collections::HashSet<String>,
    /// preview notes this device's changes call for, for the feed to seal
    pub outbox: Vec<crate::notify::Preview>,
    /// the extras' device-only state: money stores, the timer, imports
    pub extras: State,
    /// what this sitting did, to be undone (undo.rs)
    pub(crate) undo: crate::undo::Undo,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn opt(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(|x| x.to_string())
}

fn bounded(text: String, max: usize, what: &str) -> Result<String, String> {
    if text.chars().count() > max {
        return Err(format!("{what} is at most {max} characters"));
    }
    Ok(text)
}

fn today(now: i64) -> Date {
    Date::from_unix(now)
}

impl Workspace {
    pub fn new(me: &str, device: &str, access: Arc<dyn Access>, blocks: Arc<dyn BlockCheck>, ids: Box<dyn FnMut() -> String + Send>) -> Workspace {
        Workspace {
            me: me.into(), device: device.into(), teams: vec![], past: vec![], index: Index::default(), ids, access, blocks, give_block: Box::new(|_, _| None), block_ahead: true,
            new_log: Box::new(|_, _, _| Box::new(MemoryLog::default())), in_space: Box::new(|_| None),
            git: Arc::new(crate::links::NoGit), library: Arc::new(crate::links::NoLibrary), personal: Default::default(),
            personal_file: Box::new(crate::notify::MemoryFile::default()), personal_unread: false, personal_unsaved: false, seen: HashMap::new(), said: None, told_at: HashMap::new(), untold: Default::default(), outbox: vec![], extras: State::default(), undo: Default::default(),
        }
    }

    pub(crate) fn new_id(&mut self) -> String {
        (self.ids)()
    }

    pub(crate) fn at(&self, team: &str) -> Result<usize, String> {
        self.teams.iter().position(|e| e.team.id == team).ok_or_else(|| "no such team".to_string())
    }

    /// The team an issue is in
    pub(crate) fn find(&self, issue: &str) -> Result<usize, String> {
        self.teams.iter().position(|e| e.team.issue(issue).is_some()).ok_or_else(|| "no such issue".to_string())
    }

    pub(crate) fn write(&mut self, t: usize, now: i64, w: Vec<(Key, Value)>) {
        let (me, dev) = (self.teams[t].me.clone(), self.device.clone());
        let pos = self.teams[t].team.access().position();
        let before = self.undo.now.is_some().then(|| w.iter().map(|(k, _)| self.teams[t].team.reg(k).map(|r| (r.value.clone(), r.stamp))).collect::<Vec<_>>());
        let cs = self.teams[t].team.write(&dev, &me, pos, now, w);
        if let (Some(b), Some(held)) = (before, self.undo.now.as_mut()) {
            let team = &self.teams[t].team.id;
            held.extend(cs.iter().zip(b).map(|(c, before)| Wrote { team: team.clone(), money: false, key: c.key.clone(), was: before.as_ref().map(|b| b.1), before: before.map(|b| b.0), value: c.value.clone(), stamp: c.stamp }));
        }
        // a phone preview for whom this assigns or mentions (notify.rs)
        let prefix = self.teams[t].team.settings().prefix;
        let label = |i: &Issue| format!("{}: {}", numbers::label(&prefix, i.number), i.title);
        let p = crate::notify::previews(&self.teams[t].team, &cs, &me, &label);
        self.outbox.extend(p);
        self.outbox.truncate(1000);
    }

    /// A new team in a space, its statuses Linear's
    pub fn new_team(&mut self, name: &str, prefix: &str, space: &str, now: i64) -> Result<String, String> {
        let name = bounded(name.trim().to_string(), MAX_NAME, "A name")?;
        let prefix = prefix.trim().to_ascii_uppercase();
        if name.is_empty() {
            return Err("A team needs a name".into());
        }
        if prefix.is_empty() || prefix.len() > 6 || !prefix.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) || !prefix.as_bytes()[0].is_ascii_uppercase() {
            return Err("A prefix is 1 to 6 letters or digits, starting with a letter".into());
        }
        if self.teams.iter().any(|e| e.space == space && e.team.settings().prefix == prefix) {
            return Err(format!("{prefix} is taken in this space"));
        }
        let nonce = self.new_id();
        let shared = (self.in_space)(space);
        let id = shared.as_ref().map_or_else(|| nonce.clone(), |(me, _)| rules::team_id(me, &nonce));
        let log = (self.new_log)(&id, space, false);
        let t = match shared {
            Some((me, access)) => self.open_team_as(&id, space, &me, access, log, now),
            None => self.open_team(&id, space, log, now),
        };
        if self.teams[t].team.id != nonce {
            self.write(t, now, vec![(Key::new(Entity::Team, "", "founder"), json!(nonce))]);
        }
        let mut w = vec![(Key::new(Entity::Team, "", "name"), json!(name)), (Key::new(Entity::Team, "", "prefix"), json!(prefix))];
        let mut order: Option<String> = None;
        for (sid, sname, kind) in default_statuses() {
            let o = crate::order::between(order.as_deref(), None);
            w.push((Key::new(Entity::Status, sid, "name"), json!(sname)));
            w.push((Key::new(Entity::Status, sid, "kind"), json!(kind)));
            w.push((Key::new(Entity::Status, sid, "order"), json!(o)));
            order = Some(o);
        }
        for (lid, lname, color) in [("bug", "Bug", "#C0392B"), ("feature", "Feature", "#1D5C42"), ("improvement", "Improvement", "#1D4470")] {
            w.push((Key::new(Entity::Label, lid, "name"), json!(lname)));
            w.push((Key::new(Entity::Label, lid, "color"), json!(color)));
        }
        self.write(t, now, w);
        // whoever makes a team holds its Money grant first (a boundary of its
        // own; in memory, an access record naming them alone)
        let me = self.teams[t].me.clone();
        let money = crate::local::LocalAccess::with(vec![(Person { account: me.clone(), name: self.name_of(&me), kind: Kind::Person }, Rung::Owner)]);
        money.add_device(&me, &self.device);
        self.open_money(&id, (self.new_log)(&id, space, true), money, now);
        Ok(id)
    }

    /// A team this device was given (its changes, from another device)
    pub fn join(&mut self, id: &str, space: &str, changes: Vec<crate::store::Change>, now: i64) {
        let t = self.open_team(id, space, (self.new_log)(id, space, false), now);
        self.teams[t].team.receive(changes, now);
    }

    /// A team with the log that keeps it, and the numbers this device was
    /// given for it; where it is among the teams
    pub fn open_team(&mut self, id: &str, space: &str, log: Box<dyn Log>, now: i64) -> usize {
        let (me, access) = (self.me.clone(), self.access.clone());
        self.open_team_as(id, space, &me, access, log, now)
    }

    /// The same for a team shared with others, where the person is `me`
    pub fn open_team_as(&mut self, id: &str, space: &str, me: &str, access: Arc<dyn Access>, log: Box<dyn Log>, now: i64) -> usize {
        let team = Team::open(id, log, access, self.blocks.clone(), now);
        let mut keeper = Keeper::default();
        for (n, b, device) in team.numbers_given() {
            if device == self.device {
                keeper.add(b, id, device);
                keeper.used.insert(n);
            }
        }
        keeper.tidy();
        self.teams.push(Entry { team, space: space.into(), me: me.into(), keeper, indexed: 0 });
        self.teams.len() - 1
    }

    /// Everything written on this device is kept: an Err says it is not, and
    /// it is tried again with the next action
    pub fn keep(&mut self) -> Result<(), String> {
        let mut out = Ok(());
        for team in self.teams.iter_mut().chain(&mut self.past).map(|e| &mut e.team).chain(self.extras.money.values_mut()) {
            out = team.keep().and(out);
        }
        out
    }

    /// Changes from another device, taken in
    pub fn receive(&mut self, team: &str, changes: Vec<crate::store::Change>, now: i64) -> Result<(), String> {
        let e = self.teams.iter_mut().chain(&mut self.past).find(|e| e.team.id == team).ok_or("no such team")?;
        e.team.receive(changes, now);
        Ok(())
    }

    /// Timer rules this device runs when it notices: cycles, archiving,
    /// recurring issues (P14), and numbers for issues made while out
    pub fn tick(&mut self, now: i64) {
        let day = today(now);
        // Git's records followed, and what changed told to the person
        self.sync_git(now);
        self.notice();
        for t in 0..self.teams.len() {
            let team = &self.teams[t].team;
            let (rung, _) = team.rung_of(&self.teams[t].me, NOW);
            if rung < Rung::Write {
                continue;
            }
            let mut w = rules::wanted_cycles(team, day);
            w.extend(rules::to_archive(team, day));
            let due = rules::due_occurrences(team, day);
            if !w.is_empty() {
                self.write(t, now, w);
            }
            for (id, tpl, d, version) in due {
                let mut w = rules::occurrence_writes(&id, &tpl, d, version);
                w.extend(self.number_for(t, &id));
                self.write(t, now, w);
            }
            self.top_up(t);
            // issues this device made with no number yet, numbered now
            let unnumbered: Vec<String> = self.teams[t]
                .team
                .issues()
                .into_iter()
                .filter(|i| i.number.is_none())
                .filter(|i| self.teams[t].team.reg(&Key::new(Entity::Issue, &i.id, "created")).is_some_and(|r| r.device == self.device))
                .map(|i| i.id)
                .collect();
            for id in unnumbered.into_iter().chain(self.to_renumber(t, now)) {
                let w = self.number_for(t, &id);
                if w.is_empty() {
                    break;
                }
                self.write(t, now, w);
            }
        }
    }

    /// The issues whose number another keeps, given a new one here: those this
    /// device made, at once, and those another device of this person's made
    /// once it had time to do it itself (it may never come back)
    fn to_renumber(&self, t: usize, now: i64) -> Vec<String> {
        let team = &self.teams[t].team;
        let mut out: Vec<(u64, String)> = team
            .issues()
            .into_iter()
            .filter(|i| i.clash && team.yields(&i.id))
            .filter(|i| {
                team.reg(&Key::new(Entity::Issue, &i.id, "created")).is_some_and(|r| {
                    r.device == self.device || (r.author == self.teams[t].me && team.number_came(&i.id).is_some_and(|came| now - came >= RENUMBER_AFTER))
                })
            })
            .map(|i| (i.number.unwrap_or(0), i.id))
            .collect();
        out.sort();
        out.into_iter().map(|i| i.1).collect()
    }

    /// Numbers this device gave and has not said are in the account's storage:
    /// each team, and up to which Lamport time. Whoever keeps the changes says
    /// so (`say_sent`) once they are there and what others wrote is read
    pub fn numbers_unsaid(&self) -> Vec<(String, u64)> {
        self.teams.iter().filter_map(|e| Some((e.team.id.clone(), e.team.numbers_unsaid(peer_of(&self.device, &e.team.id))?))).collect()
    }

    /// This device's changes up to these times are in the account's storage
    pub fn say_sent(&mut self, upto: &[(String, u64)], now: i64) -> Result<(), String> {
        for (team, upto) in upto {
            let t = self.at(team)?;
            let field = crate::store::sent_field(peer_of(&self.device, team));
            self.write(t, now, vec![(Key::new(Entity::Team, "", &field), json!(upto))]);
        }
        self.keep()
    }

    /// What came from another device is taken up: this device's part of the
    /// timer rules, and new numbers where one was given twice
    pub fn settle(&mut self, now: i64) -> Result<(), String> {
        self.settle_moved(now);
        self.tick(now);
        self.keep()
    }

    fn top_up(&mut self, t: usize) {
        // another device gave numbers of a block of ours first: the rest of
        // it is left to that device
        let e = &mut self.teams[t];
        let (team, peer) = (&e.team, peer_of(&self.device, &e.team.id));
        e.keeper.blocks.retain(|b| team.keeps_block(b.first, b.last, peer));
        let team = self.teams[t].team.id.clone();
        let mut asks = 0;
        while asks < 2 && if self.block_ahead { self.teams[t].keeper.wants_more() } else { self.teams[t].keeper.left() == 0 } {
            asks += 1;
            // past every block this device knows of, its own and others'
            let e = &self.teams[t];
            let hint = e.keeper.blocks.iter().map(|b| b.last).chain(e.team.numbers_given().map(|g| g.1.last)).max().unwrap_or(0);
            let Some(b) = (self.give_block)(&team, hint) else {
                return;
            };
            let dev = self.device.clone();
            self.teams[t].keeper.add(b, &team, &dev);
        }
    }

    fn number_for(&mut self, t: usize, id: &str) -> Vec<(Key, Value)> {
        // a guest's device does not know the team's numbers: whoever accepts
        // the issue gives it one
        if self.is_guest(t) {
            return vec![];
        }
        self.top_up(t);
        while let Some((n, b)) = self.teams[t].keeper.take() {
            if self.teams[t].team.called(n).is_empty() {
                return vec![(Key::new(Entity::Issue, id, "number"), numbers::claim(n, &b))];
            }
            self.top_up(t);
        }
        vec![]
    }

    // ---- reading ----

    fn is_guest(&self, t: usize) -> bool {
        let e = &self.teams[t];
        e.team.access().kind(&e.me) == Kind::Guest
    }

    pub(crate) fn people(&self, t: usize) -> Vec<Person> {
        self.teams[t].team.access().people()
    }

    pub(crate) fn name_of(&self, account: &str) -> String {
        let all = std::iter::once(&self.access).chain(self.teams.iter().map(|e| e.team.access()));
        all.filter_map(|a| a.people().into_iter().find(|p| p.account == account)).map(|p| p.name).next().unwrap_or_else(|| account.to_string())
    }

    pub(crate) fn key(&self, t: usize, i: &Issue) -> String {
        numbers::label(&self.teams[t].team.settings().prefix, i.number)
    }

    /// The keys an issue had before the one it has
    fn was(&self, t: usize, i: &Issue) -> Vec<String> {
        let prefix = self.teams[t].team.settings().prefix;
        i.was.iter().map(|n| numbers::label(&prefix, Some(*n))).collect()
    }

    fn text_of(&self, t: usize, i: &Issue) -> String {
        let team = &self.teams[t].team;
        let labels = team.labels();
        let mut s = format!("{} {} {}", self.key(t, i), i.title, i.description);
        // found by what it was called in the team it came from
        if let Some(k) = self.came(t, &i.id).and_then(|f| f.get("key")?.as_str()) {
            s.push(' ');
            s.push_str(k);
        }
        for k in self.was(t, i) {
            s.push(' ');
            s.push_str(&k);
        }
        for l in &i.labels {
            if let Some(l) = labels.iter().find(|x| &x.id == l) {
                s.push(' ');
                s.push_str(&l.name);
            }
        }
        for c in team.comments(&i.id) {
            if !c.deleted {
                s.push(' ');
                s.push_str(&c.text);
            }
        }
        s
    }

    /// The search index kept up with each team's changes
    fn reindex(&mut self) {
        for t in 0..self.teams.len() {
            if self.teams[t].indexed == self.teams[t].team.version {
                continue;
            }
            let team_id = self.teams[t].team.id.clone();
            let issues: Vec<Issue> = self.teams[t].team.issues().into_iter().filter(|i| !self.away(i)).collect();
            let live: HashSet<String> = issues.iter().map(|i| i.id.clone()).collect();
            for i in &issues {
                let text = self.text_of(t, i);
                self.index.put((team_id.clone(), i.id.clone()), &text);
            }
            // deleted ones out
            let stale: Vec<(String, String)> = self.index_refs(&team_id).into_iter().filter(|r| !live.contains(&r.1)).collect();
            for r in stale {
                self.index.remove(&r);
            }
            self.teams[t].indexed = self.teams[t].team.version;
        }
    }

    fn index_refs(&self, team: &str) -> Vec<(String, String)> {
        self.index.refs().filter(|r| r.0 == team).cloned().collect()
    }

    fn blocked_set(team: &Team) -> HashSet<String> {
        let open: HashSet<String> = team.issues().into_iter().filter(|i| !team.status_kind(&i.status).is_some_and(|k| k.closed())).map(|i| i.id).collect();
        team.relations().into_iter().filter(|r| r.kind == RelationKind::Blocks && open.contains(&r.from)).map(|r| r.to).collect()
    }

    /// One issue as a list row
    fn row(&self, t: usize, i: &Issue, cycles: &[Cycle], day: Date, subs: &HashMap<String, (usize, usize)>) -> Value {
        let team = &self.teams[t].team;
        let (cycle, carried) = rules::shown_cycle(team, cycles, i, day);
        let sub = subs.get(&i.id).copied().unwrap_or((0, 0));
        json!({
            "id": i.id, "key": self.key(t, i), "team": team.id, "title": i.title, "status": i.status,
            "kind": team.status_kind(&i.status), "assignee": i.assignee, "priority": i.priority.0,
            "labels": i.labels, "estimate": i.estimate, "due": i.due, "project": i.project,
            "milestone": i.milestone, "cycle": cycle, "carried": carried, "parent": i.parent,
            "clash": team.yields(&i.id), "was": self.was(t, i), "order": i.order, "updated": i.updated, "created": i.created,
            "subs": sub.0, "subsDone": sub.1, "archived": i.archived, "deleted": i.deleted, "triage": i.from_triage && !i.accepted,
            "custom": i.custom,
        })
    }

    fn sub_counts(team: &Team, issues: &[Issue]) -> HashMap<String, (usize, usize)> {
        let mut m: HashMap<String, (usize, usize)> = HashMap::new();
        for i in issues.iter().filter(|i| i.moved.is_none()) {
            if let Some(p) = &i.parent {
                let e = m.entry(p.clone()).or_default();
                e.0 += 1;
                if team.status_kind(&i.status).is_some_and(|k| k.closed()) {
                    e.1 += 1;
                }
            }
        }
        m
    }

    // moves on with every change and with every one of who is in the team
    fn version(&self, t: usize) -> u64 {
        self.teams[t].team.version + self.teams[t].team.access().position()
    }

    /// A team's settings and the names the screens need
    pub fn team_meta(&self, t: usize) -> Value {
        let team = &self.teams[t].team;
        let s = team.settings();
        let me = &self.teams[t].me;
        let (rung, role) = team.rung_of(me, NOW);
        json!({
            "id": team.id, "space": self.teams[t].space, "me": me, "name": s.name, "prefix": s.prefix,
            "estimates": s.estimates, "scale": s.estimates.values().iter().map(|v| json!({ "value": v, "word": s.estimates.word(*v) })).collect::<Vec<_>>(),
            "cycleWeeks": s.cycle_weeks, "archiveMonths": s.archive_months, "cycleStart": s.cycle_start, "guestIssues": s.guest_issues, "private": s.private,
            "statuses": team.statuses(), "labels": team.labels(), "projects": team.projects(), "milestones": team.milestones(),
            "cycles": team.cycles(), "views": self.views(t), "templates": team.templates(), "issueTemplates": team.issue_templates(),
            "projectTemplates": team.project_templates().iter().map(|x| json!({ "id": x.id, "name": x.name, "icon": x.icon, "issues": x.issues.len(), "milestones": x.milestones.len(), "target": x.target })).collect::<Vec<_>>(), "roles": team.roles(), "branch": s.branch,
            "people": self.people(t).iter().map(|p| json!({ "account": p.account, "name": p.name, "kind": p.kind })).collect::<Vec<_>>(),
            "rung": rung, "role": role.id, "limits": role.limits, "version": self.version(t),
            "fields": team.field_defs(), "money": self.holds_money(&team.id),
            "projectExtras": team.projects().iter().map(|p| (p.id.clone(), json!(team.extras(&p.id)))).collect::<serde_json::Map<_, _>>(), "workload": s.workload, "calendar": s.calendar,
            "capacity": team.capacity(),
        })
    }

    fn ctx_parts(&self, t: usize) -> CtxParts {
        let team = &self.teams[t].team;
        (team.statuses(), team.labels(), team.projects(), team.milestones(), team.cycles(), self.people(t), team.settings().prefix)
    }

    /// The issues of a scope that pass a filter, in one team
    fn select(&self, t: usize, scope: &str, f: &Filter, now: i64) -> Vec<Issue> {
        let team = &self.teams[t].team;
        let day = today(now);
        let (statuses, labels, projects, milestones, cycles, people, prefix) = self.ctx_parts(t);
        let blocked = Self::blocked_set(team);
        let fields = team.field_defs();
        let current = rules::current_cycle(team, day).map(|c| c.id);
        let blocked_fn = |id: &str| blocked.contains(id);
        let text_fn = |i: &Issue| self.text_of(t, i).to_lowercase();
        let cycle_fn = |i: &Issue| rules::shown_cycle(team, &cycles, i, day).0;
        let ctx = Ctx {
            me: &self.teams[t].me, today: day, prefix: &prefix, statuses: &statuses, labels: &labels, projects: &projects,
            milestones: &milestones, cycles: &cycles, people: &people, blocked: &blocked_fn, text: &text_fn, cycle_of: &cycle_fn,
            fields: &fields,
        };
        let archived_wanted = f.terms.iter().any(|(_, term)| matches!(term, filter::Term::Field { field: filter::Field::Is, values, .. } if values.iter().any(|v| v == "archived")));
        let deleted = scope == "deleted";
        if deleted { team.deleted_issues() } else { team.issues() }
            .into_iter()
            .filter(|i| deleted || !self.away(i))
            .filter(|i| deleted || archived_wanted || i.archived.is_none())
            .filter(|i| {
                let kind = team.status_kind(&i.status);
                match scope {
                    "deleted" => true,
                    "triage" => kind == Some(StatusKind::Triage) && !i.snoozed.is_some_and(|d| d > day),
                    "mine" => i.assignee.as_deref() == Some(self.teams[t].me.as_str()) && !kind.is_some_and(|k| k.closed()),
                    "created" => i.creator == self.teams[t].me && !kind.is_some_and(|k| k.closed()),
                    "subscribed" => self.personal.subscribed(&i.id) && !kind.is_some_and(|k| k.closed()),
                    "backlog" => kind == Some(StatusKind::Backlog),
                    "planned" => matches!(kind, Some(StatusKind::Unstarted | StatusKind::Started)),
                    "active" => kind.is_some_and(|k| k != StatusKind::Triage && !k.closed()),
                    "cycle" => current.is_some() && cycle_fn(i) == current,
                    s if s.starts_with("project:") => i.project.as_deref() == Some(&s[8..]),
                    s if s.starts_with("cycle:") => cycle_fn(i).as_deref() == Some(&s[6..]),
                    _ => kind != Some(StatusKind::Triage),
                }
            })
            .filter(|i| filter::matches(f, i, &ctx))
            .collect()
    }

    // ---- the window's actions ----

    /// One action of the window's. Its answer comes once what it wrote is
    /// kept; an Err may leave the change in what is shown, never said as saved
    pub fn handle(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let out = self.held(a, |w| w.act(a, now));
        let kept = self.keep().map_err(|e| format!("not saved: {e}"));
        out.and_then(|v| kept.map(|()| v))
    }

    fn act(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let what = a.get("do").and_then(|d| d.as_str()).ok_or("not a projects action")?;
        match what {
            "home" => {
                self.tick(now);
                Ok(self.home(now))
            }
            "team" => Ok(self.team_meta(self.at(&s(a, "team"))?)),
            "newTeam" => {
                let id = self.new_team(&s(a, "name"), &s(a, "prefix"), &s(a, "space"), now)?;
                self.tick(now);
                Ok(json!({ "id": id }))
            }
            "moveTeam" => {
                let id = self.move_team(&s(a, "team"), &s(a, "space"), now)?;
                self.tick(now);
                Ok(json!({ "id": id }))
            }
            "list" => self.list(a, now),
            "issue" => self.issue_view(&s(a, "id"), now),
            "create" => self.create(a, now),
            "set" => self.set(a, now),
            "label" => self.label(a, now),
            "move" => self.move_issue(a, now),
            "moveIssue" => self.move_to_team(a, now),
            "comment" => self.comment(a, now),
            "react" => self.react(a, now),
            "resolve" => self.resolve(a, now),
            "editComment" | "deleteComment" => self.edit_comment(a, now, what == "deleteComment"),
            "relate" if s(a, "kind") == "follows" => self.relate_follows(a, now),
            "relate" => self.relate(a, now),
            "unrelate" => {
                let t = self.find(&s(a, "issue"))?;
                self.write(t, now, vec![(Key::new(Entity::Relation, &s(a, "id"), "removed"), json!(true))]);
                Ok(json!({}))
            }
            "delete" => {
                let ids = Self::ids(a)?;
                for id in ids {
                    let t = self.find(&id)?;
                    self.write(t, now, vec![(Key::new(Entity::Issue, &id, "deleted"), json!(true))]);
                }
                Ok(json!({}))
            }
            "restore" => {
                for id in Self::ids(a)? {
                    let t = self.find(&id)?;
                    if self.teams[t].team.issue(&id).is_some_and(|i| i.deleted) {
                        self.write(t, now, vec![(Key::new(Entity::Issue, &id, "deleted"), json!(false))]);
                        if self.teams[t].team.issue(&id).is_some_and(|i| i.deleted) {
                            return Err("Your role does not allow this".into());
                        }
                    }
                }
                Ok(json!({}))
            }
            "undo" | "redo" => self.step_back(what == "redo", now),
            "triage" => self.triage(a, now),
            "newProject" => self.new_project(a, now),
            "setProject" => self.set_project(a, now),
            "resource" => self.resource(a, now),
            "milestone" => self.milestone(a, now),
            "postUpdate" => self.post_update(a, now),
            "editUpdate" | "deleteUpdate" => self.edit_update(a, now, what == "deleteUpdate"),
            "answerUpdate" => self.answer_update(a, now),
            "project" => self.project_page(&s(a, "id"), now),
            "roadmap" => Ok(self.roadmap(now)),
            "cycles" => self.cycles(&s(a, "team"), now),
            "saveView" => self.save_view(a, now),
            "deleteView" => {
                let t = self.at(&s(a, "team"))?;
                let id = s(a, "id");
                if self.personal.views.get(&id).is_some_and(|v| v.2.is_some()) {
                    self.set_own_view(&id, t, None, now)?;
                } else {
                    self.write(t, now, vec![(Key::new(Entity::View, &id, "deleted"), json!(true))]);
                }
                Ok(json!({}))
            }
            "search" => Ok(self.search(&s(a, "text"), now)),
            "setTeam" => self.set_team(a, now),
            "addLabel" => {
                let t = self.at(&s(a, "team"))?;
                let name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A label")?;
                if name.is_empty() {
                    return Err("A label needs a name".into());
                }
                let id = self.new_id();
                let color = opt(a, "color").filter(|c| is_colour(c)).unwrap_or_else(|| "#5B6B7F".into());
                self.write(t, now, vec![(Key::new(Entity::Label, &id, "name"), json!(name)), (Key::new(Entity::Label, &id, "color"), json!(color))]);
                Ok(json!({ "id": id }))
            }
            "template" => self.template(a, now),
            "issueTemplate" => self.issue_template(a, now),
            "projectTemplate" => self.project_template(a, now),
            "initiative" => self.initiative(a, now),
            other => self.handle_more(other, a, now),
        }
    }

    fn ids(a: &Value) -> Result<Vec<String>, String> {
        let ids: Vec<String> = match a.get("ids").and_then(|v| v.as_array()) {
            Some(l) => l.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect(),
            None => vec![s(a, "id")],
        };
        if ids.is_empty() || ids.len() > 5000 || ids.iter().any(|i| i.is_empty()) {
            return Err("choose issues first".into());
        }
        Ok(ids)
    }

    pub fn home(&mut self, now: i64) -> Value {
        let day = today(now);
        let teams: Vec<Value> = (0..self.teams.len())
            .map(|t| {
                let team = &self.teams[t].team;
                let issues = team.issues();
                let triage = issues.iter().filter(|i| i.archived.is_none() && team.status_kind(&i.status) == Some(StatusKind::Triage) && !i.snoozed.is_some_and(|d| d > day)).count();
                let open = issues.iter().filter(|i| i.archived.is_none() && team.status_kind(&i.status).is_some_and(|k| !k.closed() && k != StatusKind::Triage)).count();
                let s = team.settings();
                json!({ "id": team.id, "name": s.name, "prefix": s.prefix, "space": self.teams[t].space, "triage": triage, "open": open,
                        "cycle": rules::current_cycle(team, day).map(|c| c.number), "views": self.views(t), "version": self.version(t) })
            })
            .collect();
        let mine: usize = (0..self.teams.len()).map(|t| self.select(t, "mine", &Filter::default(), now).len()).sum();
        json!({ "me": self.me, "teams": teams, "mine": mine, "links": { "git": self.git.here(), "library": self.library.here() }, "guest": self.access.kind(&self.me) == Kind::Guest, "unread": self.personal.unread(now), "favourites": self.favourites(), "shapes": self.shapes(), "drafts": self.personal.drafts().map(|(of, at, words)| (of.to_string(), json!([at, words]))).collect::<serde_json::Map<_, _>>() })
    }

    // how lists were last shown, by place: when it was chosen, and how
    fn shapes(&self) -> Value {
        let one = |v: &View| {
            let mut out = json!({ "layout": v.layout, "group": v.group, "lanes": v.swimlane, "order": v.order, "filter": v.filter, "hide": v.hide });
            if let Some(f) = v.more.get(crate::notify::FOLDED) {
                out[crate::notify::FOLDED] = f.clone();
            }
            out
        };
        self.personal.shapes().map(|(place, at, v)| (place.to_string(), json!([at, one(v)]))).collect::<serde_json::Map<_, _>>().into()
    }

    // kept among what the person follows, under a name no project has: a
    // device with an older app keeps what it reads there, and would drop a
    // field it does not know
    const FAVOURITE: &str = "favourite:";

    pub(crate) fn favourite(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let id = s(a, "id");
        let on = a.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
        if on && self.favourite_of(&id).is_none() {
            return Err("no such issue, project or view".into());
        }
        let key = format!("{}{id}", Self::FAVOURITE);
        let at = self.personal.projects.get(&key).map_or(now, |f| now.max(f.at + 1));
        self.personal.set_project_sub(&key, on, at);
        self.save_personal()?;
        Ok(json!({}))
    }

    // what an id names today, or none once it is gone
    fn favourite_of(&self, id: &str) -> Option<Value> {
        for t in 0..self.teams.len() {
            let team = &self.teams[t].team;
            let made = |kind: &str, name: &str| Some(json!({ "id": id, "team": team.id, "kind": kind, "name": name }));
            if let Some(i) = team.issue(id).filter(|i| !i.deleted) {
                return made("issue", &format!("{} {}", self.key(t, &i), i.title));
            }
            if let Some(p) = team.projects().into_iter().find(|p| p.id == id) {
                return made("project", &p.name);
            }
            if let Some(v) = self.views(t).into_iter().find(|v| v["id"] == json!(id)) {
                return made("view", v["name"].as_str().unwrap_or(""));
            }
        }
        None
    }

    // what in Git moved an issue: by name for those who read the repository
    fn moved_by(&self, c: &links::Cite) -> Value {
        let mut out = json!({ "on": if c.pull.is_some() { "pull" } else { "branch" }, "event": c.event });
        if let (Some(r), Some(n)) = (self.git.repo(&c.repo), c.pull) {
            out["repo"] = json!(c.repo);
            out["repoName"] = json!(r.name);
            out["pull"] = json!(n);
            out["title"] = json!(self.git.pull(&c.repo, n).map(|p| p.title));
        }
        out
    }

    /// The person's favourites, by name
    fn favourites(&self) -> Vec<Value> {
        let mut out: Vec<Value> = self.personal.projects.iter().filter(|(_, f)| f.on).filter_map(|(k, _)| self.favourite_of(k.strip_prefix(Self::FAVOURITE)?)).collect();
        out.sort_by_key(|f| f["name"].as_str().unwrap_or("").to_lowercase());
        out
    }

    fn list(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let f = filter::parse(&s(a, "filter"))?;
        let scope = s(a, "scope");
        let group = Group::parse(&s(a, "group"));
        let lanes = Group::parse(&s(a, "lanes"));
        let order = Order::parse(&s(a, "order"));
        let board = s(a, "layout") == "board";
        let day = today(now);
        // one team, or every team (My issues)
        let teams: Vec<usize> = match opt(a, "team") {
            Some(team) => vec![self.at(&team)?],
            None => (0..self.teams.len()).collect(),
        };
        let mut rows = serde_json::Map::new();
        let mut out_groups = vec![];
        let mut out_board = Value::Null;
        for &t in &teams {
            let picked = self.select(t, &scope, &f, now);
            let team = &self.teams[t].team;
            let all = team.issues();
            let subs = Self::sub_counts(team, &all);
            let (statuses, labels, projects, miles, cycles, people, _) = self.ctx_parts(t);
            let fields = team.field_defs();
            let blocked = Self::blocked_set(team);
            for i in &picked {
                let mut row = self.row(t, i, &cycles, day, &subs);
                row["blocked"] = json!(blocked.contains(&i.id));
                rows.insert(i.id.clone(), row);
            }
            let cycle_fn = |i: &Issue| rules::shown_cycle(team, &cycles, i, day).0;
            let names = Names { statuses: &statuses, labels: &labels, projects: &projects, milestones: &miles, cycles: &cycles, people: &people, fields: &fields, cycle_of: &cycle_fn };
            let refs: Vec<&Issue> = picked.iter().collect();
            if board && teams.len() == 1 {
                let cols = if group == Group::None { &Group::Status } else { &group };
                out_board = serde_json::to_value(views::board(&refs, cols, &lanes, order, &names)).unwrap_or(Value::Null);
            } else {
                for g in views::group(&refs, &group, order, &names, true) {
                    // of several teams, what is called the same is one group
                    match out_groups.iter_mut().find(|x: &&mut views::Bucket| teams.len() > 1 && x.name == g.name) {
                        Some(x) => {
                            x.count += g.count;
                            x.rows.extend(g.rows);
                        }
                        None => out_groups.push(g),
                    }
                }
            }
        }
        Ok(json!({ "rows": rows, "groups": out_groups, "board": out_board, "count": rows.len() }))
    }

    fn issue_view(&mut self, id: &str, now: i64) -> Result<Value, String> {
        // one that moved leads on to what it is now
        let id = &*self.leads(id);
        let t = self.find(id)?;
        let day = today(now);
        let team = &self.teams[t].team;
        let i = team.issue(id).ok_or("no such issue")?;
        let all = team.issues();
        let subs = Self::sub_counts(team, &all);
        let cycles = team.cycles();
        let mut kids: Vec<&Issue> = all.iter().filter(|x| x.parent.as_deref() == Some(id) && !self.away(x)).collect();
        views::sort(&mut kids, Order::Manual);
        let rels: Vec<Value> = team
            .relations()
            .into_iter()
            .filter(|r| r.from == id || r.to == id)
            .map(|r| {
                let other = if r.from == id { &r.to } else { &r.from };
                let o = team.issue(other);
                json!({ "id": r.id, "kind": r.kind, "outgoing": r.from == id, "lag": r.lag, "other": other,
                        "key": o.as_ref().map(|o| self.key(t, o)), "title": o.as_ref().map(|o| o.title.clone()),
                        "status": o.as_ref().map(|o| o.status.clone()) })
            })
            .collect();
        let comments: Vec<Value> = team.comments(id).into_iter().map(|c| json!({ "id": c.id, "text": if c.deleted { String::new() } else { c.text.clone() }, "by": c.by, "name": self.name_of(&c.by), "at": c.at, "edited": c.edited, "deleted": c.deleted, "mine": c.by == self.teams[t].me, "to": c.to, "copied": c.copied.as_ref().map(|c| &c.name), "resolved": c.resolved.as_ref().map(|p| self.name_of(p)),
            "reactions": if c.deleted { vec![] } else { self.reacted(t, &c.reactions) } })).collect();
        let prefix = team.settings().prefix;
        let activity: Vec<Value> = team
            .activity(id)
            .into_iter()
            // a number is told of when it took another's place
            .filter(|x| x.field != "created" && x.field != "order" && (x.field != "number" || !x.from.is_null()))
            .map(|x| {
                let key = |v: &Value| json!(numbers::label(&prefix, v["n"].as_u64()));
                let mut out = json!({ "who": x.who, "name": self.name_of(&x.who), "field": x.field, "at": x.at });
                (out["from"], out["to"]) = match x.field.as_str() {
                    "number" => (key(&x.from), key(&x.to)),
                    "status" => (json!(links::status_of(&x.from)), json!(links::status_of(&x.to))),
                    _ => (x.from, x.to.clone()),
                };
                if let Some(c) = links::cite_of(&x.to).filter(|_| x.field == "status") {
                    out["git"] = self.moved_by(&c);
                }
                out
            })
            .collect();
        let s = team.settings();
        let branch = branch_name(&s.branch, &s.prefix, i.number, &i.title);
        let parent = i.parent.as_ref().and_then(|p| team.issue(p)).map(|p| json!({ "id": p.id, "key": self.key(t, &p), "title": p.title }));
        Ok(json!({
            "issue": self.row(t, &i, &cycles, day, &subs), "description": i.description, "creator": i.creator, "creatorName": self.name_of(&i.creator),
            "subs": kids.iter().map(|k| self.row(t, k, &cycles, day, &subs)).collect::<Vec<_>>(),
            "relations": rels, "comments": comments, "activity": activity, "branch": branch, "parentIssue": parent,
            "came": self.came(t, id), "went": i.moved.is_some(), "reminder": self.personal.reminders().find(|r| r.0 == id && r.1 > now).map(|r| r.1),
            "declineReason": i.decline_reason, "team": self.team_meta(t), "extras": self.issue_extras(t, id, now),
        }))
    }

    fn create(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let title = bounded(s(a, "title").trim().to_string(), MAX_TITLE, "A title")?;
        if title.is_empty() {
            return Err("An issue needs a title".into());
        }
        let nonce = self.new_id();
        let id = rules::issue_id(&self.teams[t].me, &nonce);
        let mut made = json!({ "nonce": nonce });
        if self.is_guest(t) {
            let all = self.teams[t].team.projects();
            let asked = opt(a, "project").filter(|p| all.iter().any(|x| &x.id == p));
            made["project"] = json!(asked.or_else(|| all.first().map(|p| p.id.clone())).ok_or("There is no project here to make it in")?);
        }
        let team = &self.teams[t].team;
        let mut w = vec![(Key::new(Entity::Issue, &id, "created"), made), (Key::new(Entity::Issue, &id, "title"), json!(title))];
        let status = opt(a, "status").filter(|st| team.status_kind(st).is_some()).or_else(|| {
            team.statuses().into_iter().find(|x| x.kind == StatusKind::Unstarted).map(|x| x.id)
        });
        if let Some(st) = status {
            w.push((Key::new(Entity::Issue, &id, "status"), json!(st)));
        }
        let last = team.last_order();
        w.push((Key::new(Entity::Issue, &id, "order"), json!(crate::order::between(last.as_deref(), None))));
        for f in ["assignee", "project", "milestone", "cycle", "parent", "due"] {
            if let Some(v) = opt(a, f) {
                w.push((Key::new(Entity::Issue, &id, f), json!(v)));
            }
        }
        if let Some(p) = a.get("priority").and_then(|p| p.as_u64()) {
            w.push((Key::new(Entity::Issue, &id, "priority"), json!(p.min(4))));
        }
        if let Some(e) = a.get("estimate").and_then(|p| p.as_u64()) {
            w.push((Key::new(Entity::Issue, &id, "estimate"), json!(e.min(10_000))));
        }
        if let Some(d) = opt(a, "description") {
            w.push((Key::new(Entity::Issue, &id, "description"), json!(bounded(d, MAX_TEXT, "A description")?)));
        }
        for l in a.get("labels").and_then(|l| l.as_array()).into_iter().flatten().filter_map(|l| l.as_str()).take(50) {
            w.push((Key::new(Entity::Issue, &id, &format!("label:{l}")), json!(true)));
        }
        w.extend(self.number_for(t, &id));
        self.write(t, now, w);
        let i = self.teams[t].team.issue(&id).ok_or("not made")?;
        Ok(json!({ "id": id, "key": self.key(t, &i) }))
    }

    fn set(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let field = s(a, "field");
        let value = a.get("value").cloned().unwrap_or(Value::Null);
        let value = match field.as_str() {
            "title" => {
                let v = bounded(value.as_str().unwrap_or("").trim().to_string(), MAX_TITLE, "A title")?;
                if v.is_empty() {
                    return Err("An issue needs a title".into());
                }
                json!(v)
            }
            "description" => json!(bounded(value.as_str().unwrap_or("").to_string(), MAX_TEXT, "A description")?),
            "status" | "assignee" | "project" | "milestone" | "cycle" | "parent" => {
                json!(value.as_str().unwrap_or("").chars().take(200).collect::<String>())
            }
            "priority" => json!(value.as_u64().unwrap_or(0).min(4)),
            "estimate" => value.as_u64().map(|e| json!(e.min(10_000))).unwrap_or(Value::Null),
            "due" => match value.as_str().filter(|x| !x.is_empty()) {
                Some(d) => json!(Date::parse(d).ok_or("not a date")?),
                None => Value::Null,
            },
            _ => return Err(format!("{field} is not a field to set")),
        };
        let ids = Self::ids(a)?;
        let mut changed = vec![];
        for id in &ids {
            let t = self.find(id)?;
            if field == "status" && self.teams[t].team.status_kind(value.as_str().unwrap_or("")).is_none() {
                return Err("not a status of this team".into());
            }
            if field == "milestone" {
                self.milestone_fits(t, id, &value)?;
            }
            if field == "parent" && value.as_str() == Some(id) {
                return Err("an issue cannot be its own sub-issue".into());
            }
            self.write(t, now, vec![(Key::new(Entity::Issue, id, &field), value.clone())]);
            // a move the tree refused shows as no parent change
            changed.push(id.clone());
        }
        self.rows_of(&changed, now)
    }

    fn rows_of(&self, ids: &[String], now: i64) -> Result<Value, String> {
        let day = today(now);
        let mut rows = serde_json::Map::new();
        for id in ids {
            let t = self.find(id)?;
            let team = &self.teams[t].team;
            let all = team.issues();
            let subs = Self::sub_counts(team, &all);
            if let Some(i) = team.issue(id) {
                rows.insert(id.clone(), self.row(t, &i, &team.cycles(), day, &subs));
            }
        }
        Ok(json!({ "rows": rows }))
    }

    fn label(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let label = s(a, "label");
        let on = a.get("on").and_then(|v| v.as_bool()).unwrap_or(true);
        let ids = Self::ids(a)?;
        for id in &ids {
            let t = self.find(id)?;
            if !self.teams[t].team.labels().iter().any(|l| l.id == label) {
                return Err("not a label of this team".into());
            }
            self.write(t, now, vec![(Key::new(Entity::Issue, id, &format!("label:{label}")), json!(on))]);
        }
        self.rows_of(&ids, now)
    }

    /// Dragged, one issue or several in their order: between two issues
    /// (their ids; neither: the order stays), and to a column's or a group's
    /// value. One action to undo
    fn move_issue(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let ids = Self::ids(a)?;
        let t = self.find(&ids[0])?;
        for id in &ids {
            if self.find(id)? != t {
                return Err("the issues must be in one team".into());
            }
        }
        let team = &self.teams[t].team;
        let ord = |x: Option<String>| x.and_then(|x| team.issue(&x)).map(|i| i.order);
        let (mut last, next) = (ord(opt(a, "after")), ord(opt(a, "before")));
        let mut w = vec![];
        if last.is_some() || next.is_some() {
            for id in &ids {
                let key = crate::order::between(last.as_deref(), next.as_deref());
                w.push((Key::new(Entity::Issue, id, "order"), json!(key)));
                last = Some(key);
            }
        }
        for f in ["status", "assignee", "priority", "project", "milestone", "cycle"] {
            if let Some(v) = a.get(f) {
                self.set(&json!({ "ids": ids, "field": f, "value": v }), now)?;
            }
        }
        if let Some(c) = a.get("custom") {
            self.set_custom(&json!({ "ids": ids, "field": c["field"], "value": c["value"] }), now)?;
        }
        self.write(t, now, w);
        self.rows_of(&ids, now)
    }

    fn comment(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let issue = s(a, "id");
        let t = self.find(&issue)?;
        let text = bounded(s(a, "text").trim().to_string(), MAX_TEXT, "A comment")?;
        if text.is_empty() {
            return Err("Write something first".into());
        }
        let to = match a.get("to").and_then(|t| t.as_str()) {
            None => None,
            // an answer to an answer belongs to the same thread
            Some(to) => {
                let c = self.teams[t].team.comments(&issue).into_iter().find(|c| c.id == to).ok_or("That comment is not here")?;
                Some(c.to.unwrap_or(c.id))
            }
        };
        let nonce = self.new_id();
        let id = rules::comment_id(&self.teams[t].me, &nonce);
        // mentioned people who cannot read the team: the writer is asked
        // whether to add them, and nothing is sent for them
        let people = self.people(t);
        let cannot: Vec<String> = crate::words::mentions(&text).into_iter().filter(|m| !people.iter().any(|p| p.is(m))).collect();
        let mut made = json!({ "issue": issue, "text": text, "nonce": nonce });
        let mut w = vec![];
        if let Some(to) = to {
            // answered, a settled thread is open again
            if self.teams[t].team.comments(&issue).iter().any(|c| c.id == to && c.resolved.is_some()) {
                w.push((Key::new(Entity::Comment, &to, "resolved"), json!(false)));
            }
            made["to"] = json!(to);
        }
        w.push((Key::new(Entity::Comment, &id, "created"), made));
        self.write(t, now, w);
        Ok(json!({ "id": id, "cannotRead": cannot }))
    }

    fn reacted(&self, t: usize, all: &[(String, Vec<String>)]) -> Vec<Value> {
        all.iter().map(|(e, who)| json!({ "emoji": e, "names": who.iter().map(|w| self.name_of(w)).collect::<Vec<_>>(), "mine": who.contains(&self.teams[t].me) })).collect()
    }

    // the person's own emoji on a comment, one given or taken back: with
    // `update`, on that update or, `id` being another, on an answer to it
    fn react(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let (id, emoji, update) = (s(a, "id"), s(a, "emoji"), a.get("update").and_then(|u| u.as_str()));
        let t = match update {
            Some(u) => self.update_team(u)?,
            None => self.find(&s(a, "issue"))?,
        };
        let on = if update == Some(&id) { Entity::Update } else { Entity::Comment };
        let said = match update {
            Some(u) => self.teams[t].team.answers(u),
            None => self.teams[t].team.comments(&s(a, "issue")),
        };
        if on == Entity::Comment && !said.iter().any(|c| c.id == id && !c.deleted) {
            return Err("That comment is not here".into());
        }
        if !rules::emoji(&emoji) {
            return Err("That is not an emoji".into());
        }
        let key = Key::new(on, &id, &format!("{}{}", rules::REACT, self.teams[t].me));
        let mut all = self.teams[t].team.reg(&key).map(|r| rules::emojis(&r.value)).unwrap_or_default();
        let had = all.len();
        all.retain(|e| *e != emoji);
        if a.get("on").and_then(|o| o.as_bool()) != Some(false) {
            if had >= rules::MOST_REACTIONS {
                return Err(format!("{} reactions of yours are the most here", rules::MOST_REACTIONS));
            }
            all.push(emoji);
        }
        self.write(t, now, vec![(key, json!(all))]);
        Ok(json!({}))
    }

    // a thread of an issue settled, or (`on` false) open again
    fn resolve(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let (issue, id, on) = (s(a, "issue"), s(a, "id"), a.get("on").and_then(|o| o.as_bool()) != Some(false));
        let t = self.find(&issue)?;
        let c = self.teams[t].team.comments(&issue).into_iter().find(|c| c.id == id && c.to.is_none() && !c.deleted).ok_or("That comment is not here")?;
        if c.resolved.is_some() != on {
            self.write(t, now, vec![(Key::new(Entity::Comment, &id, "resolved"), json!(on))]);
        }
        Ok(json!({}))
    }

    fn edit_comment(&mut self, a: &Value, now: i64, delete: bool) -> Result<Value, String> {
        // on an issue, or an answer to an update
        let t = match a.get("update").and_then(|u| u.as_str()) {
            Some(u) => self.update_team(u)?,
            None => self.find(&s(a, "issue"))?,
        };
        let id = s(a, "id");
        let whose = |all: Vec<Comment>| all.into_iter().any(|c| c.id == id && c.copied.is_some());
        if !delete && a.get("update").is_none() && whose(self.teams[t].team.comments(&s(a, "issue"))) {
            return Err("Somebody else wrote this".into());
        }
        let w = if delete {
            (Key::new(Entity::Comment, &id, "deleted"), json!(true))
        } else {
            (Key::new(Entity::Comment, &id, "text"), json!(bounded(s(a, "text"), MAX_TEXT, "A comment")?))
        };
        self.write(t, now, vec![w]);
        Ok(json!({}))
    }

    fn relate(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let (from, to) = (s(a, "from"), s(a, "to"));
        let t = self.find(&from)?;
        if self.teams[t].team.issue(&to).is_none() {
            return Err("both issues must be in this team".into());
        }
        if from == to {
            return Err("an issue cannot relate to itself".into());
        }
        let kind: RelationKind = serde_json::from_value(json!(s(a, "kind"))).map_err(|_| "not a kind of relation")?;
        let id = self.new_id();
        let lag = a.get("lag").and_then(|l| l.as_i64()).unwrap_or(0).clamp(-365, 365);
        self.write(t, now, vec![(Key::new(Entity::Relation, &id, "relation"), json!({ "id": "", "kind": kind, "from": from, "to": to, "lag": lag }))]);
        Ok(json!({ "id": id }))
    }

    /// Triage (docs/design/projects.md, Screens): accept to a status with an
    /// assignee, decline with a reason, mark a duplicate, snooze
    fn triage(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let id = s(a, "id");
        let t = self.find(&id)?;
        let team = &self.teams[t].team;
        let cancelled = team.statuses().into_iter().find(|x| x.kind == StatusKind::Cancelled).map(|x| x.id);
        let mut w = vec![];
        match s(a, "action").as_str() {
            "accept" => {
                let st = opt(a, "status").filter(|x| team.status_kind(x).is_some_and(|k| k != StatusKind::Triage)).or_else(|| {
                    team.statuses().into_iter().find(|x| x.kind == StatusKind::Backlog || x.kind == StatusKind::Unstarted).map(|x| x.id)
                });
                w.push((Key::new(Entity::Issue, &id, "accepted"), json!(true)));
                w.push((Key::new(Entity::Issue, &id, "status"), json!(st)));
                if let Some(who) = opt(a, "assignee") {
                    w.push((Key::new(Entity::Issue, &id, "assignee"), json!(who)));
                }
            }
            "decline" => {
                w.push((Key::new(Entity::Issue, &id, "accepted"), json!(true)));
                w.push((Key::new(Entity::Issue, &id, "status"), json!(cancelled)));
                w.push((Key::new(Entity::Issue, &id, "declineReason"), json!(bounded(s(a, "reason"), 1000, "A reason")?)));
            }
            "duplicate" => {
                let of = s(a, "of");
                if team.issue(&of).is_none() || of == id {
                    return Err("choose the issue it duplicates".into());
                }
                let rid = self.new_id();
                w.push((Key::new(Entity::Relation, &rid, "relation"), json!({ "id": "", "kind": "duplicates", "from": id, "to": of, "lag": 0 })));
                w.push((Key::new(Entity::Issue, &id, "accepted"), json!(true)));
                w.push((Key::new(Entity::Issue, &id, "status"), json!(cancelled)));
            }
            "snooze" => {
                let until = Date::parse(&s(a, "until")).unwrap_or_else(|| today(now).add_days(7));
                w.push((Key::new(Entity::Issue, &id, "snoozed"), json!(until)));
            }
            _ => return Err("accept, decline, duplicate or snooze".into()),
        }
        // a guest's issue has no number until someone here has dealt with it
        if s(a, "action") != "snooze" && self.teams[t].team.issue(&id).is_some_and(|i| i.number.is_none()) {
            w.extend(self.number_for(t, &id));
        }
        self.write(t, now, w);
        self.rows_of(&[id], now)
    }

    fn new_project(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A name")?;
        if name.is_empty() {
            return Err("A project needs a name".into());
        }
        let from = match opt(a, "template") {
            Some(id) => Some(self.teams[t].team.project_templates().into_iter().find(|x| x.id == id).ok_or("That template is not here")?),
            None => None,
        };
        let id = self.new_id();
        let last = self.teams[t].team.projects().into_iter().map(|p| p.order).max();
        let mut w = vec![
            (Key::new(Entity::Project, &id, "name"), json!(name)),
            (Key::new(Entity::Project, &id, "state"), json!("planned")),
            (Key::new(Entity::Project, &id, "order"), json!(crate::order::between(last.as_deref(), None))),
        ];
        for f in ["lead", "icon"] {
            if let Some(v) = opt(a, f) {
                w.push((Key::new(Entity::Project, &id, f), json!(v.chars().take(100).collect::<String>())));
            }
        }
        for f in ["start", "target"] {
            if let Some(d) = opt(a, f).and_then(|d| Date::parse(&d)) {
                w.push((Key::new(Entity::Project, &id, f), json!(d)));
            }
        }
        self.write(t, now, w);
        if let Some(x) = from {
            self.filled_from(t, &id, x, a, now)?;
        }
        Ok(json!({ "id": id }))
    }

    /// What a template holds, put in a project made now: its days counted from
    /// the project's start, or from today
    fn filled_from(&mut self, t: usize, id: &str, x: ProjectTemplate, a: &Value, now: i64) -> Result<(), String> {
        if self.project_team(id).is_err() {
            return Err("Your role does not allow this".into());
        }
        let first = opt(a, "start").and_then(|d| Date::parse(&d)).unwrap_or(today(now));
        let on = |day: Option<i32>| day.map(|n| first.add_days(n.clamp(-MOST_DAYS, MOST_DAYS)));
        let of = |field: &str| Key::new(Entity::Project, id, field);
        let people = self.people(t);
        let here = |who: &str| people.iter().any(|p| p.account == who);
        let mut w = vec![];
        for (f, v) in [("icon", &x.icon), ("summary", &x.summary), ("description", &x.description)] {
            if !v.is_empty() && opt(a, f).is_none() {
                w.push((of(f), json!(v)));
            }
        }
        if let Some(d) = on(x.target).filter(|_| opt(a, "target").is_none()) {
            w.push((of("target"), json!(d)));
        }
        w.extend(x.members.iter().filter(|m| here(m)).map(|m| (of(&format!("member:{m}")), json!(true))));
        let mut miles = vec![];
        for m in &x.milestones {
            let mid = self.new_id();
            w.push((Key::new(Entity::Milestone, &mid, "project"), json!(id)));
            w.push((Key::new(Entity::Milestone, &mid, "name"), json!(m.name)));
            w.extend(on(m.day).map(|d| (Key::new(Entity::Milestone, &mid, "date"), json!(d))));
            miles.push(mid);
        }
        self.write(t, now, w);
        let team = self.teams[t].team.id.clone();
        let mut made: Vec<String> = vec![];
        for i in x.issues.into_iter().take(MOST_PLANNED) {
            let labels: Vec<String> = { let all = self.teams[t].team.labels(); i.labels.into_iter().filter(|l| all.iter().any(|x| &x.id == l)).collect() };
            let mut one = json!({ "team": team, "project": id, "title": i.title, "description": i.description, "priority": i.priority, "estimate": i.estimate, "labels": labels });
            let more = [
                ("assignee", i.assignee.filter(|p| here(p))),
                ("due", on(i.due).map(|d| d.to_string())),
                ("milestone", i.milestone.and_then(|n| miles.get(n).cloned())),
                // it stands after the one it is under
                ("parent", i.under.and_then(|n| made.get(n).cloned())),
            ];
            for (f, v) in more {
                one[f] = json!(v);
            }
            // one that cannot be made holds up none of the others
            made.push(self.create(&one, now).map(|r| s(&r, "id")).unwrap_or_default());
        }
        Ok(())
    }

    /// Saves a project as it stands for new ones to start from, under a name
    /// or in place of one saved before; renames one; or deletes it
    fn project_template(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let gone = a.get("deleted").and_then(|d| d.as_bool()) == Some(true);
        let was = match opt(a, "id") {
            Some(id) => Some(self.teams[t].team.project_templates().into_iter().find(|x| x.id == id).ok_or("That template is not here")?),
            None => None,
        };
        let id = was.as_ref().map_or_else(|| self.new_id(), |x| x.id.clone());
        let w = if gone {
            (Key::new(Entity::View, &id, "deleted"), json!(true))
        } else {
            let name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A name")?;
            if name.is_empty() {
                return Err("A template needs a name".into());
            }
            let more = was.as_ref().map(|x| x.more.clone()).unwrap_or_default();
            let x = match opt(a, "project") {
                Some(p) => self.planned(t, &p)?,
                None => was.ok_or("no such project")?,
            };
            let v = serde_json::to_value(ProjectTemplate { id: String::new(), name, more, ..x }).map_err(|e| e.to_string())?;
            if v.to_string().len() > MOST_TEMPLATE {
                return Err("This project is too long for a template".into());
            }
            (Key::new(Entity::View, &id, "project"), v)
        };
        self.write(t, now, vec![w]);
        if self.teams[t].team.project_templates().iter().any(|x| x.id == id) == gone {
            return Err("Your role does not allow this".into());
        }
        Ok(json!({ "id": id }))
    }

    // a project as it stands, its issues to be begun anew: not what was
    // cancelled or waits in triage
    fn planned(&self, t: usize, project: &str) -> Result<ProjectTemplate, String> {
        let team = &self.teams[t].team;
        let p = team.projects().into_iter().find(|p| p.id == project).ok_or("no such project")?;
        let miles: Vec<Milestone> = team.milestones().into_iter().filter(|m| m.project == project).collect();
        let mut issues: Vec<Issue> = team.issues().into_iter().filter(|i| i.project.as_deref() == Some(project) && !i.deleted && !i.title.is_empty() && !matches!(team.status_kind(&i.status), Some(StatusKind::Cancelled | StatusKind::Triage))).collect();
        if issues.len() > MOST_PLANNED {
            return Err(format!("A template holds {MOST_PLANNED} issues at most"));
        }
        issues.sort_by(|a, b| a.order.cmp(&b.order).then(a.id.cmp(&b.id)));
        // each after the one it is under
        let mut sorted: Vec<Issue> = vec![];
        while !issues.is_empty() {
            let waits = |i: &Issue| i.parent.as_ref().is_some_and(|p| issues.iter().any(|x| &x.id == p));
            let (later, next): (Vec<Issue>, Vec<Issue>) = issues.iter().cloned().partition(waits);
            // (round in a ring: none of them is under another)
            let stuck = next.is_empty();
            sorted.extend(if stuck { later.clone() } else { next });
            issues = if stuck { vec![] } else { later };
        }
        let dated = || miles.iter().filter_map(|m| m.date).chain(sorted.iter().filter_map(|i| i.due)).chain(p.target);
        let first = p.start.or_else(|| dated().min());
        let day = |d: Option<Date>| d.zip(first).map(|(d, f)| (d.0 - f.0).clamp(-MOST_DAYS, MOST_DAYS));
        let place = |n: usize, up: &Option<String>| up.as_ref().and_then(|u| sorted[..n].iter().position(|x| &x.id == u));
        Ok(ProjectTemplate {
            icon: p.icon,
            summary: p.summary,
            description: p.description,
            members: p.members,
            target: day(p.target),
            milestones: miles.iter().map(|m| PlannedMilestone { name: m.name.clone(), day: day(m.date) }).collect(),
            issues: sorted.iter().enumerate().map(|(n, i)| PlannedIssue {
                title: i.title.clone(),
                description: i.description.clone(),
                priority: i.priority.0,
                estimate: i.estimate,
                labels: i.labels.clone(),
                assignee: i.assignee.clone(),
                due: day(i.due),
                milestone: i.milestone.as_ref().and_then(|m| miles.iter().position(|x| &x.id == m)),
                under: place(n, &i.parent),
            }).collect(),
            ..Default::default()
        })
    }

    fn project_team(&self, id: &str) -> Result<usize, String> {
        self.teams.iter().position(|e| e.team.projects().iter().any(|p| p.id == id)).ok_or_else(|| "no such project".to_string())
    }

    fn set_project(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let id = s(a, "id");
        let t = self.project_team(&id)?;
        let field = s(a, "field");
        let v = a.get("value").cloned().unwrap_or(Value::Null);
        let value = match field.as_str() {
            "name" => {
                let n = bounded(v.as_str().unwrap_or("").trim().to_string(), MAX_NAME, "A name")?;
                if n.is_empty() {
                    return Err("A project needs a name".into());
                }
                json!(n)
            }
            "description" => json!(bounded(v.as_str().unwrap_or("").to_string(), MAX_TEXT, "A description")?),
            "summary" => json!(bounded(v.as_str().unwrap_or("").trim().to_string(), MAX_SUMMARY, "A summary")?),
            "lead" | "icon" => json!(v.as_str().unwrap_or("").chars().take(100).collect::<String>()),
            "state" => json!(serde_json::from_value::<ProjectState>(v).map_err(|_| "not a project state")?),
            "start" | "target" => match v.as_str().filter(|x| !x.is_empty()) {
                Some(d) => json!(Date::parse(d).ok_or("not a date")?),
                None => Value::Null,
            },
            "initiative" => {
                let i = v.as_str().unwrap_or("");
                if !i.is_empty() && !self.teams.iter().any(|t| t.team.initiatives().iter().any(|x| x.id == i)) {
                    return Err("no such initiative".into());
                }
                json!(i)
            }
            "deleted" => json!(true),
            // a register each, as labels are: two people added at once both stay
            f if f.strip_prefix("member:").is_some_and(|who| self.people(t).iter().any(|p| p.account == who)) => {
                if v.as_bool() == Some(true) { json!(true) } else { Value::Null }
            }
            _ => return Err(format!("{field} is not a project field")),
        };
        self.write(t, now, vec![(Key::new(Entity::Project, &id, &field), value)]);
        Ok(json!({}))
    }

    /// A web page kept with a project: added, changed by its id, or taken off
    fn resource(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let project = s(a, "project");
        let t = self.project_team(&project)?;
        let had = self.teams[t].team.projects().into_iter().find(|p| p.id == project).ok_or("no such project")?.resources;
        let was = opt(a, "id").map(|id| had.iter().find(|r| r.id == id).cloned().ok_or("no such link")).transpose()?;
        let id = was.as_ref().map_or_else(|| self.new_id(), |r| r.id.clone());
        let value = if a.get("deleted").and_then(|d| d.as_bool()) == Some(true) {
            Value::Null
        } else {
            let url = s(a, "url").trim().to_string();
            if !crate::fields::link_ok(&url) {
                return Err("A web address starts with https://".into());
            }
            // what a newer app put in it stays
            let (at, icon, more) = was.map_or((now, String::new(), Default::default()), |r| (r.at, r.icon, r.more));
            let icon = opt(a, "icon").map_or(icon, |i| i.chars().take(100).collect());
            json!(Resource { id: String::new(), url, title: bounded(s(a, "title").trim().to_string(), MAX_SUMMARY, "A title")?, icon, at, more })
        };
        self.write(t, now, vec![(Key::new(Entity::Project, &project, &format!("resource:{id}")), value)]);
        Ok(json!({ "id": id }))
    }

    // an issue takes a milestone of its own project's, or none
    fn milestone_fits(&self, t: usize, issue: &str, m: &Value) -> Result<(), String> {
        let team = &self.teams[t].team;
        let Some(m) = m.as_str().filter(|m| !m.is_empty()) else { return Ok(()) };
        let project = team.issue(issue).and_then(|i| i.project);
        if team.milestones().iter().any(|x| x.id == m && Some(&x.project) == project.as_ref()) {
            return Ok(());
        }
        Err("That milestone is another project's".into())
    }

    fn milestone(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let project = s(a, "project");
        let t = self.project_team(&project)?;
        let id = opt(a, "id").unwrap_or_else(|| self.new_id());
        let deleted = a.get("deleted").and_then(|d| d.as_bool()) == Some(true);
        let name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A name")?;
        if name.is_empty() && !deleted {
            return Err("A milestone needs a name".into());
        }
        let mut w = vec![(Key::new(Entity::Milestone, &id, "project"), json!(project)), (Key::new(Entity::Milestone, &id, "name"), json!(name))];
        match opt(a, "date").and_then(|d| Date::parse(&d)) {
            Some(d) => w.push((Key::new(Entity::Milestone, &id, "date"), json!(d))),
            // one that had a date, taken off
            None if opt(a, "id").is_some() => w.push((Key::new(Entity::Milestone, &id, "date"), Value::Null)),
            None => {}
        }
        if deleted {
            w = vec![(Key::new(Entity::Milestone, &id, "deleted"), json!(true))];
        }
        self.write(t, now, w);
        Ok(json!({ "id": id }))
    }

    fn post_update(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let project = s(a, "project");
        let t = self.project_team(&project)?;
        let (health, text) = Self::said_how(a)?;
        let nonce = self.new_id();
        let id = rules::update_id(&self.teams[t].me, &nonce);
        self.write(t, now, vec![(Key::new(Entity::Update, &id, "update"), json!({ "project": project, "health": health, "text": text, "nonce": nonce }))]);
        Ok(json!({ "id": id }))
    }

    fn said_how(a: &Value) -> Result<(Health, String), String> {
        let health = serde_json::from_value(json!(s(a, "health"))).map_err(|_| "on track, at risk or off track")?;
        Ok((health, bounded(s(a, "text").trim().to_string(), MAX_TEXT, "An update")?))
    }

    fn update_team(&self, id: &str) -> Result<usize, String> {
        self.teams.iter().position(|e| e.team.update_of(id).is_some()).ok_or_else(|| "That update is not here".to_string())
    }

    // what was posted stays as it was, and an app before this shows that: the
    // change is a field of its own
    fn edit_update(&mut self, a: &Value, now: i64, delete: bool) -> Result<Value, String> {
        let id = s(a, "id");
        let t = self.update_team(&id)?;
        let w = if delete {
            (Key::new(Entity::Update, &id, "deleted"), json!(true))
        } else {
            let (health, text) = Self::said_how(a)?;
            if text.is_empty() {
                return Err("Write something first".into());
            }
            (Key::new(Entity::Update, &id, "edited"), json!({ "health": health, "text": text }))
        };
        self.write(t, now, vec![w]);
        Ok(json!({}))
    }

    fn answer_update(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let update = s(a, "id");
        let t = self.update_team(&update)?;
        let text = bounded(s(a, "text").trim().to_string(), MAX_TEXT, "A comment")?;
        if text.is_empty() {
            return Err("Write something first".into());
        }
        let nonce = self.new_id();
        let id = rules::comment_id(&self.teams[t].me, &nonce);
        self.write(t, now, vec![(Key::new(Entity::Comment, &id, "created"), json!({ "update": update, "text": text, "nonce": nonce }))]);
        Ok(json!({ "id": id }))
    }

    fn progress(team: &Team, issues: &[Issue]) -> (usize, usize, u64, u64) {
        let mut n = (0, 0, 0u64, 0u64);
        for i in issues {
            let done = team.status_kind(&i.status) == Some(StatusKind::Completed);
            let cancelled = team.status_kind(&i.status) == Some(StatusKind::Cancelled);
            if cancelled {
                continue;
            }
            n.0 += 1;
            n.2 += i.estimate.unwrap_or(0) as u64;
            if done {
                n.1 += 1;
                n.3 += i.estimate.unwrap_or(0) as u64;
            }
        }
        n
    }

    fn project_json(&self, t: usize, p: &Project) -> Value {
        let team = &self.teams[t].team;
        let issues: Vec<Issue> = team.issues().into_iter().filter(|i| i.project.as_deref() == Some(&p.id)).collect();
        let (n, done, est, est_done) = Self::progress(team, &issues);
        let last = team.updates(&p.id).into_iter().next();
        json!({ "id": p.id, "team": team.id, "teamName": team.settings().name, "name": p.name, "icon": p.icon, "lead": p.lead, "members": p.members, "description": p.description, "summary": p.summary,
                "leadName": p.lead.as_ref().map(|l| self.name_of(l)), "state": p.state, "start": p.start, "target": p.target, "initiative": p.initiative,
                "issues": n, "done": done, "estimate": est, "estimateDone": est_done, "health": last.map(|u| u.health) })
    }

    fn project_page(&mut self, id: &str, now: i64) -> Result<Value, String> {
        let t = self.project_team(id)?;
        let team = &self.teams[t].team;
        let p = team.projects().into_iter().find(|p| p.id == id).ok_or("no such project")?;
        let day = today(now);
        let issues: Vec<Issue> = team.issues().into_iter().filter(|i| i.project.as_deref() == Some(id) && i.archived.is_none()).collect();
        let milestones: Vec<Value> = team
            .milestones()
            .into_iter()
            .filter(|m| m.project == id)
            .map(|m| {
                let mine: Vec<Issue> = issues.iter().filter(|i| i.milestone.as_deref() == Some(&m.id)).cloned().collect();
                let (n, done, _, _) = Self::progress(team, &mine);
                json!({ "id": m.id, "name": m.name, "date": m.date, "issues": n, "done": done })
            })
            .collect();
        let updates: Vec<Value> = team.updates(id).into_iter().map(|u| json!({ "id": u.id, "health": u.health, "text": u.text, "by": u.by, "name": self.name_of(&u.by), "at": u.at, "edited": u.edited, "mine": u.by == self.teams[t].me, "reactions": self.reacted(t, &u.reactions),
            "answers": team.answers(&u.id).into_iter().filter(|c| !c.deleted).map(|c| json!({ "id": c.id, "text": c.text, "by": c.by, "name": self.name_of(&c.by), "at": c.at, "edited": c.edited, "mine": c.by == self.teams[t].me, "reactions": self.reacted(t, &c.reactions) })).collect::<Vec<_>>() })).collect();
        let mut info = self.project_json(t, &p);
        info["description"] = json!(p.description);
        Ok(json!({ "project": info, "milestones": milestones, "updates": updates, "team": self.team_meta(t), "today": day, "extras": team.extras(id) }))
    }

    /// Every team's projects on one time line
    /// Every team's initiatives beside them, by name
    pub fn roadmap(&self, now: i64) -> Value {
        let mut out = vec![];
        let mut goals: Vec<Value> = (0..self.teams.len())
            .flat_map(|t| {
                let rung = self.team_meta(t)["rung"].clone();
                let team = self.teams[t].team.id.clone();
                self.teams[t].team.initiatives().into_iter().map(move |i| json!({ "id": i.id, "team": team, "name": i.name, "description": i.description, "target": i.target, "rung": rung }))
            })
            .collect();
        goals.sort_by_key(|i| i["name"].as_str().unwrap_or("").to_lowercase());
        for t in 0..self.teams.len() {
            for p in self.teams[t].team.projects() {
                out.push(self.project_json(t, &p));
            }
        }
        json!({ "projects": out, "initiatives": goals, "today": today(now) })
    }

    fn cycles(&mut self, team: &str, now: i64) -> Result<Value, String> {
        let t = self.at(team)?;
        let day = today(now);
        let tm = &self.teams[t].team;
        let cycles = tm.cycles();
        let issues = tm.issues();
        let out: Vec<Value> = cycles
            .iter()
            .map(|c| {
                let mine: Vec<Issue> = issues.iter().filter(|i| rules::shown_cycle(tm, &cycles, i, day).0.as_deref() == Some(&c.id)).cloned().collect();
                let carried = issues.iter().filter(|i| rules::shown_cycle(tm, &cycles, i, day) == (Some(c.id.clone()), true)).count();
                let (n, done, est, est_done) = Self::progress(tm, &mine);
                let started = mine.iter().filter(|i| tm.status_kind(&i.status) == Some(StatusKind::Started)).count();
                // who has how much of it, the most first, what nobody has last
                let mut by: std::collections::BTreeMap<Option<String>, Vec<Issue>> = Default::default();
                for i in &mine {
                    by.entry(i.assignee.clone()).or_default().push(i.clone());
                }
                let mut people: Vec<_> = by.into_iter().map(|(who, has)| (who, Self::progress(tm, &has))).filter(|(_, p)| p.0 > 0).collect();
                people.sort_by_key(|(who, p)| (who.is_none(), std::cmp::Reverse(p.0)));
                let people: Vec<Value> = people.into_iter().map(|(who, p)| json!([who, p.1, p.0])).collect();
                json!({ "started": started, "people": people, "id": c.id, "number": c.number, "start": c.start, "end": c.end, "current": c.start <= day && day <= c.end,
                        "past": c.end < day, "issues": n, "done": done, "estimate": est, "estimateDone": est_done, "carried": carried })
            })
            .collect();
        Ok(json!({ "cycles": out, "today": day }))
    }

    /// Makes an initiative of a team's, changes it or deletes it
    fn initiative(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let id = opt(a, "id").unwrap_or_else(|| self.new_id());
        let gone = a.get("deleted").and_then(|d| d.as_bool()) == Some(true);
        let w = if gone {
            (Key::new(Entity::View, &id, "deleted"), json!(true))
        } else {
            let name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A name")?;
            if name.is_empty() {
                return Err("An initiative needs a name".into());
            }
            let x = Initiative { id: String::new(), name, description: bounded(s(a, "description"), MAX_TEXT, "A description")?, target: opt(a, "target").and_then(|d| Date::parse(&d)) };
            (Key::new(Entity::View, &id, "initiative"), serde_json::to_value(x).unwrap_or(Value::Null))
        };
        self.write(t, now, vec![w]);
        if self.teams[t].team.initiatives().iter().any(|x| x.id == id) == gone {
            return Err("Your role does not allow this".into());
        }
        Ok(json!({ "id": id }))
    }

    /// Saves what new issues can start from, or deletes it
    fn issue_template(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let id = opt(a, "id").unwrap_or_else(|| self.new_id());
        let gone = a.get("deleted").and_then(|d| d.as_bool()) == Some(true);
        let w = if gone {
            (Key::new(Entity::View, &id, "deleted"), json!(true))
        } else {
            let mut x: IssueTemplate = serde_json::from_value(a.get("issue").cloned().unwrap_or(Value::Null)).map_err(|e| format!("not a template: {e}"))?;
            x.id = String::new();
            x.name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A name")?;
            if x.name.is_empty() {
                return Err("A template needs a name".into());
            }
            x.title = bounded(x.title.trim().to_string(), MAX_TITLE, "A title")?;
            x.description = bounded(x.description, MAX_TEXT, "A description")?;
            x.priority = x.priority.min(4);
            x.estimate = x.estimate.map(|e| e.min(10_000));
            x.labels.truncate(50);
            (Key::new(Entity::View, &id, "issue"), serde_json::to_value(x).unwrap_or(Value::Null))
        };
        self.write(t, now, vec![w]);
        if self.teams[t].team.issue_templates().iter().any(|x| x.id == id) == gone {
            return Err("Your role does not allow this".into());
        }
        Ok(json!({ "id": id }))
    }

    fn save_view(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let name = bounded(s(a, "name").trim().to_string(), MAX_NAME, "A name")?;
        if name.is_empty() {
            return Err("A view needs a name".into());
        }
        filter::parse(&s(a, "filter"))?;
        let id = opt(a, "id").unwrap_or_else(|| self.new_id());
        // what a newer app put in it stays
        let was = self.teams[t].team.views().into_iter().find(|v| v.id == id).or_else(|| self.personal.views.get(&id).and_then(|v| v.2.clone())).unwrap_or_default();
        let known = |h: &str| ["priority", "labels", "project", "estimate", "cycle", "due", "assignee"].contains(&h) || was.hide.iter().any(|w| w == h);
        let hide = a.get("hide").and_then(|h| h.as_array()).into_iter().flatten().filter_map(|h| h.as_str()).filter(|h| known(h)).map(String::from).collect();
        let more = was.more.clone();
        let v = View { id: String::new(), name, filter: s(a, "filter"), group: s(a, "group"), swimlane: s(a, "lanes"), order: s(a, "order"), layout: s(a, "layout"), hide, more };
        // the person's own until they share it with the team, which keeps its id
        if a.get("mine").and_then(|m| m.as_bool()) == Some(true) {
            self.set_own_view(&id, t, Some(v), now)?;
        } else {
            self.write(t, now, vec![(Key::new(Entity::View, &id, "view"), serde_json::to_value(v).unwrap_or(Value::Null))]);
            if self.teams[t].team.views().iter().all(|v| v.id != id) {
                return Err("your role may not change the team's views".into());
            }
            if self.personal.views.contains_key(&id) {
                // the team's first: cut short between, it is there twice, not gone
                self.keep()?;
                self.set_own_view(&id, t, None, now)?;
            }
        }
        Ok(json!({ "id": id }))
    }

    fn set_own_view(&mut self, id: &str, t: usize, v: Option<View>, now: i64) -> Result<(), String> {
        let at = self.personal.views.get(id).map_or(now, |v| now.max(v.0 + 1));
        self.personal.views.insert(id.into(), (at, self.teams[t].team.id.clone(), v));
        self.save_personal()
    }

    /// A team's views, then the person's own of it, marked `mine`
    fn views(&self, t: usize) -> Vec<Value> {
        let team = &self.teams[t].team;
        let shared = team.views();
        let own = self.personal.views.iter().filter(|(id, v)| v.1 == team.id && shared.iter().all(|s| &s.id != *id)).filter_map(|(id, v)| {
            let mut v = json!(v.2.as_ref()?);
            v["id"] = json!(id);
            v["mine"] = json!(true);
            Some(v)
        });
        shared.iter().map(|v| json!(v)).chain(own).collect()
    }

    pub fn search(&mut self, text: &str, now: i64) -> Value {
        self.reindex();
        let day = today(now);
        let hits = self.index.query(text, 50);
        let rows: Vec<Value> = hits
            .into_iter()
            .filter_map(|(team, id)| {
                let t = self.at(&team).ok()?;
                let tm = &self.teams[t].team;
                let i = tm.issue(&id)?;
                Some(self.row(t, &i, &tm.cycles(), day, &HashMap::new()))
            })
            .collect();
        // the one called so now before one that was
        let mut rows = rows;
        rows.sort_by_key(|r| !r["key"].as_str().is_some_and(|k| k.eq_ignore_ascii_case(text.trim())));
        json!({ "rows": rows })
    }

    fn set_team(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let field = s(a, "field");
        let v = a.get("value").cloned().unwrap_or(Value::Null);
        let w = match field.as_str() {
            "name" => (Key::new(Entity::Team, "", "name"), json!(bounded(v.as_str().unwrap_or("").trim().to_string(), MAX_NAME, "A name")?)),
            "estimates" => (Key::new(Entity::Team, "", "estimates"), json!(serde_json::from_value::<Estimates>(v).map_err(|_| "not an estimate scale")?)),
            "cycleWeeks" => (Key::new(Entity::Team, "", "cycleWeeks"), json!(v.as_u64().unwrap_or(0).min(8))),
            "archiveMonths" => (Key::new(Entity::Team, "", "archiveMonths"), json!(v.as_u64().filter(|n| (1..=120).contains(n)).ok_or("from 1 month to 120")?)),
            "cycleStart" => (Key::new(Entity::Team, "", "cycleStart"), json!(Date::parse(v.as_str().unwrap_or("")).ok_or("not a date")?)),
            "guestIssues" | "private" => (Key::new(Entity::Team, "", &field), json!(v.as_bool().unwrap_or(false))),
            "wip" => (Key::new(Entity::Status, &s(a, "status"), "wip"), v.as_u64().map(|n| json!(n.min(10_000))).unwrap_or(Value::Null)),
            "removeLabel" => (Key::new(Entity::Label, v.as_str().unwrap_or(""), "deleted"), json!(true)),
            "labelName" | "statusName" => {
                let (of, id) = if field == "labelName" { (Entity::Label, s(a, "label")) } else { (Entity::Status, s(a, "status")) };
                let team = &self.teams[t].team;
                if !team.labels().iter().any(|l| of == Entity::Label && l.id == id) && !team.statuses().iter().any(|x| of == Entity::Status && x.id == id) {
                    return Err("It is no longer the team's".into());
                }
                (Key::new(of, &id, "name"), json!(named(&v)?))
            }
            "labelColor" => {
                let c = v.as_str().filter(|c| is_colour(c)).ok_or("not a colour")?;
                let id = s(a, "label");
                if !self.teams[t].team.labels().iter().any(|l| l.id == id) {
                    return Err("The team has no such label".into());
                }
                (Key::new(Entity::Label, &id, "color"), json!(c))
            }
            // among those of its kind: `value` 1 is one further on, -1 one back
            "statusMove" => {
                let id = s(a, "status");
                let all = self.teams[t].team.statuses();
                let kind = all.iter().find(|x| x.id == id).ok_or("The team has no such status")?.kind;
                let like: Vec<_> = all.iter().filter(|x| x.kind == kind).collect();
                let at = like.iter().position(|x| x.id == id).unwrap_or(0) as i64;
                let to = at + v.as_i64().unwrap_or(0).signum();
                if to == at || to < 0 || to >= like.len() as i64 {
                    return Ok(self.team_meta(t));
                }
                let order = |n: i64| usize::try_from(n).ok().and_then(|n| like.get(n)).map(|x| x.order.as_str());
                let (from, till) = if to > at { (to, to + 1) } else { (to - 1, to) };
                (Key::new(Entity::Status, &id, "order"), json!(crate::order::between(order(from), order(till))))
            }
            // its issues are shown under the first of its kind that is left
            "removeStatus" => {
                let id = v.as_str().unwrap_or("").to_string();
                let all = self.teams[t].team.statuses();
                let kind = all.iter().find(|x| x.id == id).ok_or("The team has no such status")?.kind;
                if all.iter().filter(|x| x.kind == kind).count() < 2 {
                    return Err("It is the last of its kind".into());
                }
                (Key::new(Entity::Status, &id, "deleted"), json!(true))
            }
            "addStatus" => {
                let kind = StatusKind::parse(&s(a, "kind")).filter(|k| *k != StatusKind::Triage).ok_or("not a kind of status")?;
                let name = named(&v)?;
                let all = self.teams[t].team.statuses();
                if all.len() >= 40 {
                    return Err("A team has at most 40 statuses".into());
                }
                let after = crate::order::between(all.iter().rfind(|x| x.kind == kind).map(|x| x.order.as_str()), None);
                let id = self.new_id();
                self.write(t, now, vec![(Key::new(Entity::Status, &id, "name"), json!(name)), (Key::new(Entity::Status, &id, "kind"), json!(kind)), (Key::new(Entity::Status, &id, "order"), json!(after))]);
                self.tick(now);
                return Ok(self.team_meta(t));
            }
            _ => return Err(format!("{field} is not a team setting")),
        };
        self.write(t, now, vec![w]);
        self.tick(now);
        Ok(self.team_meta(t))
    }

    fn template(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let t = self.at(&s(a, "team"))?;
        let mut tpl: Template = serde_json::from_value(a.get("template").cloned().unwrap_or(Value::Null)).map_err(|e| format!("not a recurring issue: {e}"))?;
        tpl.title = bounded(tpl.title.trim().to_string(), MAX_TITLE, "A title")?;
        // an edit keeps the template's author and nonce; a new one is ours
        let (id, author, nonce) = match opt(a, "id").and_then(|id| self.teams[t].team.templates().into_iter().find(|x| x.id == id)) {
            Some(old) => (old.id, old.author, old.nonce),
            None => {
                let nonce = self.new_id();
                (rules::template_id(&self.teams[t].me, &nonce), self.teams[t].me.clone(), nonce)
            }
        };
        tpl.id = String::new();
        tpl.author = author;
        tpl.nonce = nonce;
        self.write(t, now, vec![(Key::new(Entity::Template, &id, "template"), serde_json::to_value(tpl).unwrap_or(Value::Null))]);
        self.tick(now);
        Ok(json!({ "id": id }))
    }
}

fn is_colour(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn named(v: &Value) -> Result<String, String> {
    let name = bounded(v.as_str().unwrap_or("").trim().to_string(), MAX_NAME, "A name")?;
    if name.is_empty() { Err("It needs a name".into()) } else { Ok(name) }
}

/// `eng-42-fix-the-gate` (Linear's form): lower case, words joined by `-`,
/// at most 60 characters
pub fn branch_name(form: &str, prefix: &str, n: Option<u64>, title: &str) -> String {
    let slug: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let num = n.map_or("new".to_string(), |n| n.to_string());
    let form = if form.is_empty() { "{prefix}-{number}-{title}" } else { form };
    let out = form.replace("{prefix}", &prefix.to_lowercase()).replace("{number}", &num).replace("{title}", &slug);
    let mut out: String = out.chars().take(60).collect();
    while out.ends_with('-') {
        out.pop();
    }
    out
}
