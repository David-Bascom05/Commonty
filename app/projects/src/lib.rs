//! Projects (docs/design/projects.md) on the device: the person's teams, read
//! from core's saves at the first look of a sitting, held in the device's
//! memory until the lock, and every change back in the saves before the
//! window hears it is done (log.rs, you.rs). A team made in a family's or an
//! organisation's space is shared with the people there (together.rs).
//! An API import fetches from the service named, with the pasted token, here
//! in Rust, never from the window, and forgets the token when it ends
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::saves::Stamp;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_projects::import::{self, Format};
use commonty_projects::local::LocalBlocks;
use commonty_projects::model::{Kind, Rung};
use commonty_projects::numbers::{Block, BLOCK};
use commonty_projects::store::{peer_of, Access, Person};
use commonty_projects::Workspace;
use commonty_storage::VersionId;
use log::{Name, Part, SavedLog};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use together::{Known, Seats, Theirs};
use you::You;
use zeroize::Zeroizing;

mod beside;
mod pictures;
mod projects_here;
mod log;
mod tell;
mod together;
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
#[cfg(all(test, unix))]
mod e2e_beside;
#[cfg(all(test, unix))]
mod e2e_together;
#[cfg(all(test, unix))]
mod e2e_here;
// they stand on the test device, which is unix-only
#[cfg(all(test, unix))]
mod tests;
mod you;

pub use beside::{beside, git_changed, Beside, Repository, RepositoryHolds, Thing};

const APP: &str = "projects";

/// What is held of a sitting: the workspace, and which files it was made of
#[derive(Default)]
struct Open {
    ws: Option<Workspace>,
    read: Files,
    // another device's changes came, not read yet
    stale: bool,
    // they are being read, behind the window
    reading: bool,
    // numbers this device gave that the storage had when a sync ended: said
    // so at the end of the next, when what that one brought is read
    landed: Vec<(String, u64)>,
    // shared teams' files are being carried, and there is more since
    carrying: bool,
    again: bool,
    // what the links lead to, by its title, as last read (beside.rs)
    titles: beside::Titles,
    // the linked repositories' records
    followed: beside::Followed,
    // the people of each shared team
    seats: BTreeMap<String, Arc<Seats>>,
    // the day and the teams' state that what is due was last looked at
    due_seen: Option<(commonty_projects::date::Date, u64)>,
    // a thread waits for the next reminder
    waiting: bool,
    // moves on with every action: what was read beside one is read again
    turn: u64,
}

impl OfSitting for Open {
    const APP: &'static str = APP;
}

impl Open {
    // the workspace, to be changed: what is being read beside it is read again
    fn changing(&mut self) -> Option<&mut Workspace> {
        self.turn += 1;
        self.ws.as_mut()
    }
}

/// Each file of a team's, and what of it was read
type Files = BTreeMap<Name, Read>;

#[derive(Clone, PartialEq, Eq)]
enum Read {
    /// the account's own, its stored versions
    Own(Vec<VersionId>),
    /// another person's, of a shared team
    Theirs(Theirs),
}

/// The account's own teams: it alone is in them, by any of its devices (what
/// is in its storage only its devices wrote)
struct Mine {
    me: Person,
}

impl Access for Mine {
    fn rung(&self, account: &str, _position: u64) -> Rung {
        if account == self.me.account {
            Rung::Owner
        } else {
            Rung::None
        }
    }
    fn kind(&self, _account: &str) -> Kind {
        self.me.kind
    }
    fn people(&self) -> Vec<Person> {
        vec![self.me.clone()]
    }
    fn holds(&self, account: &str, _device: &str) -> bool {
        account == self.me.account
    }
}

/// 16 random bytes as hex: a new issue's, comment's or team's id
fn new_id() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("the system's random numbers");
    hex::encode(b)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn mine(who: &str) -> Arc<Mine> {
    Arc::new(Mine { me: Person { account: who.into(), name: who.into(), kind: Kind::Person } })
}

fn workspace(device: &Device, who: &str, me: &str) -> Workspace {
    let mut w = Workspace::new(who, me, mine(who), Arc::new(LocalBlocks), Box::new(new_id));
    // the device gives itself the block after every one it knows of. Two
    // devices that both number issues before either hears of the other may
    // give one number twice: one of the issues gets a new one when they do
    // (Workspace::settle)
    let to = me.to_string();
    w.give_block = Box::new(move |team, last| {
        Some(Block { team: team.into(), first: last + 1, last: last + BLOCK, device: to.clone(), sig: "local".into() })
    });
    w.block_ahead = false;
    if beside::here() {
        w.library = Arc::new(beside::Titles::default());
        w.git = Arc::new(beside::Records::default());
    }
    let (d, me) = (device.clone(), me.to_string());
    w.new_log = Box::new(move |team, space, money| {
        Box::new(log_of(&d, &me, team, space, money, !money && together::is_space(space)))
    });
    w
}

