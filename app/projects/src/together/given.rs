//! A guest on one project (docs/design/projects.md, A guest on one project):
//! the project's own namespace beside its team's. Whoever writes in the team
//! puts there what the project is now, for as long as it has a guest; the
//! guest puts there what they said and made, and never reaches the team's.
use super::*;
use crate::log::{Part, SavedLog, FULL, MOST};
use commonty_app_device::sitting::Sitting;
use commonty_projects::store::{Entity, Stamp};
use std::collections::HashSet;

/// One project's namespace, as this device last read it
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Given {
    pub len: u64,
    pub people: BTreeMap<String, Seat>,
    pub files: BTreeMap<String, Theirs>,
}

const WRITE: u8 = 3;

impl Seat {
    pub(super) fn level(&self) -> u8 {
        self.rungs.last().map_or(0, |r| r.1)
    }

    // what either gives: a guest is given a project beside what they had
    fn with(&self, other: &Seat) -> Seat {
        let mut lens: Vec<u64> = self.rungs.iter().chain(&other.rungs).map(|r| r.0).collect();
        lens.sort_unstable();
        lens.dedup();
        let level = |s: &Seat, at| s.rungs.iter().rev().find(|r| r.0 <= at).map_or(0, |r| r.1);
        Seat { rungs: lens.into_iter().map(|at| (at, level(self, at).max(level(other, at)))).collect(), ..self.clone() }
    }
}

impl Given {
    fn has_guest(&self) -> bool {
        self.people.values().any(|p| p.guest && p.level() >= WRITE)
    }
}

impl Shared {
    /// Everyone of the team here. A guest of a project may comment, whatever
    /// lets them write files in its namespace
    pub(super) fn everyone(&self) -> BTreeMap<String, Seat> {
        let mut out = self.people.clone();
        for (k, seat) in self.projects.values().flat_map(|g| &g.people) {
            let mut seat = seat.clone();
            if seat.guest {
                seat.rungs.iter_mut().for_each(|r| r.1 = r.1.min(2));
            } else if self.whole {
                // a member of the team: the team says what they may do
                continue;
            }
            let both = out.get(k).map_or_else(|| seat.clone(), |had| had.with(&seat));
            out.insert(k.clone(), both);
        }
        out
    }

    /// Whether the person writes in the team itself, not in a project of it only
    pub(super) fn writes(&self) -> bool {
        self.whole && self.people.get(&self.me).is_some_and(|s| s.level() >= WRITE)
    }
}

/// A project's namespace: its id holds the project's own
fn namespace(record: &str, project: &str) -> Namespace {
    let mark = blake3::derive_key("commonty projects given project v1", format!("{record}/{project}").as_bytes());
    Namespace { record: record.into(), service: "files".into(), thing: format!("{project}{}", hex::encode(&mark[..16])) }
}

/// The project a namespace is of, if it is one's
pub fn project_of(ns: &Namespace) -> Option<String> {
    let project = ns.thing.get(..32)?;
    (ns.service == "files" && *ns == namespace(&ns.record, project)).then(|| project.to_string())
}

/// What counts of a file handed on in `project`: a guest says only their own,
/// about issues; someone who writes in the team hands on everybody's, to
/// those who have it from nowhere else
pub(super) fn judged(s: &Shared, project: &str, name: &Name, changes: Vec<Change>) -> Vec<Change> {
    let Some((g, f)) = s.projects.get(project).and_then(|g| Some((g, g.files.get(&name.to_string())?))) else { return vec![] };
    let Some(seat) = g.people.get(&f.by).filter(|p| p.at(f.at).1 >= WRITE) else { return vec![] };
    let in_it = |c: &Change| c.key.entity != Entity::Issue || c.key.field != "created" || c.value["project"] == project;
    let counts = |c: &Change| match seat.guest {
        true => c.author == f.by && matches!(c.key.entity, Entity::Issue | Entity::Comment) && in_it(c),
        false => !s.whole,
    };
    let mut out: Vec<Change> = changes.into_iter().filter(counts).collect();
    for c in &mut out {
        c.position = c.position.min(f.at);
    }
    out
}

fn kept(device: &Device, g: &Given) -> Vec<(Name, Part)> {
    let read = |n: &String| {
        let name = Name::parse(n)?;
        let part = read(device, &name).and_then(|b| Part::read(&name, &b)).inspect_err(|e| eprintln!("projects: {e}")).ok()?;
        Some((name, part))
    };
    g.files.keys().filter_map(read).collect()
}

