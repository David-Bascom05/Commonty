//! Friends on this device (docs/design/people.md): the window's `people`
//! command. The rules are commonty-people's; here are the list in the person's
//! own storage (kept.rs) and what goes between their devices, their boxes and
//! other people's inboxes (post.rs), behind the window.
//!
//! Nobody is listed who is not in the person's own list: a name is looked up
//! whole, in the names log this device holds, and either is somebody's or is not
#[cfg(all(test, unix))]
mod e2e;
mod faces;
pub mod kept;
mod post;
mod servers;

use commonty_accounts_core::log;
use commonty_accounts_worker::allowance::month_of;
use commonty_accounts_worker::service::State as Names;
pub use commonty_app_device::device::now;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::{OfSitting, Sitting};
/// The rules of a name and a picture, for the walk's stand-in
pub use commonty_people::face;
use commonty_people::item::Say;
use commonty_people::link::{Code, Link, LIFE, MOST_OPEN};
use commonty_people::list::{passes, Change, Pair, Record, Settings, State, Who};
use commonty_people::Key;
use kept::{Kept, Out, Read};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

pub const APP: &str = "people";

/// What the window asks
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Ask {
    /// everything the screen shows
    List,
    /// the same for a screen that stays open: read from here, the boxes asked
    /// again only after a while
    ListAgain,
    /// how many asks wait, for the account button; null while Friends does
    /// not work yet, which shows none of it
    Count,
    /// who has exactly this username
    Find {
        name: String,
        /// Only among the names this device has, reading nothing anew: Home's
        /// search, where most words are nobody's name
        #[serde(default)]
        here: bool,
    },
    Ask { person: String },
    Accept { person: String },
    Decline { person: String },
    Withdraw { person: String },
    Remove { person: String },
    Block { person: String },
    Unblock { person: String },
    /// who may ask
    Who { who: Who },
    /// a link for one person, and its QR code
    Link,
    /// a link not answered yet, taken back
    Unlink { address: String },
    /// whose link this is, before anything is done with it
    Look { link: String },
    Open { link: String },
    /// the game servers friends show, and which of this person's own are shown
    Servers,
    /// one of this person's servers shown to their friends, or no longer
    #[serde(rename_all = "camelCase")]
    ShowServer { server: String, game: String, on: bool },
    /// let me join the server a friend shows under this id
    JoinServer { id: String },
    /// the name friends are shown; empty takes it away
    SetName { name: String },
    /// the picture friends are shown, as JPEGs in base64, the best first: the
    /// first that fits is kept. None takes it away
    SetPicture { pictures: Vec<String> },
    /// a friend's link read with this phone's camera, as if pasted
    Scan,
    /// a yes to being in an organisation somebody added this person to, by its
    /// access record's id
    AcceptOrg { org: String },
}

/// This sitting's: the line changes stand in, and what the boxes were given
#[derive(Default)]
pub(crate) struct Held {
    line: Arc<Mutex<()>>,
    pub(crate) faces: Arc<Mutex<()>>,
    pub(crate) post: post::Memory,
    pub(crate) bare: servers::Bare,
}
impl OfSitting for Held {
    const APP: &'static str = APP;
}

/// What this crate adds to the device
pub trait PeopleExt {
    fn people(&self, ask: &Ask) -> Result<Value, String>;
    /// Reads the inbox and sends what waits, behind the caller
    fn people_post(&self);
    /// Whom this person blocked, for what those would put in front of them
    fn people_blocked(&self) -> Result<Vec<[u8; 32]>, String>;
    /// This person says yes to being invited to `thing`, somebody else's game
    /// server: it is among theirs from now on
    fn server_agreed(&self, thing: &str) -> Result<(), String>;
    /// The organisations this person said yes to being in, by their access
    /// records' ids. A yes to one they are in no longer ends here
    fn orgs_agreed(&self) -> Result<BTreeSet<Key>, String>;
    /// This person said yes to the organisation `id`, or left it
    fn org_agreed(&self, id: &str, yes: bool) -> Result<(), String>;
    /// This person's game server `name` is deleted: a new one of that name is
    /// shown to nobody
    fn server_deleted(&self, name: &str) -> Result<(), String>;
    /// Said before `person` is taken off the invite list of this person's
    /// server `name`: they are not let in as a friend again
    fn server_kept_from(&self, name: &str, person: &str) -> Result<(), String>;
}

fn person(s: &str) -> Result<Key, String> {
    commonty_accounts::users::hex32(s).map_err(|_| "Which person?".to_string())
}