/// Every file of the teams, sent or not
fn files(device: &Device) -> Result<(String, Files), String> {
    let (me, mut all) = device.with_client(|c| {
        let me = c.devices().into_iter().find(|d| d.3).ok_or("this device is not in its storage")?.0;
        let all: BTreeMap<Name, Vec<VersionId>> = c.list().iter().filter_map(|l| Name::parse(&l.name)).map(|n| (c.heads_of(&n.to_string()).iter().map(|v| v.id).collect(), n)).map(|(v, n)| (n, v)).collect();
        Ok((format!("{me:016x}"), all))
    })?;
    for w in device.saves(APP).waiting() {
        // one left out would be changes missing, and nobody told
        let name = w.name.ok_or("a save of Projects cannot be read")?;
        if let Some(n) = Name::parse(&name) {
            all.entry(n).or_default();
        }
    }
    Ok((me, all.into_iter().map(|(n, v)| (n, Read::Own(v))).collect()))
}

/// The texts of one file, the newest first, and what to write on with when
/// there is only one
fn parts(device: &Device, name: &Name) -> Result<(Vec<Part>, Option<Stamp>), String> {
    let (saves, text) = (device.saves(APP), name.to_string());
    let Some(first) = saves.read(&text)? else { return Ok((vec![], None)) };
    let mut all = vec![Part::read(name, &first.bytes)?];
    for o in &first.others {
        all.push(Part::read(name, &saves.read_other(&text, o.stamp)?)?);
    }
    Ok((all, first.others.is_empty().then_some(first.stamp)))
}

/// Reads what is not read yet, with no memory in hand, and puts it in the
/// sitting's memory: all of it at the first look, then what others wrote
fn read(sitting: &Sitting, who: &str) -> Result<(), String> {
    let device = sitting.device();
    loop {
        let held = |o: &Open| o.ws.iter().flat_map(|w| &w.teams).map(|e| e.team.id.clone()).collect::<BTreeSet<_>>();
        let (turn, known, first, stale, held) = sitting.memory(|o: &mut Open| (o.turn, o.read.clone(), o.ws.is_none(), std::mem::take(&mut o.stale), held(o))).ok_or("locked")?;
        if !first && !stale {
            return Ok(());
        }
        let got = (|| {
            let (me, mut files) = files(device)?;
            let shared = Known::read(device);
            files.extend(shared.theirs().map(|(n, f)| (n, Read::Theirs(f.clone()))));
            // a team in the list and not open yet: every file of it
            let unopened = |n: &Name| n.shared && !held.contains(&n.team) && shared.seats(&n.team).is_some();
            let mut new = vec![];
            for (name, versions) in &files {
                // this device's own are in memory since it read or wrote them
                if first || unopened(name) || (known.get(name) != Some(versions) && name.peer != peer_of(&me, &name.team)) {
                    match versions {
                        Read::Own(_) => new.push((name.clone(), parts(device, name)?)),
                        // what another person wrote hides nothing of anyone else's
                        Read::Theirs(_) => match together::read(device, name).and_then(|b| Part::read(name, &b)) {
                            Ok(p) => new.push((name.clone(), (vec![Part { changes: shared.judged(name, p.changes), ..p }], None))),
                            Err(e) => eprintln!("projects: not taken: {e}"),
                        },
                    }
                }
            }
            Ok((me, files, new, shared))
        })();
        let (me, files, new, shared) = got.inspect_err(|_: &String| {
            let _ = sitting.memory(|o: &mut Open| o.stale = true);
        })?;
        let you = You::read(device.saves(APP));
        let done = sitting
            .memory(|o: &mut Open| {
                if o.turn != turn || o.ws.is_none() != first {
                    o.stale = true;
                    return false;
                }
                let ws = o.ws.get_or_insert_with(|| workspace(device, who, &me));
                for (team, s) in &o.seats {
                    s.put(&shared, team);
                }
                take(device, ws, new, who, &me, &shared, &mut o.seats);
                ws.personal_file = Box::new(you);
                if let Err(e) = ws.merge_personal() {
                    // left as it is, and nothing of it written over
                    eprintln!("projects: your own file: {e}");
                }
                ws.settle_moved(now());
                ws.given(shared.untold().into_iter().map(|u| u.team));
                if first {
                    // what comes from here on is news, whatever is in front
                    ws.to_say(now());
                }
                o.read = files;
                true
            })
            .ok_or("locked")?;
        if done {
            return Ok(());
        }
    }
}