/// What this device has to put in the project's namespace, beside `held`
fn to_hand(s: &Sitting, shared: &Shared, team: &str, project: &str, held: &[(Name, Part)]) -> Vec<Change> {
    let changes = || held.iter().flat_map(|(_, p)| &p.changes);
    let had: HashSet<Stamp> = changes().map(|c| c.stamp).collect();
    let told: HashSet<String> = changes().filter(|c| matches!(c.key.entity, Entity::Issue | Entity::Comment)).map(|c| c.key.id.clone()).collect();
    let copy = s.memory(|o: &mut crate::Open| {
        let t = &o.ws.as_ref()?.teams.iter().find(|e| e.team.id == team)?.team;
        Some(t.copy_of(project, &told))
    });
    let mut new = copy.flatten().unwrap_or_default();
    new.retain(|c| !had.contains(&c.stamp) && (shared.writes() || c.author == shared.me));
    new
}

/// This device's next files: its last one written on, or new ones
fn files_of(team: &str, project: &str, space: &str, peer: u64, held: Vec<(Name, Part)>, new: Vec<Change>) -> Result<Vec<(Name, Vec<u8>)>, String> {
    let size = |c: &[Change]| c.iter().map(SavedLog::size_of).sum::<usize>();
    let last = held.into_iter().filter(|(n, _)| n.peer == peer).max_by_key(|(n, _)| n.n);
    let (mut n, mut part) = last.map_or((0, vec![]), |(n, p)| if size(&p.changes) < FULL { (n.n, p.changes) } else { (n.n + 1, vec![]) });
    let mut out = vec![];
    let mut put = |n: u64, changes: Vec<Change>| -> Result<(), String> {
        let name = Name { team: team.into(), money: false, shared: true, given: Some(project.into()), peer, n };
        let bytes = serde_json::to_vec(&Part { v: 1, team: team.into(), space: space.into(), changes }).map_err(|e| e.to_string())?;
        out.push((name, bytes));
        Ok(())
    };
    let mut held = size(&part);
    for c in new {
        let more = SavedLog::size_of(&c);
        if held + more > MOST && !part.is_empty() {
            put(n, std::mem::take(&mut part))?;
            (n, held) = (n + 1, 0);
        }
        held += more;
        part.push(c);
    }
    put(n, part)?;
    Ok(out)
}

/// One round of a project's namespace: what others put there read, and this
/// device's part put. Whether anything of theirs came
pub(super) fn round(s: &Sitting, record: &str, project: &str, known: &mut Known, first: bool) -> Result<bool, String> {
    let device = s.device();
    let ns = namespace(record, project);
    let team_of = |known: &Known| known.0.iter().find(|(_, s)| s.projects.contains_key(project)).map(|(t, _)| t.clone());
    let had = team_of(known).and_then(|t| Some(known.0.get(&t)?.projects.get(project)?.files.clone())).unwrap_or_default();
    let (mut files, mut new, mut stale) = (BTreeMap::new(), vec![], false);
    if !first {
        (files, new, stale) = device.with_shared(ns.clone(), false, |c| {
            let (mut files, mut new) = (BTreeMap::new(), vec![]);
            for e in c.entries() {
                if e.size > MOST_BYTES as u64 || Name::parse(&e.name).is_none_or(|n| n.given.as_deref() != Some(project)) {
                    continue;
                }
                if let Some(f) = had.get(&e.name).filter(|f| f.size == e.size && f.time == e.time) {
                    files.insert(e.name, f.clone());
                    continue;
                }
                match c.signed(&e.name).and_then(|by| by.ok_or_else(|| "nobody signed it".into())).and_then(|by| Ok((by, c.get(&e.name)?))) {
                    Ok(((by, at), bytes)) => {
                        new.push((e.name.clone(), bytes));
                        files.insert(e.name, Theirs { size: e.size, time: e.time, by: hex::encode(by), at });
                    }
                    Err(why) => eprintln!("projects: {} is not taken: {why}", e.name),
                }
            }
            Ok((files, new, c.needs_reseal()))
        })?;
    }
    // which team it is of: its writers' files say, and all say the same
    let Some(team) = team_of(known).or_else(|| files.keys().find_map(|n| Name::parse(n)).map(|n| n.team)) else { return Ok(false) };
    files.retain(|n, _| Name::parse(n).is_some_and(|n| n.team == team));
    let mut came = !new.is_empty();
    for (name, bytes) in new {
        device.saves(APP).keep_here(&name, &bytes).map_err(|e| e.to_string())?;
    }
    let shared = known.0.entry(team.clone()).or_default();
    if shared.space.is_empty() {
        (shared.space, shared.me) = (record.into(), hex::encode(device.account_key()?));
    }
    shared.projects.entry(project.into()).or_default().files = files;
    came |= people(s, record, project, shared)?;
    let shared = &known.0[&team];
    let given = &shared.projects[project];
    let mine = shared.writes() && (first || given.has_guest()) || !shared.writes() && given.people.get(&shared.me).is_some_and(|p| p.level() >= WRITE);
    if !mine {
        return Ok(came);
    }
    // who has it changed, and its keys with that: until a writer seals it
    // anew, a guest just added cannot open it
    if stale {
        device.with_shared(ns.clone(), true, |c| if c.needs_reseal() { c.reseal().map(|_| ()) } else { Ok(()) })?;
    }
    let held = kept(device, given);
    let new = to_hand(s, shared, &team, project, &held);
    if new.is_empty() {
        return Ok(came);
    }
    let me = format!("{:016x}", device.with_client(|c| c.devices().into_iter().find(|d| d.3).ok_or("this device is not in its storage".into()))?.0);
    let put = files_of(&team, project, record, commonty_projects::store::peer_of(&me, &team), held, new)?;
    let (now, by, at) = (crate::now() as u64, shared.me.clone(), given.len);
    device.with_shared(ns, true, |c| {
        for (name, bytes) in &put {
            c.put(&name.to_string(), bytes, now)?;
        }
        c.commit()
    })?;
    if let Some(g) = known.0.get_mut(&team).and_then(|s| s.projects.get_mut(project)) {
        for (name, bytes) in put {
            device.saves(APP).keep_here(&name.to_string(), &bytes).map_err(|e| e.to_string())?;
            g.files.insert(name.to_string(), Theirs { size: bytes.len() as u64, time: now, by: by.clone(), at });
        }
    }
    Ok(came)
}

