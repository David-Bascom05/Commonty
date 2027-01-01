//! Teams shared with other people (docs/design/projects.md, Teams with other
//! people): a team made in a family or an organisation is one shared
//! namespace of its files, found by the team's id. Each device writes only
//! files of its own (log.rs), first in its account's own saves; here, behind
//! the window, they are carried into the namespace and the others' brought.
//! Who is in a team and what they may do is the space's access record.
pub mod aside;
pub mod given;
pub mod pictures;

use crate::log::{Name, MOST_BYTES};
use crate::APP;
use commonty_accounts::Speaker;
use commonty_accounts_core::access::{role_of, rung_level, Access as Record, Service, Where, Who};
use commonty_accounts_core::org::Role;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::Checker;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::Sitting;
use commonty_app_device::signin::Speak;
use commonty_projects::model::{Kind, Rung};
use commonty_projects::store::{Access, Change, Person, NOW};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

// what is known of the shared teams, on this device alone
const KNOWN: &str = ".commonty/projects/shared";
// there once this device has looked for shared teams: those it finds the first
// time were shared before it was set up, and are no news
const LOOKED: &str = ".commonty/projects/looked";
// another device's commit first: the namespace is opened again and what is
// still to go goes with it
const TURNS: usize = 4;

/// One person of a team, and their rung from each length of the access record on
#[derive(Clone, Serialize, Deserialize)]
struct Seat {
    name: String,
    guest: bool,
    rungs: Vec<(u64, u8)>,
}