type New = (Name, (Vec<Part>, Option<Stamp>));

/// Files' changes into the teams they are of; a team not held yet is opened
fn take(device: &Device, ws: &mut Workspace, new: Vec<New>, who: &str, me: &str, known: &Known, seats: &mut BTreeMap<String, Arc<Seats>>) {
    let now = now();
    let mut teams: BTreeMap<String, Vec<New>> = BTreeMap::new();
    for r in new {
        teams.entry(r.0.team.clone()).or_default().push(r);
    }
    for (team, files) in teams {
        if ws.holds(&team) {
            for (name, (parts, _)) in files {
                let changes = parts.into_iter().flat_map(|p| p.changes);
                if !name.money {
                    let _ = ws.receive(&team, changes.collect(), now);
                } else if let Some(m) = ws.extras.money.get_mut(&team) {
                    m.receive(changes, now);
                }
            }
            continue;
        }
        let shared = files.iter().any(|f| f.0.shared).then(|| known.seats(&team));
        // a shared team whose people this device has not read yet opens when
        // it has (together::carry)
        if matches!(shared, Some(None)) {
            continue;
        }
        let shared = shared.flatten();
        let space = files.iter().find_map(|f| f.1 .0.first()).map(|p| p.space.clone()).unwrap_or_default();
        let (mut log, mut money) = (log_of(device, me, &team, &space, false, shared.is_some()), log_of(device, me, &team, &space, true, false));
        for (name, (parts, on)) in files {
            for p in parts {
                if name.money { &mut money } else { &mut log }.take(&name, p, on);
            }
        }
        match shared {
            Some((i, space, access)) => {
                ws.open_team_as(&team, &space, &i, access.clone(), Box::new(log), now);
                ws.open_money(&team, Box::new(money), mine(&i), now);
                seats.insert(team, access);
            }
            None => {
                ws.open_team(&team, &space, Box::new(log), now);
                ws.open_money(&team, Box::new(money), mine(who), now);
            }
        }
    }
}

fn log_of(device: &Device, me: &str, team: &str, space: &str, money: bool, shared: bool) -> SavedLog {
    SavedLog::new(device.saves(APP), space, Name { team: team.into(), money, shared, given: None, peer: peer_of(me, team), n: 0 })
}

/// What other devices wrote since the first look, one reading at a time.
/// Whether it was read now
fn catch_up(sitting: &Sitting, who: &str) -> bool {
    let begin = |o: &mut Open| o.ws.is_some() && o.stale && !std::mem::replace(&mut o.reading, true);
    if !sitting.memory(begin).unwrap_or(false) {
        return false;
    }
    let got = read(sitting, who);
    let _ = sitting.memory(|o: &mut Open| o.reading = false);
    // else still to be read: the next action or sync tries again
    let read = got.inspect_err(|e| eprintln!("projects: another device's changes are not read yet: {e}")).is_ok();
    if read {
        // a number another device gave too: one of the issues gets a new one
        if let Some(Err(e)) = sitting.memory(|o: &mut Open| o.changing().map(|ws| ws.settle(now()))).flatten() {
            eprintln!("projects: not saved: {e}");
        }
    }
    read
}

/// The numbers this device gave, said to be in the account's storage once
/// they are: from then on the issues keep them (docs/design/projects.md,
/// Numbers)
fn say_landed(sitting: &Sitting) {
    let sent = sitting.device().saves(APP).waiting().is_empty();
    // a shared team's are in its namespace, not only in the account's storage
    let Ok(uncarried) = together::waiting(sitting.device()) else { return };
    let said = sitting.memory(|o: &mut Open| {
        if o.stale || o.reading {
            return None;
        }
        let before = std::mem::take(&mut o.landed);
        let mut unsaid = o.ws.as_ref()?.numbers_unsaid();
        unsaid.retain(|u| !uncarried.contains(&u.0));
        let (say, wait): (Vec<_>, Vec<_>) = unsaid.into_iter().partition(|u| before.contains(u));
        if sent {
            o.landed = wait;
        }
        (!say.is_empty()).then(|| o.changing().map(|ws| ws.say_sent(&say, now()))).flatten()
    });
    if let Some(Some(Err(e))) = said {
        eprintln!("projects: not saved: {e}");
    }
}