// a member with this username, its earlier ones too; never a guest
fn named(st: &Names, name: &str) -> Option<Key> {
    st.member_named(name)
}

pub(crate) fn name_of(st: &Names, k: &Key) -> Option<String> {
    st.names.accounts.iter().find(|a| &a.key == k).map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned())
}

/// What the person's devices keep, read in the line of changes: a file read
/// while it is written over is gone from under the reader
pub(crate) fn reading(sitting: &Sitting) -> Result<Read, String> {
    let line = sitting.memory(|h: &mut Held| h.line.clone()).ok_or("locked")?;
    let _one = line.lock().unwrap_or_else(|e| e.into_inner());
    let r = kept::read(sitting.device())?;
    tell_net(sitting, &r.all);
    Ok(r)
}

// in the line of changes, so that an older list is never told after a newer
fn tell_net(sitting: &Sitting, all: &Kept) {
    if sitting.now() {
        sitting.device().privnet.let_in(kept::let_in(all, now()));
    }
}

/// `change` to what this device keeps, in the line of all such changes: what
/// it gives is saved before it is answered
pub(crate) fn changing<T>(sitting: &Sitting, change: impl FnOnce(&mut Read) -> Result<T, String>) -> Result<T, String> {
    writing(sitting, |r| {
        if r.all.settings.is_none() {
            let new = Settings::new()?;
            (r.mine.settings, r.all.settings) = (Some(new), Some(new));
        }
        change(r)
    })
}

// `changing` for what is no choice about Friends: it begins nothing there
fn writing<T>(sitting: &Sitting, change: impl FnOnce(&mut Read) -> Result<T, String>) -> Result<T, String> {
    let line = sitting.memory(|h: &mut Held| h.line.clone()).ok_or("locked")?;
    let _one = line.lock().unwrap_or_else(|e| e.into_inner());
    let device = sitting.device();
    let mut r = kept::read(device)?;
    let out = change(&mut r)?;
    // a round of a sitting that is over saves nothing into the next one
    if !sitting.now() {
        return Err("locked".into());
    }
    kept::write(device, &mut r.mine, now())?;
    tell_net(sitting, &r.all);
    Ok(out)
}

impl Read {
    pub(crate) fn settings(&self) -> Settings {
        // `changing` made them
        self.all.settings.expect("settings were made")
    }

    pub(crate) fn pair(&self, me: Key, them: Key) -> Pair {
        Pair { me, them, secret: self.settings().secret }
    }

    /// A changed record kept, and what it sends put last in the line of what
    /// this device sends. Refused when the list of passes would not hold it
    pub(crate) fn keep(&mut self, them: &Key, c: Change, link: Option<String>) -> Result<(), String> {
        let k = hex::encode(them);
        self.all.people.insert(k.clone(), c.record.clone());
        passes(self.all.people.values(), &self.settings().secret, now())?;
        self.mine.people.insert(k, c.record);
        if let Some(send) = c.send {
            self.mine.out.push(Out { send, link, stamp: None, text: None, sealed: None, unknown_since: None });
        }
        Ok(())
    }
}

fn card(st: &Names, k: &str, r: &Record) -> Value {
    let name = person(k).ok().and_then(|k| name_of(st, &k));
    json!({ "id": k, "name": name, "at": r.at })
}

// what the screen shows. A name is None for an account the log no longer has
fn shown(device: &Device, me: &Key, all: &Kept, st: &Names, (unsent, used_up, no_key): (usize, bool, bool)) -> Value {
    let t = now();
    let of = |s: State| {
        let mut v: Vec<Value> = all.people.iter().filter(|(_, r)| r.state_at(t) == s).map(|(k, r)| card(st, k, r)).collect();
        v.sort_by_key(|c| c["name"].as_str().unwrap_or_default().to_lowercase());
        v
    };
    let links: Vec<Value> = all.links.iter().filter(|l| l.open(t)).map(|l| json!({ "address": l.address, "until": l.made + LIFE })).collect();
    json!({
        "me": name_of(st, me).or_else(|| device.username().ok()),
        "friends": of(State::Friend),
        "asks": of(State::Wants),
        "asked": of(State::Asked),
        "blocked": of(State::Blocked),
        "links": links,
        "who": all.settings.map(|s| s.who).unwrap_or_default(),
        "unsent": unsent,
        // whether what is unsent waits for a box
        "away": !device.net.stores().iter().any(|(_, r)| !r.is_away()),
        "usedUp": used_up,
        // whether it waits for the newest key of the one it goes to
        "noKey": no_key,
    })
}