/// Another's file as it was last read: how long, by whom, and the length of
/// the access record it was signed at
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theirs {
    size: u64,
    time: u64,
    by: String,
    at: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Shared {
    space: String,
    // the person's own account's key
    me: String,
    // the access record's length these are of; 0: made here, not read yet
    len: u64,
    people: BTreeMap<String, Seat>,
    // every file of the namespace; the account's own are read from its saves
    files: BTreeMap<String, Theirs>,
    // the team's own namespace is this person's to read, not a project of it only
    #[serde(default = "yes")]
    whole: bool,
    // its projects with a namespace of their own, by the project's id
    #[serde(default)]
    projects: BTreeMap<String, given::Given>,
    // the pictures in its namespace, by address
    #[serde(default)]
    pictures: BTreeSet<String>,
    // shared with this person since the last round, and not told of yet
    #[serde(default)]
    untold: bool,
}

fn yes() -> bool {
    true
}

/// Every shared team this device knows, by the team's id
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Known(BTreeMap<String, Shared>);

/// Whether a space's id is an access record's
pub fn is_space(space: &str) -> bool {
    commonty_accounts::users::hex32(space).is_ok()
}

#[cfg(all(test, unix))]
pub(crate) fn pictures_of(device: &Device, team: &str) -> BTreeSet<String> {
    Known::read(device).0.get(team).map(|s| s.pictures.clone()).unwrap_or_default()
}

fn mark(record: &str, team: &str) -> String {
    blake3::derive_key("commonty projects shared team v1", format!("{record}/{team}").as_bytes())[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// A team's namespace. Its id holds the team's own, so a listing says which
/// are teams and none has to be opened to find out
fn namespace(record: &str, team: &str) -> Namespace {
    Namespace { record: record.into(), service: "files".into(), thing: format!("{team}{}", mark(record, team)) }
}

/// Whether a namespace is Projects': a team's, or one project's
pub fn ours(ns: &Namespace) -> bool {
    team_of(ns).is_some() || given::project_of(ns).is_some()
}

/// The team a namespace is of, if it is one's
pub fn team_of(ns: &Namespace) -> Option<String> {
    let team = ns.thing.get(..32)?;
    (ns.service == "files" && *ns == namespace(&ns.record, team)).then(|| team.to_string())
}

fn rung(level: u8) -> Rung {
    match level {
        0 => Rung::None,
        1 => Rung::Read,
        2 => Rung::Comment,
        3 => Rung::Write,
        4 => Rung::Manage,
        _ => Rung::Owner,
    }
}

impl Seat {
    // what they held when the record was `at` long; 0 is a change written
    // before this device had read it, judged as when they came in
    fn at(&self, at: u64) -> (u64, u8) {
        let first = self.rungs.first().copied().unwrap_or((0, 0));
        self.rungs.iter().rev().find(|r| r.0 <= at).copied().unwrap_or(if at == 0 { first } else { (0, 0) })
    }
}

/// A team's people, as its space's access record says
pub struct Seats(Mutex<Shared>);

impl Seats {
    pub fn put(&self, known: &Known, team: &str) {
        if let Some(s) = known.0.get(team) {
            *self.held() = s.seated();
        }
    }
    fn held(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Shared {
    // as Seats holds it: everyone's place in the team, given projects counted in
    fn seated(&self) -> Shared {
        Shared { people: self.everyone(), ..self.clone() }
    }
}

impl Access for Seats {
    fn rung(&self, account: &str, position: u64) -> Rung {
        self.held().people.get(account).map_or(Rung::None, |s| rung(if position == NOW { s.rungs.last().map_or(0, |r| r.1) } else { s.at(position).1 }))
    }
    fn kind(&self, account: &str) -> Kind {
        if self.held().people.get(account).is_some_and(|s| s.guest) { Kind::Guest } else { Kind::Person }
    }
    fn people(&self) -> Vec<Person> {
        let held = self.held();
        let now = held.people.iter().filter(|(_, s)| s.rungs.last().is_some_and(|r| r.1 > 0));
        now.map(|(k, s)| Person { account: k.clone(), name: s.name.clone(), kind: if s.guest { Kind::Guest } else { Kind::Person } }).collect()
    }
    // a file counts only for the account that signed it (Known::judged): the
    // devices named in it are that account's own word
    fn holds(&self, account: &str, _device: &str) -> bool {
        self.held().people.contains_key(account)
    }
    fn position(&self) -> u64 {
        self.held().len
    }
}

impl Known {
    pub fn read(device: &Device) -> Known {
        let read = device.saves(APP).read_here(KNOWN);
        let bytes = read.inspect_err(|e| eprintln!("projects: the shared teams known here: {e}")).ok().flatten();
        bytes.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Changes what is known, one change at a time: two at once lose nothing
    fn change<T>(device: &Device, f: impl FnOnce(&mut Known) -> T) -> Result<T, String> {
        let s = device.this_sitting().ok_or("locked")?;
        s.memory(|_: &mut crate::Open| {
            let mut known = Known::read(device);
            let out = f(&mut known);
            known.keep(device).map(|_| out)
        })
        .ok_or("locked")?
    }

    /// Kept after a round, which began with `began` and took its time
    fn keep_since(self, device: &Device, began: &Known) -> Result<(), String> {
        Known::change(device, |now| *now = self.with_since(std::mem::take(now), began))
    }

    // what a round made of `began`, with what was made, given and told of
    // meanwhile (`now`); what the round found gone stays gone
    fn with_since(mut self, now: Known, began: &Known) -> Known {
        for (team, s) in now.0 {
            let was = began.0.get(&team);
            let Some(ours) = self.0.get_mut(&team) else {
                if was.is_none() {
                    self.0.insert(team, s);
                }
                continue;
            };
            ours.untold &= s.untold || !was.is_some_and(|w| w.untold);
            for (project, g) in s.projects {
                let given = was.and_then(|w| w.projects.get(&project));
                match ours.projects.get_mut(&project) {
                    Some(o) => o.untold &= g.untold || !given.is_some_and(|w| w.untold),
                    None if given.is_none() => { ours.projects.insert(project, g); }
                    None => {}
                }
            }
        }
        self
    }

    fn keep(&self, device: &Device) -> Result<(), String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        device.saves(APP).keep_here(KNOWN, &bytes).map_err(|e| e.to_string())
    }

    /// Who the person is in a shared team, its space and its people
    pub fn seats(&self, team: &str) -> Option<(String, String, Arc<Seats>)> {
        self.0.get(team).map(|s| (s.me.clone(), s.space.clone(), Arc::new(Seats(Mutex::new(s.seated())))))
    }

    /// Whether any team is shared
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }

    /// What was shared with this person and not told of yet
    pub fn untold(&self) -> Vec<Untold> {
        let one = |t: &String, s: &Shared, project, by| Untold { team: t.clone(), me: s.me.clone(), project, by };
        let teams = self.0.iter().filter(|(_, s)| s.untold && s.whole).map(|(t, s)| one(t, s, None, None));
        let given = self.0.iter().flat_map(|(t, s)| s.projects.iter().filter(|(_, g)| g.untold).map(move |(p, g)| one(t, s, Some(p.clone()), g.giver().map(|p| p.name.clone()))));
        teams.chain(given).collect()
    }

    /// The others' files
    pub fn theirs(&self) -> impl Iterator<Item = (Name, &Theirs)> {
        let all = self.0.values().flat_map(|s| s.files.iter().chain(s.projects.values().flat_map(|g| &g.files)).filter(|f| f.1.by != s.me));
        all.filter_map(|(n, f)| Some((Name::parse(n)?, f)))
    }

    /// The changes of another's file that count: only those its signer wrote,
    /// none of them judged by more than the signer held when it was signed
    pub fn judged(&self, name: &Name, changes: Vec<Change>) -> Vec<Change> {
        if let Some(project) = &name.given {
            return self.0.get(&name.team).map_or(vec![], |s| given::judged(s, project, name, changes));
        }
        let Some((s, f)) = self.0.get(&name.team).and_then(|s| Some((s, s.files.get(&name.to_string())?))) else { return vec![] };
        let Some(seat) = s.people.get(&f.by) else { return vec![] };
        let then = seat.at(f.at);
        let mut out: Vec<Change> = changes.into_iter().filter(|c| c.author == f.by).collect();
        for c in &mut out {
            if c.position > f.at || seat.at(c.position).1 > then.1 {
                c.position = then.0;
            }
        }
        out
    }

    /// The person's own files not yet in their team's namespace, by team
    fn unsent<'a>(&self, mine: &'a Mine) -> BTreeMap<&'a str, Vec<&'a (Name, Vec<u8>)>> {
        let mut out: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        // someone who only reads a team, or was given a project of it, has
        // nothing to carry into it (given.rs)
        for f in mine.iter().filter(|f| self.0.get(&f.0.team).is_none_or(Shared::writes)) {
            // a file only ever grows: the longer one is the newer
            let there = self.0.get(&f.0.team).and_then(|s| s.files.get(&f.0.to_string())).is_some_and(|t| t.size >= f.1.len() as u64);
            if !there {
                out.entry(&f.0.team).or_default().push(f);
            }
        }
        out
    }
}

pub(crate) type Mine = Vec<(Name, Vec<u8>)>;

/// Another's file as this device keeps it
pub fn read(device: &Device, name: &Name) -> Result<Vec<u8>, String> {
    device.saves(APP).read_here(&name.to_string())?.ok_or_else(|| format!("{name} is not on this device"))
}

// the account's own files of shared teams, whichever of its devices wrote them
pub(crate) fn mine(device: &Device) -> Result<Mine, String> {
    let mut out = vec![];
    for name in crate::files(device)?.1.into_keys().filter(|n| n.shared) {
        if let Some(t) = device.saves(APP).read(&name.to_string())? {
            // two devices never write one, so there are no others beside it
            out.push((name, t.bytes.to_vec()));
        }
    }
    Ok(out)
}

/// The teams with something of this account's still to be carried
pub fn waiting(device: &Device) -> Result<BTreeSet<String>, String> {
    let (known, mine) = (Known::read(device), mine(device)?);
    Ok(known.unsent(&mine).into_keys().map(String::from).collect())
}

/// A team being made in `space`: the person holds it until its record is read
pub fn begin(device: &Device, who: &str, space: &str) -> Result<(String, Arc<Seats>), String> {
    let me = hex::encode(device.account_key()?);
    let seat = Seat { name: who.into(), guest: false, rungs: vec![(0, 4)] };
    let s = Shared { space: space.into(), me: me.clone(), people: BTreeMap::from([(me.clone(), seat)]), whole: true, ..Default::default() };
    Ok((me, Arc::new(Seats(Mutex::new(s)))))
}

/// Remembers a team just made, to be there after a lock with no network
pub fn made(device: &Device, team: &str, seats: &Seats) -> Result<(), String> {
    Known::change(device, |known| {
        known.0.entry(team.into()).or_insert_with(|| seats.held().clone());
    })
}

// what each person held at every length of the record, at each of `teams`
fn fold(chain: &commonty_accounts_worker::orgs::Chain, users: &commonty_accounts::Users, record: &Key, now: u64, teams: &[(String, Key)]) -> Result<BTreeMap<String, BTreeMap<String, Seat>>, String> {
    let names = users.records();
    let mut check = Checker::new(&users.owner(), Some(users.admins()), record).attested_by(Some(users.pinned_names_key()?));
    let mut out: BTreeMap<String, BTreeMap<String, Seat>> = teams.iter().map(|t| (t.0.clone(), BTreeMap::new())).collect();
    for change in &chain.changes {
        check.feed(&names, change, now).map_err(|e| e.message())?;
        let (len, Some(a)) = (check.len(), check.access()) else { return Err("an access record with nothing in it".into()) };
        for (team, thing) in teams {
            let seats = out.entry(team.clone()).or_default();
            let mut all = named(a);
            all.extend(seats.keys().filter_map(|k| commonty_accounts::users::hex32(k).ok()));
            for k in all {
                let level = rung_level(a, &k, &Where::Thing(Service::Files, *thing));
                let guest = !matches!(role_of(a, &k), Some(Role::Owner | Role::Admin | Role::Member));
                let id = hex::encode(k);
                if level == 0 && !seats.contains_key(&id) {
                    continue;
                }
                let s = seats.entry(id).or_insert_with(|| Seat { name: String::new(), guest, rungs: vec![] });
                s.guest = guest;
                if s.rungs.last().is_none_or(|r| r.1 != level) {
                    s.rungs.push((len, level));
                }
            }
        }
    }
    Ok(out)
}

fn named(a: &Record) -> BTreeSet<Key> {
    let granted = a.grants.iter().filter_map(|g| if let Who::Person(p) = g.who { Some(p) } else { None });
    a.org.members.iter().map(|m| m.key).chain(a.teams.iter().flat_map(|t| t.people.iter().copied())).chain(granted).collect()
}

/// Carries this account's changes into its teams' namespaces and brings the
/// others'. Whether anything of theirs came
pub fn carry(s: &Sitting) -> Result<bool, String> {
    carry_with(s, &mine(s.device())?)
}

// with the account's own files as they were read when the round began
pub(crate) fn carry_with(s: &Sitting, mine: &Mine) -> Result<bool, String> {
    let device = s.device();
    use commonty_app_core::org::Org;
    use commonty_app_org::prelude::*;
    let mut records: BTreeSet<String> = BTreeSet::new();
    for o in device.org(&Org::List)?.as_array().into_iter().flatten() {
        records.extend(o["id"].as_str().map(String::from));
    }
    let first = device.saves(APP).read_here(LOOKED)?.is_none();
    let (mut came, mut out) = (false, Ok(()));
    for record in records {
        match space(s, &record, mine, first) {
            Ok(c) => came |= c,
            // the other spaces' still go; this one with the next round
            Err(e) => out = Err(e),
        }
    }
    if first && out.is_ok() {
        device.saves(APP).keep_here(LOOKED, b"1").map_err(|e| e.to_string())?;
    }
    out.map(|_| came)
}

/// A team shared with the person, or a project of it they are a guest on
pub struct Untold {
    pub team: String,
    pub project: Option<String>,
    /// the person's own account's key
    pub me: String,
    /// who gave the project
    pub by: Option<String>,
}

/// `all` are told of
pub fn told(device: &Device, all: &[&Untold]) -> Result<(), String> {
    Known::change(device, |known| {
        for u in all {
            let Some(s) = known.0.get_mut(&u.team) else { continue };
            match &u.project {
                None => s.untold = false,
                Some(p) => if let Some(g) = s.projects.get_mut(p) { g.untold = false },
            }
        }
    })
}

fn space(sitting: &Sitting, record: &str, mine: &Mine, first: bool) -> Result<bool, String> {
    let device = sitting.device();
    let (users, account) = (device.users()?, device.account_key()?);
    let key = device.with_client(|c| Ok(c.device_key()))?;
    let id = commonty_accounts::users::hex32(record)?;
    let began = Known::read(device);
    let mut known = began.clone();
    let all = device.shared_namespaces(record, Service::Files)?;
    let listed: BTreeSet<String> = all.iter().filter_map(team_of).collect();
    let projects: BTreeSet<String> = all.iter().filter_map(given::project_of).collect();
    // made here and carried nowhere yet: any other is listed, or not theirs
    let made: BTreeSet<String> = known.0.iter().filter(|(t, s)| s.space == record && s.whole && s.files.is_empty() && mine.iter().any(|f| &f.0.team == *t)).map(|(t, _)| t.clone()).collect();
    let teams: Vec<String> = listed.union(&made).cloned().collect();
    // made since this round read the account's own files (`mine`), and looked
    // at by no round yet: it stays as it is and goes with the next one
    let since: BTreeSet<String> = known.0.iter().filter(|(t, s)| s.space == record && s.whole && s.len == 0 && !teams.contains(t)).map(|(t, _)| t.clone()).collect();
    // no longer this person's to read
    let before = known.0.len();
    for (t, s) in known.0.iter_mut().filter(|(t, s)| s.space == record && !since.contains(*t)) {
        s.projects.retain(|p, _| projects.contains(p));
        s.whole = teams.contains(t);
        if !s.whole {
            (s.files, s.people, s.pictures) = Default::default();
        }
    }
    known.0.retain(|_, s| s.space != record || s.whole || !s.projects.is_empty());
    let mut came = known.0.len() != before;
    if teams.is_empty() && projects.is_empty() {
        if came { known.keep_since(device, &began)?; }
        return Ok(came);
    }
    let chain = users.access_read(&id, &account, &Speak(key.as_ref()) as &dyn Speaker)?;
    let len = chain.changes.len() as u64;
    if teams.iter().any(|t| known.0.get(t).is_none_or(|s| s.len != len || s.people.is_empty())) {
        let things = teams.iter().map(|t| Ok((t.clone(), commonty_accounts::users::hex32(&namespace(record, t).thing)?))).collect::<Result<Vec<_>, String>>()?;
        for (team, people) in fold(&chain, &users, &id, crate::now() as u64, &things)? {
            let s = known.0.entry(team).or_default();
            // (one this person makes has them in it from the start)
            s.untold |= s.people.is_empty() && !first;
            (s.space, s.me, s.len, s.people, s.whole) = (record.into(), hex::encode(account), len, people, true);
        }
        came = true;
    }
    // a person's name is how they are shown, and may change
    let state = users.state()?;
    for s in teams.iter().filter_map(|t| known.0.get(t)).map(|s| s.space.clone()).collect::<BTreeSet<_>>() {
        for (k, seat) in known.0.values_mut().filter(|x| x.space == s).flat_map(|x| x.people.iter_mut()) {
            let name = commonty_accounts::users::hex32(k).ok().and_then(|k| state.username(&k)).unwrap_or_else(|| k[..8].to_string());
            came |= name != seat.name;
            seat.name = name;
        }
    }
    let mut out = Ok(());
    for team in &teams {
        let mut last = Ok(false);
        for _ in 0..TURNS {
            last = one(sitting, record, team, &mut known, mine);
            if last.is_ok() {
                break;
            }
        }
        match last {
            Ok(c) => came |= c,
            Err(e) => out = Err(e),
        }
    }
    for project in &projects {
        let mut last = Ok(false);
        for _ in 0..TURNS {
            last = given::round(sitting, record, project, &mut known, false, !first);
            if last.is_ok() {
                break;
            }
        }
        match last {
            Ok(c) => came |= c,
            Err(e) => out = Err(e),
        }
    }
    known.keep_since(device, &began)?;
    out.map(|_| came)
}

// one team's namespace, opened once: the person's own files in, the others' out
fn one(sitting: &Sitting, record: &str, team: &str, known: &mut Known, mine: &Mine) -> Result<bool, String> {
    let device = sitting.device();
    // before the texts that show them
    if let Some(s) = known.0.get_mut(team).filter(|s| s.writes()) {
        pictures::give(device, &namespace(record, team), pictures::shown(sitting, team, &s.me, None), &mut s.pictures);
    }
    let unsent = known.unsent(mine).remove(team).unwrap_or_default();
    let me = known.0.get(team).map(|s| s.me.clone()).unwrap_or_default();
    let had = known.0.get(team).map(|s| s.files.clone()).unwrap_or_default();
    let now = crate::now() as u64;
    let (files, new, shown) = device.with_shared(namespace(record, team), !unsent.is_empty(), |c| {
        let (mut files, mut new, mut shown) = (BTreeMap::new(), vec![], BTreeSet::new());
        for e in c.entries() {
            if crate::pictures::is_one(&e.name) {
                shown.insert(e.name);
                continue;
            }
            let ours = Name::parse(&e.name).is_some_and(|n| n.shared && n.team == team) && e.size <= MOST_BYTES as u64;
            if !ours {
                continue;
            }
            if let Some(f) = had.get(&e.name).filter(|f| f.size == e.size && f.time == e.time) {
                files.insert(e.name, f.clone());
                continue;
            }
            // one that is not signed as it should be is left out, and hides
            // nobody else's
            let read = c.signed(&e.name).and_then(|by| by.ok_or_else(|| "nobody signed it".into())).and_then(|by| Ok((by, c.get(&e.name)?)));
            match read {
                Ok(((by, at), bytes)) => {
                    let by = hex::encode(by);
                    if by != me {
                        new.push((e.name.clone(), bytes));
                    }
                    files.insert(e.name, Theirs { size: e.size, time: e.time, by, at });
                }
                Err(why) => eprintln!("projects: {} is not taken: {why}", e.name),
            }
        }
        let mut put = false;
        for (name, bytes) in &unsent {
            let name = name.to_string();
            if files.get(&name).is_none_or(|f: &Theirs| f.size < bytes.len() as u64) {
                c.put(&name, bytes, now)?;
                put = true;
            }
        }
        if put {
            c.commit()?;
        }
        for (name, bytes) in unsent.iter().filter(|_| put) {
            files.insert(name.to_string(), Theirs { size: bytes.len() as u64, time: now, by: me.clone(), at: 0 });
        }
        Ok((files, new, shown))
    })?;
    let came = !new.is_empty();
    for (name, bytes) in new {
        device.saves(APP).keep_here(&name, &bytes).map_err(|e| e.to_string())?;
    }
    if let Some(s) = known.0.get_mut(team) {
        (s.files, s.pictures) = (files, shown);
    }
    Ok(came)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_projects::store::{Entity, Key as Field, Stamp};
    use serde_json::json;

    const TEAM: &str = "0123456789abcdef0123456789abcdef";

    fn change(author: &str, position: u64) -> Change {
        Change { stamp: Stamp { lamport: 1, peer: 7 }, author: author.into(), device: "d".into(), at: 1, position, key: Field::new(Entity::Team, "", "name"), value: json!("x") }
    }

    // ravi came in at 3 with Manage and has had Write since 6; one file of his
    // was signed at 4, one at 8
    fn known() -> Known {
        let file = |at| Theirs { size: 1, time: 1, by: "ravi".into(), at };
        let files = [(0u64, 4u64), (1, 8)].map(|(n, at)| (Name { team: TEAM.into(), money: false, shared: true, given: None, peer: 7, n }.to_string(), file(at)));
        let ravi = Seat { name: "ravi".into(), guest: false, rungs: vec![(3, 4), (6, 3)] };
        Known(BTreeMap::from([(TEAM.to_string(), Shared { me: "ann".into(), people: BTreeMap::from([("ravi".to_string(), ravi)]), files: files.into(), ..Default::default() })]))
    }

    fn rungs(n: u64, changes: Vec<Change>) -> Vec<Rung> {
        let known = known();
        let seats = known.seats(TEAM).unwrap().2;
        let name = Name { team: TEAM.into(), money: false, shared: true, given: None, peer: 7, n };
        known.judged(&name, changes).into_iter().map(|c| seats.rung(&c.author, c.position)).collect()
    }

    #[test]
    fn a_file_counts_only_for_whoever_signed_it() {
        assert_eq!(rungs(0, vec![change("ann", 3), change("ravi", 3)]), [Rung::Manage]);
    }

    #[test]
    fn a_change_is_judged_by_no_more_than_its_signer_held_then() {
        // what was signed while he managed stays as it was; what is signed
        // since does not say it was written before
        assert_eq!(rungs(0, vec![change("ravi", 4)]), [Rung::Manage]);
        assert_eq!(rungs(1, vec![change("ravi", 4), change("ravi", 0), change("ravi", 99), change("ravi", 7)]), [Rung::Write; 4]);
    }

    #[test]
    fn a_round_loses_nothing_of_what_was_kept_while_it_ran() {
        let team = |untold, projects: &[&str]| Shared { untold, projects: projects.iter().map(|p| (p.to_string(), Default::default())).collect(), ..Default::default() };
        let known = |all: Vec<(&str, Shared)>| Known(all.into_iter().map(|(t, s)| (t.to_string(), s)).collect());
        let began = known(vec![("told", team(true, &["p"])), ("gone", team(false, &[]))]);
        // the round finds one gone and one new; meanwhile one was made, one told of and a project given
        let round = known(vec![("told", team(true, &[])), ("new", team(true, &[]))]);
        let now = known(vec![("told", team(false, &["p", "given"])), ("gone", team(false, &[])), ("made", team(false, &[]))]);
        let all = round.with_since(now, &began).0;
        assert_eq!(all.iter().map(|(t, s)| (t.as_str(), s.untold)).collect::<Vec<_>>(), [("made", false), ("new", true), ("told", false)]);
        assert_eq!(all["told"].projects.keys().collect::<Vec<_>>(), ["given"]);
    }

    #[test]
    fn a_teams_namespace_says_which_team_it_is_and_no_other_is_taken_for_one() {
        let record = "f0".repeat(32);
        let ns = namespace(&record, TEAM);
        assert_eq!(team_of(&ns), Some(TEAM.into()));
        assert_eq!(team_of(&Namespace { record: "a1".repeat(32), ..ns.clone() }), None);
        assert_eq!(team_of(&Namespace { service: "photos".into(), ..ns.clone() }), None);
        assert_eq!(team_of(&Namespace { thing: "0".repeat(64), ..ns }), None);
        let name = known().theirs().next().unwrap().0.to_string();
        assert!(commonty_app_core::apps::hidden_from_files(&name) && commonty_app_core::apps::declared(APP, &name).is_ok());
    }
}