/// The person's workspace of this sitting: read at the first look, and from
/// then on what is held, at once. What a sync named may not be on this device
/// yet, nor its box in reach: it is read behind the window, never waited for
fn with<T>(device: &Device, who: &str, f: impl FnOnce(&mut Workspace) -> T) -> Result<T, String> {
    device.unlocked_here()?;
    let sitting = device.this_sitting().ok_or("locked")?;
    if sitting.memory(|o: &mut Open| o.ws.is_none()).ok_or("locked")? {
        read(&sitting, who)?;
    } else if sitting.memory(|o: &mut Open| o.stale && !o.reading).unwrap_or(false) {
        let who = who.to_string();
        device.behind(APP, move |s| {
            if catch_up(s, &who) {
                s.device().tell_page(APP);
            }
        });
    }
    sitting
        .memory(|o: &mut Open| o.changing().map(f))
        .flatten()
        .ok_or_else(|| "locked".into())
}

fn who(device: &Device) -> Result<String, String> {
    device.unlocked_here()?;
    device.status().username.ok_or_else(|| "sign in first".into())
}

/// One action of the window's
pub fn handle(device: &Device, action: &Value) -> Result<Value, String> {
    match action["do"].as_str() {
        Some("picture") => return pictures::add(device, &who(device)?, action),
        Some("library") if beside::here() => return beside::offer(device, action["text"].as_str().unwrap_or("")),
        Some("gitRepos") if beside::here() => return beside::repositories(device),
        Some("pictureShow") => return pictures::show(device, action),
        Some("guests") => {
            with(device, &who(device)?, |_| ())?;
            let s = device.this_sitting().ok_or("locked")?;
            let got = together::given::guests(&s, action["project"].as_str().unwrap_or(""), action["make"] == true)?;
            // whoever was just added or taken out is known behind the window
            carry(device);
            return Ok(got);
        }
        // (one still open here is in the list as the person sees it)
        Some("aside") => {
            let held = with(device, &who(device)?, |w| w.teams.iter().map(|e| e.team.id.clone()).collect::<BTreeSet<_>>())?;
            let all = together::aside::all(device)?.into_iter().filter(|a| !held.contains(&a.team));
            return Ok(json!({ "teams": all.map(|a| json!({ "id": a.team, "name": a.name, "space": a.space })).collect::<Vec<_>>() }));
        }
        Some("putBack") => {
            let who = who(device)?;
            together::aside::put_back(device, &who, action["team"].as_str().unwrap_or(""))?;
            if let Some(s) = device.this_sitting() {
                let _ = s.memory(|o: &mut Open| o.stale = true);
                catch_up(&s, &who);
            }
            carry(device);
            return Ok(json!({}));
        }
        _ => {}
    }
    let who = who(device)?;
    let action = &*beside::before(device, &who, action)?;
    let space = action["space"].as_str().filter(|s| matches!(action["do"].as_str(), Some("newTeam" | "moveTeam")) && together::is_space(s));
    let Some(space) = space else {
        let done = with(device, &who, |w| {
            let held = w.teams.iter().map(|e| e.team.version).sum::<u64>();
            let done = w.handle(action, now());
            (done, w.teams.iter().any(|e| together::is_space(&e.space)) && w.teams.iter().map(|e| e.team.version).sum::<u64>() != held)
        })?;
        if done.1 {
            carry(device);
        }
        beside::after(device, action);
        if action["do"] == "remind" {
            tell::wait(device);
        }
        return done.0;
    };
    let (me, seats) = together::begin(device, &who, space)?;
    let given = seats.clone();
    let made = with(device, &who, |w| {
        w.in_space = Box::new(move |_| Some((me.clone(), given.clone())));
        let made = w.handle(action, now());
        w.in_space = Box::new(|_| None);
        made
    })??;
    if let Some(team) = made["id"].as_str() {
        if let Some(s) = device.this_sitting() {
            let _ = s.memory(|o: &mut Open| o.seats.insert(team.into(), seats.clone()));
        }
        together::made(device, team, &seats)?;
    }
    carry(device);
    Ok(made)
}