impl PeopleExt for Device {
    fn people(&self, ask: &Ask) -> Result<Value, String> {
        if self.bound().is_some_and(|b| b.guest) {
            return Err("Friends are for members. Guests cannot have them yet.".into());
        }
        let me = self.account_key()?;
        let sitting = self.this_sitting().ok_or("locked")?;
        let st = self.users()?.display_state().0;
        let t = now();
        let list = || {
            let r = reading(&sitting)?;
            let month_full = sitting.memory(|h: &mut Held| h.post.used_up) == Some(Some(month_of(t)));
            let no_key = sitting.memory(|h: &mut Held| h.post.no_key) == Some(true);
            let waits = post::waits(&r.mine.out);
            let used_up = month_full && waits.iter().any(|o| is_ask(o) && o.stamp.is_none());
            let mut v = shown(self, &me, &r.all, &st, (waits.len(), used_up, no_key));
            // names and pictures that cannot be read hide no friend
            let faces = faces::faces(&sitting).unwrap_or_else(|e| {
                eprintln!("people: {e}");
                Default::default()
            });
            v["face"] = json!(faces.mine.what);
            for f in v["friends"].as_array_mut().into_iter().flatten() {
                let who = f["id"].as_str().unwrap_or_default().to_string();
                let floor = r.all.people.get(&who).map_or(0, |r| r.floor);
                f["servers"] = json!(servers::shown_by(&r.all, &who));
                f["face"] = json!(faces::of(&faces, &who, floor).cloned().unwrap_or_default());
            }
            Ok(v)
        };
        // a choice about one person, by `rule`
        let choose = |them: Key, link: Option<String>, rule: &dyn Fn(&Record, Pair) -> Result<Change, String>| {
            changing(&sitting, |r| {
                let c = rule(&r.all.of(&them), r.pair(me, them))?;
                r.keep(&them, c, link)?;
                if r.all.of(&them).state_at(t) == State::Blocked {
                    r.all.end_yes(&them, t);
                    let who = hex::encode(them);
                    r.mine.agreed.insert(who.clone(), r.all.agreed[&who]);
                }
                Ok(())
            })?;
            // whoever is no friend any more leaves the servers at once
            servers::settle(&sitting, &me);
            self.people_post();
            list()
        };
        match ask {
            Ask::Servers => {
                self.people_look();
                servers::shown(&sitting, &me, &st)
            }
            Ask::ShowServer { server, game, on } => {
                servers::show(&sitting, &me, server, game, *on)?;
                self.people_post();
                servers::shown(&sitting, &me, &st)
            }
            Ask::JoinServer { id } => {
                servers::join(&sitting, &me, id)?;
                self.people_post();
                servers::shown(&sitting, &me, &st)
            }
            Ask::SetName { name } => {
                let name = face::name(name)?;
                faces::set(&sitting, |f| f.name = name)?;
                self.people_post();
                list()
            }
            Ask::SetPicture { pictures } => {
                let picture = if pictures.is_empty() { String::new() } else { face::picture(pictures)? };
                faces::set(&sitting, |f| f.picture = picture)?;
                self.people_post();
                list()
            }
            Ask::Scan => scan(),
            Ask::AcceptOrg { org } => self.org_agreed(org, true).map(|()| Value::Null),
            Ask::List => {
                self.people_post();
                list()
            }
            Ask::ListAgain => {
                self.people_look();
                list()
            }
            Ask::Count => {
                let r = reading(&sitting)?;
                if r.all.settings.is_none() && !post::live(self) {
                    self.people_post();
                    return Ok(json!({ "count": null }));
                }
                Ok(json!({ "count": r.all.people.values().filter(|r| r.state_at(t) == State::Wants).count() }))
            }
            Ask::Find { name, here } => {
                let name = name.trim().trim_start_matches('@').to_lowercase();
                if name.is_empty() {
                    return Err("Type a username.".into());
                }
                // one who signed up since the log was last read
                let (st, k) = match named(&st, &name) {
                    Some(k) => (st.clone(), Some(k)),
                    None if *here => (st.clone(), None),
                    None => {
                        let fresh = self.fresh_state()?;
                        let k = named(&fresh, &name);
                        (fresh, k)
                    }
                };
                let k = k.ok_or("Nobody has that username. Check the spelling.")?;
                let r = reading(&sitting)?.all.of(&k);
                Ok(json!({ "id": hex::encode(k), "name": name_of(&st, &k), "state": r.state_at(t), "me": k == me }))
            }
            Ask::Ask { person: p } => {
                let them = person(p)?;
                if !log::is_member(&st.names, &them) && !log::is_member(&self.fresh_state()?.names, &them) {
                    return Err("That person has no account here.".into());
                }
                choose(them, None, &|r, pair| r.ask(pair, t))
            }
            Ask::Accept { person: p } => choose(person(p)?, None, &|r, pair| r.accept(pair, t)),
            Ask::Decline { person: p } => choose(person(p)?, None, &|r, _| r.decline(t)),
            Ask::Withdraw { person: p } => choose(person(p)?, None, &|r, pair| r.withdraw(pair, t)),
            Ask::Remove { person: p } => choose(person(p)?, None, &|r, pair| r.remove(pair, t)),
            Ask::Block { person: p } => choose(person(p)?, None, &|r, pair| r.block(pair, t)),
            Ask::Unblock { person: p } => choose(person(p)?, None, &|r, _| r.unblock(t)),
            Ask::Who { who } => {
                changing(&sitting, |r| {
                    let s = r.settings();
                    r.mine.settings = Some(Settings { who: *who, at: t.max(s.at + 1), ..s });
                    Ok(())
                })?;
                list()
            }
            Ask::Link => {
                let l = changing(&sitting, |r| {
                    if r.settings().who == Who::Nobody {
                        return Err("You let nobody ask to be your friend. Change that first.".into());
                    }
                    if r.all.links.iter().filter(|l| l.open(t)).count() >= MOST_OPEN {
                        return Err("Too many links are open. Take one back first.".into());
                    }
                    let l = Link::new(me, t)?;
                    r.mine.link(l.clone());
                    Ok(l)
                })?;
                self.people_post();
                let mut v = list()?;
                v["made"] = json!({ "address": l.address, "until": l.made + LIFE, "qr": commonty_app_device::signin::qr(&l.address) });
                Ok(v)
            }
            Ask::Unlink { address } => {
                changing(&sitting, |r| {
                    let l = r.all.links.iter().find(|l| &l.address == address).ok_or("That link is gone already.")?;
                    r.mine.link(Link { closed: true, ..l.clone() });
                    Ok(())
                })?;
                self.people_post();
                list()
            }
            Ask::Look { link } => {
                let (_, maker, name) = self.maker(link, &st)?;
                let r = reading(&sitting)?.all.of(&maker);
                Ok(json!({ "id": hex::encode(maker), "name": name, "state": r.state_at(t), "me": maker == me }))
            }
            Ask::Open { link } => {
                let (code, maker, _) = self.maker(link, &st)?;
                choose(maker, Some(code.address()), &|r, pair| r.open_link(pair, &code, t))
            }
        }
    }