// who has the project, when the access record has grown
fn people(s: &Sitting, record: &str, project: &str, shared: &mut Shared) -> Result<bool, String> {
    let device = s.device();
    let (users, account) = (device.users()?, device.account_key()?);
    let key = device.with_client(|c| Ok(c.device_key()))?;
    let id = commonty_accounts::users::hex32(record)?;
    let chain = users.access_read(&id, &account, &Speak(key.as_ref()) as &dyn Speaker)?;
    let len = chain.changes.len() as u64;
    let g = shared.projects.entry(project.into()).or_default();
    if g.len == len {
        return Ok(false);
    }
    let thing = commonty_accounts::users::hex32(&namespace(record, project).thing)?;
    let mut all = fold(&chain, &users, &id, crate::now() as u64, &[(project.to_string(), thing)])?;
    let state = users.state()?;
    g.people = all.remove(project).unwrap_or_default();
    for (k, seat) in &mut g.people {
        seat.name = commonty_accounts::users::hex32(k).ok().and_then(|k| state.username(&k)).unwrap_or_else(|| k[..8].to_string());
    }
    g.len = len;
    shared.len = shared.len.max(len);
    Ok(true)
}

/// The guests of a project and where one is added: `at` for the space's
/// access record, made (with the project's copy in it) when `make` asks
pub fn guests(s: &Sitting, project: &str, make: bool) -> Result<serde_json::Value, String> {
    let device = s.device();
    let team = s.memory(|o: &mut crate::Open| Some(o.ws.as_ref()?.teams.iter().find(|e| e.team.projects().iter().any(|p| p.id == project))?.team.id.clone())).flatten().ok_or("no such project")?;
    let mut known = Known::read(device);
    let shared = known.0.get(&team).ok_or("A guest is added to a project of a team in a family or an organisation")?.clone();
    if make && !shared.projects.contains_key(project) {
        if !shared.writes() {
            return Err("You can read this project but not share it".into());
        }
        known.0.get_mut(&team).ok_or("no such team")?.projects.insert(project.into(), Given::default());
        round(s, &shared.space, project, &mut known, true)?;
        known.keep(device)?;
    }
    let given = known.0.get(&team).and_then(|s| s.projects.get(project));
    let all: Vec<_> = given.into_iter().flat_map(|g| &g.people).filter(|(_, p)| p.guest && p.level() >= WRITE).map(|(k, p)| serde_json::json!({ "key": k, "name": p.name })).collect();
    Ok(serde_json::json!({
        "guests": all, "space": shared.space, "at": given.map(|_| serde_json::json!({ "thing": ["files", namespace(&shared.space, project).thing] })),
        "can": shared.whole && shared.people.get(&shared.me).is_some_and(|s| s.level() > WRITE),
    }))
}