/// Shared teams' files carried and brought, behind the window: one round at
/// a time, and another when something was written meanwhile
fn carry(device: &Device) {
    let Some(s) = device.this_sitting() else { return };
    let begin = |o: &mut Open| {
        o.again = o.carrying;
        !std::mem::replace(&mut o.carrying, true)
    };
    if !s.memory(begin).unwrap_or(false) {
        return;
    }
    let began = device.behind(APP, |s| {
        let more = |o: &mut Open| {
            o.carrying = std::mem::take(&mut o.again);
            o.carrying
        };
        loop {
            carry_now(s);
            if !s.memory(more).unwrap_or(false) {
                return;
            }
        }
    });
    if !began {
        let _ = s.memory(|o: &mut Open| o.carrying = false);
    }
}

fn carry_now(s: &Sitting) {
    // opened first: what comes after the first look is news
    if s.memory(|o: &mut Open| o.ws.is_none()).unwrap_or(false) && Known::read(s.device()).any() {
        if let Err(e) = who(s.device()).and_then(|w| read(s, &w)) {
            eprintln!("projects: not opened before the shared teams: {e}");
        }
    }
    match together::carry(s) {
        Ok(false) => {}
        came => {
            if let Err(e) = &came {
                // what was not carried waits on this device for the next round
                eprintln!("projects: shared teams: {e}");
            }
            let _ = s.memory(|o: &mut Open| o.stale = true);
            if let Ok(who) = who(s.device()) {
                if catch_up(s, &who) {
                    s.device().tell_page(APP);
                    tell::news(s);
                }
            }
        }
    }
    if let Err(e) = who(s.device()).and_then(|w| tell::shared(s, &w)) {
        eprintln!("projects: a team shared with this person is not told of yet: {e}");
    }
}

/// GitHub's or GitLab's issues read with the token the person pasted:
/// each request built by the importer (to its own service only), the token
/// dropped when this returns
pub fn import_api(device: &Device, a: &Value) -> Result<Value, String> {
    device.unlocked_here()?;
    let format = Format::parse(a["format"].as_str().unwrap_or("")).ok_or("not a format this app imports")?;
    let repo = a["repo"].as_str().unwrap_or("").trim().to_string();
    let token = Zeroizing::new(a["token"].as_str().unwrap_or("").trim().to_string());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .user_agent(concat!("commonty-app/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .build()
        .into();
    let found = import::read_pages(format, |page| {
        let r = import::api_request(format, &repo, &token, page)?;
        let mut resp = agent.get(&r.url).header(&r.header.0, &r.header.1).call().map_err(|e| format!("{}: {e}", r.host))?;
        let body = resp.body_mut().with_config().limit(import::MAX_BYTES as u64).read_to_vec().map_err(|e| e.to_string())?;
        serde_json::from_slice(&body).map_err(|_| format!("{} did not answer with issues", r.host))
    })?;
    drop(token);
    let team = a["team"].as_str().unwrap_or("").to_string();
    with(device, &who(device)?, |w| w.import_pages(&team, format, found))?
}

// Projects' part in the device's own work (commonty_app_device::hooks)
struct Hooks;

impl Service for Hooks {
    // nothing is held outside the device's memory
    fn forget(&self, _device: &Device, _ended: u64) {}
    fn kept_files(&self, device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
        projects_here::kept_files(device, id)
    }
    // read before the person looks: the first screen is drawn at once
    fn after_unlock(&self, device: &Device) {
        pictures::kept(device).tidy();
        if let Ok(who) = who(device) {
            if let Err(e) = with(device, &who, |_| ()) {
                eprintln!("projects: not read yet: {e}");
            }
        }
        if let Some(s) = device.this_sitting() {
            tell::news(&s);
        }
        beside::git_changed(device);
    }
    fn after_sync(&self, device: &Device) {
        pictures::kept(device).give_now(device);
        if let Some(s) = device.this_sitting() {
            say_landed(&s);
            tell::news(&s);
        }
        carry(device);
    }
    fn shared_changed(&self, device: &Device, ns: &Namespace) -> Option<Result<(), String>> {
        together::ours(ns).then(|| {
            carry(device);
            Ok(())
        })
    }
    fn synced(&self, device: &Device, services: &BTreeSet<&'static str>) {
        if services.contains("git") {
            beside::git_changed(device);
        }
        if let Some(s) = device.this_sitting().filter(|_| services.contains(APP)) {
            let _ = s.memory(|o: &mut Open| o.stale = true);
            // on the sync's own thread: the page is told when this is done
            if let Ok(who) = who(device) {
                catch_up(&s, &who);
                tell::news(&s);
            }
        }
    }
}

/// Projects told what the device does (app/tauri/src/services.rs)
pub fn register() {
    hooks::register(APP, &Hooks);
}