    fn people_post(&self) {
        self.behind(APP, post::run);
    }

    fn people_blocked(&self) -> Result<Vec<[u8; 32]>, String> {
        let all = reading(&self.this_sitting().ok_or("locked")?)?.all;
        Ok(all.people.iter().filter(|(_, r)| r.state == State::Blocked).filter_map(|(who, _)| person(who).ok()).collect())
    }

    fn server_agreed(&self, thing: &str) -> Result<(), String> {
        let owner = commonty_accounts_guests::thing_owner(thing).ok_or("That is no game server.")?;
        writing(&self.this_sitting().ok_or("locked")?, |r| {
            r.all.agree(&owner, thing, now());
            r.mine.agreed.insert(thing.into(), r.all.agreed[thing]);
            Ok(())
        })
    }

    fn orgs_agreed(&self) -> Result<BTreeSet<Key>, String> {
        let sitting = self.this_sitting().ok_or("locked")?;
        let mut yes = reading(&sitting)?.all.orgs();
        let me = self.account_key()?;
        // out of it by the records: added again, they are asked again
        let facts = if yes.is_empty() { None } else { self.privnet.held().map(|k| k.facts(now())) };
        for o in facts.iter().flat_map(|f| &f.orgs).filter(|o| !commonty_accounts_core::access::belongs(&o.access, &me)) {
            if yes.remove(&o.record) {
                self.org_agreed(&hex::encode(o.record), false)?;
            }
        }
        Ok(yes)
    }

    fn org_agreed(&self, id: &str, yes: bool) -> Result<(), String> {
        let id = commonty_accounts::users::hex32(id).map_err(|_| "Which organisation?")?;
        writing(&self.this_sitting().ok_or("locked")?, |r| {
            let (k, at) = r.all.org(&id, yes, now());
            r.all.agreed.insert(k.clone(), at);
            r.mine.agreed.insert(k, at);
            Ok(())
        })
    }

