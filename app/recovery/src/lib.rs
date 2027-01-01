//! Recovery contacts on this device (docs/design/recovery-contacts.md): the
//! window's `recovery` command, and what goes on behind it after a sync. What
//! may go in is decided in core (commonty_accounts_contacts::decide); the
//! steps are the users log's; here is who was chosen (choices.rs), the spaces
//! kept (mine.rs), and being somebody else's contact (theirs.rs).
//!
//! Nothing of it shows, and nothing is made, while the users Worker takes no
//! recovery contacts (`CONTACTS`) and nobody was named before.
mod choices;
#[cfg(all(test, unix))]
mod e2e;
mod mine;
mod theirs;

use base64::engine::{general_purpose::STANDARD, Engine};
use choices::Said;
use commonty_accounts_contacts::facts::Facts;
use commonty_accounts_contacts::keep::Now;
use commonty_accounts_worker::recovery_contacts::{Named, Phase, WAITS};
use commonty_accounts_worker::service::State;
use commonty_app_core::apps::BUILT;
use commonty_app_device::device::{now, Device};
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::sitting::{OfSitting, Sitting};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use theirs::Opened;
use zeroize::Zeroizing;

pub const APP: &str = "recovery";
type Key = [u8; 32];

/// The log is asked for anew, without a reason, after this long
const AFRESH: u64 = 10 * 60;
/// The largest picture given to the window
const MOST_SHOWN: u64 = 48 << 20;
/// The most things in one answer
const MOST_AT_ONCE: usize = 200;

