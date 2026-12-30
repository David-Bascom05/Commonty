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
    #[serde(default)]
    pub pictures: BTreeSet<String>,
    // a guest's: given to them since the last round, and not told of yet
    #[serde(default)]
    pub untold: bool,
}

pub(super) const WRITE: u8 = 3;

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
    /// The files counted as handed on: a writer's of the team, or one's own.
    /// A guest can put a file there under any name, and stands for nobody
    fn handed<'a>(&'a self, me: &'a str) -> impl Iterator<Item = &'a String> + 'a {
        let of = move |t: &Theirs| t.by == me || self.people.get(&t.by).is_some_and(|p| !p.guest && p.at(t.at).1 >= WRITE);
        self.files.iter().filter(move |f| of(f.1)).map(|f| f.0)
    }

    /// Who gave it: whoever of the team put the first of it there
    pub(super) fn giver(&self) -> Option<&Seat> {
        let theirs = self.files.values().filter_map(|f| Some((f.at, self.people.get(&f.by).filter(|p| !p.guest)?)));
        theirs.min_by_key(|t| t.0).map(|t| t.1)
    }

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
pub(super) fn namespace(record: &str, project: &str) -> Namespace {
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

fn kept(device: &Device, g: &Given, me: &str) -> Vec<(Name, Part)> {
    let read = |n: &String| {
        let name = Name::parse(n)?;
        let part = read(device, &name).and_then(|b| Part::read(&name, &b)).inspect_err(|e| eprintln!("projects: {e}")).ok()?;
        Some((name, part))
    };
    g.handed(me).filter_map(read).collect()
}

/// What this device has to put in the project's namespace, beside `held`
fn to_hand(s: &Sitting, shared: &Shared, team: &str, project: &str, held: &[(Name, Part)]) -> Vec<Change> {
    let changes = || held.iter().flat_map(|(_, p)| &p.changes);
    let had: HashSet<Stamp> = changes().map(|c| c.stamp).collect();
    let told: HashSet<String> = changes().filter(|c| matches!(c.key.entity, Entity::Issue | Entity::Comment | Entity::Update)).map(|c| c.key.id.clone()).collect();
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
/// device's part put. Whether anything of theirs came. `first`: made now;
/// `news`: what is found new is told of
pub(super) fn round(s: &Sitting, record: &str, project: &str, known: &mut Known, first: bool, news: bool) -> Result<bool, String> {
    let device = s.device();
    let ns = namespace(record, project);
    let team_of = |known: &Known| known.0.iter().find(|(_, s)| s.projects.contains_key(project)).map(|(t, _)| t.clone());
    let had = team_of(known).and_then(|t| Some(known.0.get(&t)?.projects.get(project)?.files.clone())).unwrap_or_default();
    let (mut files, mut new, mut stale, mut shown) = (BTreeMap::new(), vec![], false, BTreeSet::new());
    if !first {
        (files, new, stale, shown) = device.with_shared(ns.clone(), false, |c| {
            let (mut files, mut new, mut shown) = (BTreeMap::new(), vec![], BTreeSet::new());
            for e in c.entries() {
                if crate::pictures::is_one(&e.name) {
                    shown.insert(e.name);
                    continue;
                }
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
            Ok((files, new, c.needs_reseal(), shown))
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
    let whole = shared.whole;
    let g = shared.projects.entry(project.into()).or_default();
    g.untold |= news && !whole && g.people.is_empty();
    (g.files, g.pictures) = (files, shown);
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
    let (me, mut there, len) = (shared.me.clone(), given.pictures.clone(), given.len);
    super::pictures::give(device, &ns, super::pictures::shown(s, &team, &me, Some(project)), &mut there);
    if let Some(g) = known.0.get_mut(&team).and_then(|s| s.projects.get_mut(project)) {
        g.pictures = there;
    }
    let shared = &known.0[&team];
    let held = kept(device, &shared.projects[project], &shared.me);
    let new = to_hand(s, shared, &team, project, &held);
    if new.is_empty() {
        return Ok(came);
    }
    let me = format!("{:016x}", device.with_client(|c| c.devices().into_iter().find(|d| d.3).ok_or("this device is not in its storage".into()))?.0);
    let put = files_of(&team, project, record, commonty_projects::store::peer_of(&me, &team), held, new)?;
    let (now, by, at) = (crate::now() as u64, shared.me.clone(), len);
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
    let began = Known::read(device);
    let mut known = began.clone();
    let shared = known.0.get(&team).ok_or("A guest is added to a project of a team in a family or an organisation")?.clone();
    if make && !shared.projects.contains_key(project) {
        if !shared.writes() {
            return Err("You can read this project but not share it".into());
        }
        known.0.get_mut(&team).ok_or("no such team")?.projects.insert(project.into(), Given::default());
        round(s, &shared.space, project, &mut known, true, false)?;
        known.clone().keep_since(device, &began)?;
    }
    let given = known.0.get(&team).and_then(|s| s.projects.get(project));
    let all: Vec<_> = given.into_iter().flat_map(|g| &g.people).filter(|(_, p)| p.guest && p.level() >= WRITE).map(|(k, p)| serde_json::json!({ "key": k, "name": p.name })).collect();
    Ok(serde_json::json!({
        "guests": all, "space": shared.space, "at": given.map(|_| serde_json::json!({ "thing": ["files", namespace(&shared.space, project).thing] })),
        "can": shared.whole && shared.people.get(&shared.me).is_some_and(|s| s.level() > WRITE),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_projects::store::Key as Field;
    use serde_json::json;

    const PROJECT: &str = "0123456789abcdef0123456789abcdef";

    fn name(peer: u64) -> Name {
        Name { team: PROJECT.into(), money: false, shared: true, given: Some(PROJECT.into()), peer, n: 0 }
    }

    // ann writes in the team, gus is a guest of the project, max a guest too
    fn shared(me: &str, whole: bool) -> Shared {
        let seat = |guest| Seat { name: String::new(), guest, rungs: vec![(1, 3)] };
        let file = |by: &str| Theirs { size: 1, time: 1, by: by.into(), at: 4 };
        let g = Given {
            len: 4,
            people: [("ann", false), ("gus", true), ("max", true)].map(|(k, g)| (k.to_string(), seat(g))).into(),
            files: [(name(1), "ann"), (name(2), "gus")].map(|(n, by)| (n.to_string(), file(by))).into(),
            ..Default::default()
        };
        let people = if whole { BTreeMap::from([("ann".to_string(), seat(false))]) } else { BTreeMap::new() };
        Shared { me: me.into(), whole, people, projects: BTreeMap::from([(PROJECT.to_string(), g)]), ..Default::default() }
    }

    fn change(author: &str, entity: Entity, field: &str, value: serde_json::Value) -> Change {
        serde_json::from_value(json!({ "stamp": { "lamport": 1, "peer": 9, "seq": 1 }, "key": Field::new(entity, "x", field), "value": value, "author": author, "device": "d", "position": 99, "at": 5 })).unwrap()
    }

    #[test]
    fn a_projects_files_have_names_of_their_own() {
        let n = name(7).to_string();
        assert_eq!(n, format!(".commonty/projects/{PROJECT}/g/{PROJECT}/0000000000000007/0"));
        assert_eq!(Name::parse(&n), Some(name(7)));
        assert_eq!(Name::parse(&n.replace("/g/", "/h/")), None);
        let ns = namespace(&"ab".repeat(32), PROJECT);
        assert_eq!((project_of(&ns), team_of(&ns)), (Some(PROJECT.to_string()), None));
        assert_eq!(project_of(&Namespace { record: "cd".repeat(32), ..ns }), None);
    }

    #[test]
    fn a_guest_says_only_their_own_and_only_of_issues_made_here() {
        let mine = json!({ "nonce": "n", "project": PROJECT });
        let said = || vec![
            change("gus", Entity::Issue, "created", mine.clone()),
            change("gus", Entity::Comment, "created", json!({ "issue": "x", "text": "hm" })),
            change("gus", Entity::Issue, "created", json!({ "nonce": "n", "project": "another" })),
            change("gus", Entity::Update, "update", json!({ "project": PROJECT, "text": "no" })),
            change("gus", Entity::Label, "name", json!("mine")),
            change("ann", Entity::Issue, "title", json!("not hers")),
        ];
        let team = judged(&shared("ann", true), PROJECT, &name(2), said());
        assert_eq!(team.iter().map(|c| (c.author.as_str(), c.position)).collect::<Vec<_>>(), [("gus", 4), ("gus", 4)]);
        // the team takes a member's from the team, and a guest from here
        assert!(judged(&shared("ann", true), PROJECT, &name(1), said()).is_empty());
        assert_eq!(judged(&shared("max", false), PROJECT, &name(1), said()).len(), 6);
        assert_eq!(judged(&shared("max", false), PROJECT, &name(2), said()).len(), 2);
    }

    #[test]
    fn a_guests_file_never_stands_for_a_members() {
        let s = shared("ann", true);
        // gus put a file under the name of ann's device
        let mut g = s.projects[PROJECT].clone();
        g.files.insert(name(1).to_string(), Theirs { size: 1, time: 2, by: "gus".into(), at: 4 });
        assert_eq!(g.handed("ann").count(), 0);
        assert_eq!(g.handed("gus").count(), 2);
        assert_eq!(s.projects[PROJECT].handed("ann").collect::<Vec<_>>(), [&name(1).to_string()]);
    }

    #[test]
    fn a_guest_comments_whatever_their_grant_says_and_a_member_keeps_the_teams_rung() {
        let all = shared("ann", true).everyone();
        assert_eq!((all["ann"].level(), all["gus"].level()), (3, 2));
        assert!(shared("ann", true).writes() && !shared("gus", false).writes());
    }
}