    fn server_deleted(&self, name: &str) -> Result<(), String> {
        let sitting = self.this_sitting().ok_or("locked")?;
        servers::deleted(&sitting, &self.account_key()?, name)?;
        // the server is gone whatever becomes of this note
        if let Err(e) = self.invites_end(name) {
            eprintln!("people: a deleted server's invite list has no end noted: {e}");
        }
        self.people_post();
        Ok(())
    }

    fn server_kept_from(&self, name: &str, person: &str) -> Result<(), String> {
        servers::kept_from(&self.this_sitting().ok_or("locked")?, name, person)?;
        self.people_post();
        Ok(())
    }
}

fn scan() -> Result<Value, String> {
    #[cfg(target_os = "android")]
    {
        let link = commonty_app_device::android::scan("Point the camera at your friend's code")?;
        Code::parse(&link).ok_or("That is not a friend's code.")?;
        Ok(json!({ "link": link }))
    }
    #[cfg(not(target_os = "android"))]
    {
        Err("no camera to read the code with here".into())
    }
}

trait Looks {
    fn people_look(&self);
}
impl Looks for Device {
    // for a screen that shows what friends sent, at every read of it
    fn people_look(&self) {
        let every = post::look_every(self.feed.following().is_some());
        if self.this_sitting().is_some_and(|s| post::look_due(&s, every)) {
            self.people_post();
        }
    }
}

trait Maker {
    fn maker(&self, link: &str, st: &Names) -> Result<(Code, Key, String), String>;
}

impl Maker for Device {
    // a link, and the member it says made it
    fn maker(&self, link: &str, st: &Names) -> Result<(Code, Key, String), String> {
        let code = Code::parse(link).ok_or("That is not a friend link. Paste the whole link.")?;
        let find = |st: &Names| name_of(st, &code.maker).filter(|_| log::is_member(&st.names, &code.maker));
        let name = match find(st) {
            Some(n) => n,
            None => find(&self.fresh_state()?).ok_or("Whoever made this link has no account here.")?,
        };
        Ok((code.clone(), code.maker, name))
    }
}

/// Whether what this change says was heard before it is sent: an ask nobody
/// has yet is told apart from one that waits for an answer
pub(crate) fn is_ask(o: &Out) -> bool {
    matches!(o.send.item.say, Say::Ask(_))
}

struct People;

fn friends(device: &Device) -> Result<Vec<Key>, String> {
    let all = reading(&device.this_sitting().ok_or("locked")?)?.all;
    Ok(all.people.iter().filter(|(_, r)| r.state_at(now()) == State::Friend).filter_map(|(k, _)| person(k).ok()).collect())
}

// put last in the line of what this device sends; the same again, while it
// still waits there, is not sent twice
fn write_friend(device: &Device, to: &Key, text: &str) -> Result<(), String> {
    let (sitting, me) = (device.this_sitting().ok_or("locked")?, device.account_key()?);
    let say = Say::Contact(*blake3::hash(text.as_bytes()).as_bytes());
    changing(&sitting, |r| {
        if r.mine.out.iter().any(|o| o.send.item.to == *to && o.send.item.say == say) {
            return Ok(());
        }
        let record = r.all.of(to);
        let send = record.tell(r.pair(me, *to), say, now().max(record.floor + 1)).ok_or("That person is no friend yet.")?;
        r.mine.out.push(Out { send, link: None, stamp: None, text: Some(text.into()), sealed: None, unknown_since: None });
        Ok(())
    })?;
    device.people_post();
    Ok(())
}

impl Service for People {
    // all it holds is in the device's memory (sitting.rs)
    fn forget(&self, _: &Device, _: u64) {}
    fn after_sync(&self, device: &Device) {
        if !device.bound().is_some_and(|b| b.guest) {
            device.people_post();
        }
    }
    // a box said that something came: what another person left is no file of
    // this one's, so only a look at the inbox finds it
    fn records_changed(&self, device: &Device) {
        self.after_sync(device);
    }
    fn friends(&self, device: &Device) -> Option<Result<Vec<Key>, String>> {
        Some(friends(device))
    }
    fn write_friend(&self, device: &Device, to: &Key, text: &str) -> Option<Result<(), String>> {
        Some(write_friend(device, to, text))
    }
}

/// Friends, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register(APP, &People);
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::PeopleExt;
}