/// What the window asks
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Ask {
    /// everything the page shows
    List,
    /// whether there is anything to show at all
    Shows,
    /// a friend chosen, and the wait in days; the unlock again
    Name {
        person: String,
        days: u16,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    /// no contact any more
    End,
    /// the account's one switch
    Switch { on: bool },
    App { app: String, on: bool },
    /// "No" to an ask, or what is open closed
    No,
    /// opened at once; the unlock again
    Open {
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    /// this account is the contact of `person`, and asks
    AskThem { person: String },
    /// what there is of one app of theirs, `count` from `from` on
    Look { person: String, app: String, #[serde(default)] from: usize, #[serde(default)] count: usize },
    /// one thing of it: what there is to read, and its picture
    Thing { person: String, app: String, thing: String },
    /// copies of these kept among this account's own files
    Save { person: String, app: String, things: Vec<String> },
}

/// What one app writes the other's: an invitation
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Letter {
    /// whose contact, in hex: who sent it
    pub contact_of: String,
    pub secret: String,
    pub salt: String,
}

/// What this sitting knows
#[derive(Default)]
pub(crate) struct Known {
    line: Arc<Mutex<()>>,
    // whether the fleet takes recovery contacts
    open: Option<bool>,
    // when the log was last asked for
    asked: u64,
    // apps whose space is as the person wants it, as far as this device knows
    kept: BTreeMap<&'static str, Option<Now>>,
    settled: BTreeMap<&'static str, bool>,
    // counts what was changed, so that what changes while a space is being
    // kept is looked at again after it
    changes: u64,
    invited: Option<u64>,
    opened: BTreeMap<(Key, &'static str), Arc<Opened>>,
}
impl OfSitting for Known {
    const APP: &'static str = APP;
}

impl Known {
    fn due(&self, app: &str) -> bool {
        self.settled.get(app) != Some(&true)
    }
    // `changes`: as it was before the app was asked. Whether that still holds
    fn found(&mut self, app: &'static str, now: Option<Now>, changes: u64) -> bool {
        // one that waits, or some of whose boxes lack it, is looked at again
        let same = self.changes == changes;
        self.settled.insert(app, same && matches!(now, None | Some(Now::Kept { .. } | Now::Left { .. })));
        self.kept.insert(app, now);
        same
    }
    fn all_due(&mut self) {
        self.changes += 1;
        self.settled.clear();
    }
    fn forget(&mut self) {
        self.settled.clear();
        self.kept.clear();
    }
}

fn unhex(s: &str) -> Result<Key, String> {
    commonty_accounts::users::hex32(s)
}

/// The apps with things of a person's, in the order the page shows them
pub(crate) fn apps() -> impl Iterator<Item = &'static str> {
    BUILT.iter().copied().filter(|a| !matches!(*a, "translate" | "computers"))
}

fn app(name: &str) -> Result<&'static str, String> {
    apps().find(|a| *a == name).ok_or_else(|| format!("no app {name:?}"))
}

// another device's step between the reading and the sending
pub(crate) fn raced(mut send: impl FnMut() -> Result<(), String>) -> Result<(), String> {
    let mut tries = 0;
    loop {
        match send() {
            Err(e) if tries < 3 && (e.contains("Replayed") || e.contains("Revision")) => tries += 1,
            r => return r,
        }
    }
}

fn name_of(st: &State, k: &Key) -> Option<String> {
    st.names.accounts.iter().find(|a| a.key == *k).map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned())
}

/// What this crate adds to the device
pub trait RecoveryExt {
    fn recovery(&self, ask: &Ask) -> Result<Value, String>;
    /// Everything behind the window done once, on the thread that asks
    fn recovery_turn(&self) -> Result<(), String>;
    /// A program's request (cli.md): it reads, and saves copies of what
    /// somebody let this account open; nothing of an account's own changes
    fn recovery_agent(&self, req: commonty_agent::proto::Request) -> Result<Value, String>;
}

// whether there is anything to show: the fleet takes recovery contacts, or
// somebody was named before it stopped taking them
fn shows(s: &Sitting, st: &State, me: &Key) -> bool {
    let known = s.memory(|k: &mut Known| k.open).flatten();
    known == Some(true) || st.contact(me).named.is_some() || theirs::any(s).unwrap_or(false)
}

fn phase(n: &Named) -> Value {
    let (state, since, until) = match n.phase {
        Phase::Asked { since, .. } => ("asks", since, n.due()),
        Phase::Opened { since, .. } => ("open", since, None),
        Phase::Idle { .. } if n.accepted.is_none() => ("invited", n.since, None),
        Phase::Idle { .. } if now() < n.counts_from() => ("named", n.since, Some(n.counts_from())),
        Phase::Idle { not_before } if now() < not_before => ("refused", n.since, Some(not_before)),
        Phase::Idle { .. } => ("ready", n.since, None),
    };
    json!({ "state": state, "since": since, "until": until, "days": n.days })
}

// one app's line: whether its switch is on, can be turned on, was ever chosen
// about, and how far its space is
fn app_line(s: &Sitting, c: &choices::Choices, app: &'static str) -> Value {
    let can = hooks::contact_app(s.device(), app).is_some_and(|a| a.answers());
    let found = s.memory(|k: &mut Known| k.kept.get(app).cloned()).flatten().flatten();
    let on = c.app(app);
    let (state, count) = match found {
        Some(Now::Kept { inside }) => ("kept", inside),
        Some(Now::Done { inside, .. }) => ("done", inside),
        Some(Now::Left { inside, .. }) => ("left", inside),
        Some(Now::Waiting(why)) => {
            eprintln!("recovery: {app} waits: {why}");
            ("waiting", 0)
        }
        None => ("", 0),
    };
    json!({ "app": app, "on": on.unwrap_or(false), "chosen": on.is_some(), "can": can, "state": state, "inside": count })
}

fn page(s: &Sitting) -> Result<Value, String> {
    let d = s.device();
    let me = d.account_key()?;
    let st = d.users()?.display_state().0;
    let c = choices::read(s)?;
    let named = st.contact(&me).named;
    let contact = match &named {
        None => Value::Null,
        Some(n) => {
            let who = mine::contact(s, n)?;
            let mut v = phase(n);
            v["id"] = json!(who.map(hex::encode));
            v["name"] = json!(who.and_then(|k| name_of(&st, &k)));
            v
        }
    };
    let ways: Vec<Key> = commonty_accounts_core::signin::find(&st.signin, &me).map(|i| st.signin.accounts[i].ways.iter().map(|w| w.key).collect()).unwrap_or_default();
    let theirs: Vec<Value> = theirs::all(s, &st)?
        .iter()
        .map(|(k, n)| {
            let mut v = phase(n);
            (v["id"], v["name"]) = (json!(hex::encode(k)), json!(name_of(&st, k)));
            v
        })
        .collect();
    let friends: Vec<Value> = hooks::friends(d).unwrap_or_default().iter().filter_map(|k| Some(json!({ "id": hex::encode(k), "name": name_of(&st, k)? }))).collect();
    Ok(json!({
        "shows": shows(s, &st, &me),
        "me": name_of(&st, &me),
        "contact": contact,
        "on": c.on(),
        "waits": WAITS,
        "apps": apps().map(|a| app_line(s, &c, a)).collect::<Vec<_>>(),
        // a device whose app can hide a thing without closing it here
        "oldApp": named.is_some() && mine::old_apps(s, &ways)?,
        "boxes": d.with_client(|c| Ok(c.cat.boxes.len()))?,
        "friends": friends,
        "theirs": theirs,
    }))
}

impl RecoveryExt for Device {
    fn recovery(&self, ask: &Ask) -> Result<Value, String> {
        if self.bound().is_some_and(|b| b.guest) {
            return Err("Recovery contacts are for members.".into());
        }
        let s = self.this_sitting().ok_or("locked")?;
        let person = mine::person;
        match ask {
            Ask::List => {
                self.behind(APP, |s| look(s, false));
                return page(&s);
            }
            Ask::Shows => {
                let me = self.account_key()?;
                return Ok(json!({ "shows": shows(&s, &self.users()?.display_state().0, &me) }));
            }
            Ask::Name { person: p, days, pin } => {
                if !WAITS.contains(days) {
                    return Err("The wait is 14, 30, 60 or 90 days.".into());
                }
                self.ask_again(pin)?;
                mine::name(&s, &person(p)?, *days)?;
            }
            Ask::End => mine::stop(&s, true)?,
            Ask::No => mine::stop(&s, false)?,
            Ask::Open { pin } => {
                self.ask_again(pin)?;
                mine::open(&s)?;
            }
            Ask::Switch { on } => choices::change(&s, |c| {
                let at = now().max(c.account.map_or(0, |a| a.at + 1));
                c.account = Some(Said { on: *on, at });
            })?,
            Ask::App { app: a, on } => {
                let a = app(a)?;
                if *on && !hooks::contact_app(self, a).is_some_and(|x| x.answers()) {
                    return Err("Not yet: this app can't say what you keep back.".into());
                }
                choices::change(&s, |c| {
                    let at = now().max(c.app_at(a) + 1);
                    c.apps.insert(a.into(), Said { on: *on, at });
                })?;
            }
            Ask::AskThem { person: p } => theirs::ask(&s, &person(p)?)?,
            Ask::Look { person: p, app: a, from, count } => {
                let Some(o) = theirs::opened(&s, &person(p)?, app(a)?)? else { return Ok(json!({ "all": 0, "things": [] })) };
                let of = |e: &commonty_accounts_contacts::space::Entry| {
                    let f = Facts::read(&e.facts);
                    json!({ "id": e.name, "title": f.title, "at": f.at, "kind": f.kind, "size": f.size, "file": !e.files.is_empty() })
                };
                let most = if *count == 0 { MOST_AT_ONCE } else { (*count).min(MOST_AT_ONCE) };
                return Ok(json!({ "all": o.entries.len(), "things": o.entries.iter().skip(*from).take(most).map(of).collect::<Vec<_>>() }));
            }
            Ask::Thing { person: p, app: a, thing } => {
                let (p, a) = (person(p)?, app(a)?);
                let o = theirs::opened(&s, &p, a)?.ok_or("That is no longer there.")?;
                let e = o.find(thing)?;
                let facts = Facts::read(&e.facts);
                let picture = match Opened::shown(e).filter(|_| facts.kind.starts_with("image/")) {
                    // refused, or moved: what is known of it is read anew next time
                    Some(f) => Some(STANDARD.encode(o.read(f, MOST_SHOWN).inspect_err(|_| forget(&s, &p, a))?)),
                    None => None,
                };
                return Ok(json!({ "id": e.name, "title": facts.title, "at": facts.at, "kind": facts.kind, "size": facts.size, "more": facts.more, "picture": picture }));
            }
            Ask::Save { person: p, app: a, things } => {
                let (p, a) = (person(p)?, app(a)?);
                // by what is in now: the boxes alone would still give a small
                // file that lies in one bundle with others that are in
                forget(&s, &p, a);
                let o = theirs::opened(&s, &p, a)?.ok_or("That is no longer there.")?;
                let st = self.users()?.display_state().0;
                let folder = format!("From {}", name_of(&st, &p).unwrap_or_else(|| "a friend".into()));
                let mut saved = vec![];
                for t in things {
                    if !s.now() {
                        return Err("locked".into());
                    }
                    saved.push(theirs::save(&s, &folder, &o, t).inspect_err(|_| forget(&s, &p, a))?);
                }
                return Ok(json!({ "saved": saved }));
            }
        }
        s.memory(|k: &mut Known| k.all_due());
        // this device takes in what the others changed, then keeps the spaces
        self.sync_soon();
        page(&s)
    }

    fn recovery_turn(&self) -> Result<(), String> {
        turn(&self.this_sitting().ok_or("locked")?, true)
    }

    fn recovery_agent(&self, req: commonty_agent::proto::Request) -> Result<Value, String> {
        use commonty_agent::proto::Request;
        let list = || self.recovery(&Ask::List);
        // by name, among those whose contact this account is
        let key = |name: &str| -> Result<String, String> {
            let v = list()?;
            let one = v["theirs"].as_array().into_iter().flatten().find(|t| t["name"] == name);
            one.and_then(|t| t["id"].as_str()).map(String::from).ok_or_else(|| format!("you are not the recovery contact of {name}"))
        };
        match req {
            Request::RecoveryList => {
                let v = list()?;
                let who = |p: &Value| json!({ "name": p["name"], "state": p["state"], "since": p["since"], "until": p["until"], "days": p["days"] });
                let apps: Vec<Value> = v["apps"].as_array().into_iter().flatten().map(|a| json!({ "app": a["app"], "on": a["on"], "inside": a["inside"] })).collect();
                Ok(json!({
                    "contact": if v["contact"].is_null() { Value::Null } else { who(&v["contact"]) },
                    "on": v["on"],
                    "apps": apps,
                    "theirs": v["theirs"].as_array().into_iter().flatten().map(who).collect::<Vec<_>>(),
                }))
            }
            Request::RecoveryThings { person, app, from } => self.recovery(&Ask::Look { person: key(&person)?, app, from: from as usize, count: 0 }),
            Request::RecoverySave { person, app, things } => self.recovery(&Ask::Save { person: key(&person)?, app, things }),
            _ => Err("not a recovery contact's request".into()),
        }
    }
}

fn forget(s: &Sitting, person: &Key, app: &'static str) {
    s.memory(|k: &mut Known| k.opened.remove(&(*person, app)));
}

fn look(s: &Sitting, fresh: bool) {
    if let Err(e) = turn(s, fresh) {
        eprintln!("recovery: {e}");
    }
}

// what goes on behind the window. Somebody who has no contact and is nobody's
// costs the services nothing but one question a sitting
fn turn(s: &Sitting, fresh: bool) -> Result<(), String> {
    let line = s.memory(|k: &mut Known| k.line.clone()).ok_or("locked")?;
    let _one = line.lock().unwrap_or_else(|e| e.into_inner());
    let d = s.device();
    let (me, users) = (d.account_key()?, d.users()?);
    if s.memory(|k: &mut Known| k.open.is_none()) == Some(true) {
        let open = users.contacts_open()?;
        s.memory(|k: &mut Known| k.open = Some(open));
        d.tell_page(APP);
    }
    let mut st = users.display_state().0;
    if !shows(s, &st, &me) {
        return Ok(());
    }
    // which of the person's devices know of this at all
    let device = d.with_client(|c| Ok(hex::encode(c.device_key().public())))?;
    if !choices::read(s)?.devices.contains_key(&device) {
        choices::change(s, |c| {
            c.devices.insert(device, now());
        })?;
    }
    let asked = s.memory(|k: &mut Known| k.asked).ok_or("locked")?;
    let busy = st.contact(&me).named.is_some() || choices::read(s)?.named_lately(now()) || theirs::any(s)?;
    if fresh || (busy && now() >= asked.saturating_add(AFRESH)) {
        st = d.fresh_state()?;
        s.memory(|k: &mut Known| k.asked = now());
    }
    let (a, b) = (mine::turn(s, &st), theirs::turn(s, &st));
    a.and(b)
}

struct Recovery;

impl Service for Recovery {
    // all it holds is in the device's memory (sitting.rs)
    fn forget(&self, _: &Device, _: u64) {}
    fn after_sync(&self, device: &Device) {
        if !device.bound().is_some_and(|b| b.guest) {
            device.behind(APP, |s| look(s, false));
        }
    }
    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if let Some(s) = device.this_sitting() {
            // another device's choice is for every app
            s.memory(|k: &mut Known| {
                k.changes += 1;
                k.settled.retain(|a, _| !services.contains(a) && !services.contains(APP));
            });
        }
    }
    fn contact_things_changed(&self, device: &Device, app: &str) {
        if let Some(s) = device.this_sitting() {
            // a space of it is there, or may be: nothing else is worth a sync
            let due = s.memory(|k: &mut Known| {
                k.changes += 1;
                k.settled.remove(app).is_some()
            });
            if due == Some(true) {
                device.sync_soon();
            }
        }
    }
    fn contact_letter(&self, device: &Device, from: &Key, text: &[u8]) -> Option<Result<(), String>> {
        Some(device.this_sitting().ok_or_else(|| "locked".to_string()).and_then(|s| theirs::letter(&s, from, text)))
    }
}

/// Recovery contacts, told what the device does (commonty_app_device::hooks)
pub fn register() {
    hooks::register(APP, &Recovery);
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::RecoveryExt;
}
