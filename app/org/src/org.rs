//! Organisations on this device (docs/design/accounts.md, Access and
//! Organisations): the window's `org` command. A record is read from the
//! users Worker and checked whole against the names log (commonty_accounts'
//! `access_read`); what the window shows, and what the signed-in person may
//! change, is worked out here from that checked record with the access
//! rules, every change tried on a copy of it first. Nothing about who may do
//! what is taken on the Worker's word. Usernames are found in the checked
//! names log, never asked of a service.
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::device::{now, Device};
use commonty_app_device::shared::{sections, MUSIC};
use commonty_app_device::signin::{Speak, Users};
use commonty_app_device::trust;
use commonty_accounts_core::access::{
    act, allows, belongs, level, role_of, rung_level, Access, Grant, Kind, Op, Refused, Rung, Service,
    Where, Who as AWho,
};
use commonty_accounts_core::log::{self as names_log, Key};
use commonty_accounts_core::org::{Leaving, Removers, Role, StorageMode};
use commonty_accounts::access::Invited;
use commonty_accounts_worker::invited::{taken_in, Say};
use commonty_accounts_worker::orgs::{hidden_names, hide_json, op_from, role_name, rung_name, service_name, unknown_hidden, where_json, who_json, Parsed, PASSWORDS};
use commonty_accounts_worker::content::Namespace;
use commonty_app_core::org::{At, Org, Who};
use commonty_storage::keys::DeviceKey;
use serde_json::{json, Value};
use std::sync::Arc;
use zeroize::Zeroizing;

/// An access record as checked: the rules' fold, whose it is, and where
/// the next change goes
pub struct Read {
    pub access: Access,
    pub whose: Key,
    pub next: u64,
    /// hidden there under names this version does not know (`unknown_hidden`)
    pub unknown: Vec<String>,
}

/// Where records come from and changes go: the users Worker here, the
/// walk's made-up organisations in walk_org.rs
pub trait Records {
    fn read(&self, id: &Key) -> Result<Read, String>;
    fn change(&self, id: &Key, index: u64, op: &Value) -> Result<(), String>;
    /// Whether nobody comes in without their own yes (the users service's
    /// word: one from before invitations adds at once)
    fn invites(&self) -> Result<bool, String> {
        Ok(false)
    }
    /// The person is invited to what `op` gives them
    fn invite(&self, _id: &Key, _next: u64, _person: &Key, _op: &Value) -> Result<(), String> {
        Err("this users service has no invitations".into())
    }
    /// The invitations it waits on
    fn invited(&self, _id: &Key) -> Result<Vec<Invited>, String> {
        Ok(vec![])
    }
    fn withdraw(&self, _i: &Invited) -> Result<(), String> {
        Err("this users service has no invitations".into())
    }
}

/// The checked names log, as the views and changes need it
pub struct Names<'a> {
    /// an account's current name
    pub name_of: &'a dyn Fn(&Key) -> Option<String>,
    /// a person of the fleet by username (not an organisation, not removed)
    pub person: &'a dyn Fn(&str) -> Option<Key>,
}

fn hex_key(s: &str) -> Result<Key, String> {
    commonty_accounts::users::hex32(s)
}

fn at_json(a: &At) -> Value {
    match a {
        At::Everything => json!("everything"),
        At::Service(s) => json!({ "service": s }),
        At::Thing(s, t) => json!({ "thing": [s, t] }),
    }
}

fn who_of(w: &Who) -> Value {
    match w {
        Who::Person(k) => json!({ "person": k }),
        Who::Team(t) => json!({ "team": t }),
    }
}

/// The rules' refusal, in words
fn words(r: Refused) -> String {
    match r {
        Refused::Closed => "this organisation is closed".into(),
        Refused::NotPerson => "they are not in this organisation".into(),
        Refused::NotAllowed => "you may not do that here".into(),
        Refused::Itself => "not for yourself: nobody raises their own rung".into(),
        Refused::NoSuchTeam => "that team is gone".into(),
        Refused::NoSuchGrant => "that grant is gone".into(),
        Refused::AlreadyMember => "already in".into(),
        Refused::LastOwner => "an organisation always keeps an owner".into(),
        Refused::BadName => "that name is not allowed".into(),
        Refused::Full => "this organisation is full".into(),
        Refused::Exhausted => "this organisation can take no more changes".into(),
        Refused::NoSuccessor => "nobody can take ownership over".into(),
        Refused::Opened => "already set up".into(),
        Refused::Org(r) => match r {
            commonty_accounts_core::org::Refused::AlreadyMember => "already in".into(),
            commonty_accounts_core::org::Refused::LastOwner => "an organisation always keeps an owner".into(),
            commonty_accounts_core::org::Refused::NotMember => "they are not in this organisation".into(),
            _ => "you may not do that here".into(),
        },
    }
}

/// A change as the Worker will parse it, tried on a copy of the record: the
/// change, and the record after it
fn tried(a: &Access, me: &Key, op: &Value) -> Result<(Op, Access), String> {
    let parsed = op_from(&op.to_string()).map_err(|_| "not a change the users service takes".to_string())?;
    let Parsed::Op(op) = parsed else {
        return Err("not a change to a record".into());
    };
    let mut copy = a.clone();
    act(&mut copy, me, &op, now(), &[]).map_err(words)?;
    Ok((op, copy))
}

/// Whether the rules let `me` make this change now
fn may(a: &Access, me: &Key, op: &Op) -> bool {
    let mut copy = a.clone();
    act(&mut copy, me, op, now(), &[]).is_ok()
}

const ROLES: [Role; 4] = [Role::Guest, Role::Member, Role::Admin, Role::Owner];

fn role_from(s: &str) -> Option<Role> {
    ROLES.into_iter().find(|r| role_name(*r) == s)
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Family => "family",
        Kind::Work => "work",
        Kind::Personal => "personal",
    }
}

fn label_of(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn service_label(s: Service) -> &'static str {
    match s {
        Service::Files => "Files",
        Service::Git => "Git",
        Service::Photos => "Photos",
        Service::Movies => "Movies",
        MUSIC => "Music",
        PASSWORDS => "Passwords",
        Service::Later(_) => "An app this version does not know",
    }
}

// what one thing of a service is called
fn thing_word(s: Service) -> &'static str {
    match s {
        Service::Files => "Folder",
        Service::Git => "Repository",
        Service::Photos => "Album",
        Service::Movies | MUSIC => "Library",
        PASSWORDS => "Folder",
        Service::Later(_) => "Item",
    }
}

fn place(at: &Where, title: &str) -> (Option<Service>, String, String) {
    match at {
        Where::Everything => (None, "Everything".into(), format!("All of {title}")),
        Where::Service(s) => (Some(*s), service_label(*s).into(), format!("All of {title}'s {}", service_label(*s))),
        // services do not name their things to the record: a short id
        Where::Thing(s, t) => (Some(*s), format!("{} {}", thing_word(*s), &hex::encode(t)[..8]), thing_word(*s).into()),
    }
}

// a grant this version can show: one of a kind it has no name for counts in the
// record like the rest (access.rs, `Later`), and is left out of the page
fn shown(at: &Where) -> bool {
    match at {
        Where::Everything => true,
        Where::Service(s) | Where::Thing(s, _) => matches!(*s, MUSIC | PASSWORDS) || !matches!(s, Service::Later(_)),
    }
}

fn grant_view(a: &Access, me: &Key, g: &Grant, title: &str) -> Value {
    let (service, label, where_said) = place(&g.at, title);
    json!({
        "who": who_json(&g.who),
        "rung": rung_name(g.rung),
        "rungLabel": label_of(rung_name(g.rung)),
        "at": where_json(&g.at),
        "service": service.map(service_name),
        "label": label,
        "place": where_said,
        "canTake": may(a, me, &Op::Ungrant(g.who, g.at)),
    })
}

// "Git · Write", and how many more
fn summary(grants: &[Value]) -> Option<String> {
    let g = grants.first()?;
    let first = format!("{} · {}", g["label"].as_str().unwrap_or_default(), g["rungLabel"].as_str().unwrap_or_default());
    Some(if grants.len() > 1 { format!("{first} +{}", grants.len() - 1) } else { first })
}

fn storage_name(s: StorageMode) -> &'static str {
    match s {
        StorageMode::Shared => "shared",
        StorageMode::Owners => "owners",
    }
}

fn leaving_name(l: Leaving) -> &'static str {
    match l {
        Leaving::Go => "go",
        Leaving::Stay => "stay",
    }
}

fn removers_name(r: Removers) -> &'static str {
    match r {
        Removers::Owners => "owners",
        Removers::OwnersAndAdmins => "ownersAndAdmins",
    }
}

const SERVICES: [Service; 5] = [Service::Files, Service::Git, Service::Photos, Service::Movies, MUSIC];

// the app's name in the window: the record has a later kind by its number
fn app_name(s: Service) -> &'static str {
    if s == MUSIC { "music" } else { service_name(s) }
}

// someone not in the organisation, for asking the rules what a newcomer may be given
const NEWCOMER: Key = [0xee; 32];

/// One organisation in the list: its name and what the person is in it;
/// `founded`: by them
pub fn summary_view(id: &Key, name: &str, a: &Access, me: &Key, founded: bool) -> Value {
    json!({
        "id": hex::encode(id),
        "name": name,
        "kind": kind_name(a.kind),
        "title": name,
        "role": role_of(a, me).map(role_name),
        "grantsOnly": role_of(a, me).is_none(),
        "sections": sections(a, me).into_iter().map(app_name).collect::<Vec<_>>(),
        "manage": allows(a, me, &Where::Everything, Rung::Manage),
        // whether they may add files
        "adds": allows(a, me, &Where::Service(Service::Files), Rung::Write),
        // the apps hidden in its space, and whether this person may change them
        "hidden": hidden_names(a.org.settings.hidden),
        "canHide": may(a, me, &Op::Hide(a.org.settings.hidden)),
        // somebody added them to all of it: `ask_first`
        "added": !founded && allows(a, me, &Where::Everything, Rung::Read),
    })
}

/// In what `List` or `Spaces` gave: `asked`, whether an organisation still
/// waits for this person's own yes, by those they said yes to
pub fn ask_first(v: &mut Value, yes: &dyn Fn(&str) -> bool) {
    let all = if v.is_array() { v.as_array_mut() } else { v["spaces"].as_array_mut() };
    for o in all.into_iter().flatten() {
        let waits = o["added"] == true && !o["id"].as_str().is_some_and(yes);
        o["asked"] = json!(waits);
    }
}

/// The spaces to switch between: the person's own (every service), then
/// each organisation in `orgs` (summary_view's), families first, with the
/// services they reach there; `current` is the remembered one when it is still among them, else
/// the person's own
pub fn spaces(username: &str, orgs: &[Value], current: Option<&str>) -> Value {
    let own = json!({
        "id": null, "name": username, "kind": "person", "title": username,
        "sections": SERVICES.iter().map(|s| app_name(*s)).collect::<Vec<_>>(),
    });
    let list: Vec<Value> = std::iter::once(own)
        .chain(orgs.iter().filter(|o| o["kind"] == "family").chain(orgs.iter().filter(|o| o["kind"] != "family")).map(|o| json!({ "id": o["id"], "name": o["name"], "kind": o["kind"], "title": o["title"], "sections": o["sections"], "adds": o["adds"], "hidden": o["hidden"], "canHide": o["canHide"], "added": o["added"] })))
        .collect();
    let current = current.filter(|c| orgs.iter().any(|o| o["id"] == *c));
    json!({ "current": current, "spaces": list })
}

/// One organisation as the window shows it to `me`. Someone with grants
/// only is given what they were granted and nothing of anyone else
pub fn view(id: &Key, name: &str, a: &Access, me: &Key, names: &Names) -> Value {
    let title = name.to_string();
    let username = |k: &Key| (names.name_of)(k).unwrap_or_else(|| hex::encode(&k[..4]));
    let mine_role = role_of(a, me);
    let rungs: Vec<(String, u8)> = std::iter::once(("everything".to_string(), rung_level(a, me, &Where::Everything)))
        .chain(SERVICES.iter().map(|s| (app_name(*s).to_string(), rung_level(a, me, &Where::Service(*s)))))
        .collect();
    let manage_any = rungs.iter().any(|(_, l)| *l >= level(Rung::Manage));
    let reaches_me = |g: &Grant| match g.who {
        AWho::Person(p) => p == *me,
        AWho::Team(t) => a.teams.iter().any(|x| x.id == t && x.people.contains(me)),
    };
    let mine: Vec<Value> = a.grants.iter().filter(|g| reaches_me(g)).map(|g| grant_view(a, me, g, &title)).collect();
    let s = a.org.settings;
    let mut people = Vec::new();
    let mut teams = Vec::new();
    if mine_role.is_some() {
        // everyone who belongs: role holders, then those with grants or teams only
        let mut keys: Vec<Key> = a.org.members.iter().map(|m| m.key).collect();
        for g in &a.grants {
            if let AWho::Person(p) = g.who {
                if !keys.contains(&p) {
                    keys.push(p);
                }
            }
        }
        for t in &a.teams {
            for p in &t.people {
                if !keys.contains(p) {
                    keys.push(*p);
                }
            }
        }
        for k in keys {
            let role = role_of(a, &k);
            let grants: Vec<Value> = a
                .grants
                .iter()
                .filter(|g| matches!(g.who, AWho::Person(p) if p == k) && shown(&g.at))
                .map(|g| grant_view(a, me, g, &title))
                .collect();
            let roles: Vec<Value> = ROLES
                .iter()
                .map(|r| {
                    let ok = match role {
                        Some(now) if now == *r => true,
                        Some(_) => may(a, me, &Op::SetRole(k, *r)),
                        None => may(a, me, &Op::Add(k, *r)),
                    };
                    json!({ "role": role_name(*r), "ok": ok })
                })
                .collect();
            let changes = roles.iter().filter(|r| r["ok"] == true).count() > usize::from(role.is_some())
                || grants.iter().any(|g| g["canTake"] == true)
                || manage_any;
            people.push(json!({
                "key": hex::encode(k),
                "username": username(&k),
                "me": k == *me,
                "role": role.map(role_name),
                "teams": a.teams.iter().filter(|t| t.people.contains(&k)).map(|t| String::from_utf8_lossy(&t.name).into_owned()).collect::<Vec<_>>(),
                "summary": summary(&grants),
                "grants": grants,
                "roles": roles,
                "canChange": k != *me && changes,
                "canRemove": k != *me && may(a, me, &Op::Remove(k)),
            }));
        }
        for t in &a.teams {
            let grants: Vec<Value> = a
                .grants
                .iter()
                .filter(|g| matches!(g.who, AWho::Team(x) if x == t.id) && shown(&g.at))
                .map(|g| grant_view(a, me, g, &title))
                .collect();
            teams.push(json!({
                "id": t.id,
                "name": String::from_utf8_lossy(&t.name),
                "people": t.people.iter().map(|p| json!({ "key": hex::encode(p), "username": username(p) })).collect::<Vec<_>>(),
                "summary": summary(&grants),
                "grants": grants,
                "canChange": allows(a, me, &Where::Everything, Rung::Manage),
                "canDrop": may(a, me, &Op::DropTeam(t.id)),
            }));
        }
    }
    // the things the record knows of, for a grant on one of them
    let mut things: Vec<Value> = Vec::new();
    for at in a.grants.iter().map(|g| g.at).chain(a.keys.iter().map(|k| k.at)).filter(shown) {
        if let Where::Thing(s, _) = at {
            let j = where_json(&at);
            if !things.iter().any(|t| t["at"] == j) {
                let (_, label, _) = place(&at, &title);
                things.push(json!({ "at": j, "service": app_name(s), "label": label }));
            }
        }
    }
    json!({
        "id": hex::encode(id),
        "name": name,
        "kind": kind_name(a.kind),
        "title": title,
        "role": mine_role.map(role_name),
        "grantsOnly": mine_role.is_none(),
        "sections": sections(a, me).into_iter().map(app_name).collect::<Vec<_>>(),
        "rungs": rungs.into_iter().map(|(k, l)| (k, json!(l))).collect::<serde_json::Map<String, Value>>(),
        "mine": mine,
        "people": people,
        "teams": teams,
        "things": things,
        "owners": a.org.members.iter().filter(|m| m.role == Role::Owner).map(|m| username(&m.key)).collect::<Vec<_>>(),
        "settings": { "storage": storage_name(s.storage), "leaving": leaving_name(s.leaving), "removers": removers_name(s.removers), "hidden": hidden_names(s.hidden) },
        "can": {
            "add": manage_any,
            "teams": allows(a, me, &Where::Everything, Rung::Manage),
            "configure": may(a, me, &Op::Configure(s)),
            "hide": may(a, me, &Op::Hide(s.hidden)),
            "leave": may(a, me, &Op::Leave),
            "roles": ROLES.iter().filter(|r| may(a, me, &Op::Add(NEWCOMER, **r))).map(|r| role_name(*r)).collect::<Vec<_>>(),
        },
    })
}

/// One change: read the record as it stands, try the change on a copy,
/// then sign and send it as the next. When another change took that place
/// first (the Worker answers "Index"), read again and send it again, a few
/// times, so nobody's changes can starve another's
/// the Worker's answer when another change took the place first
fn lost_place(e: &str) -> bool {
    e.ends_with("(409): refused: Index")
}

/// The op made from the record as it stands, signed and sent. When another
/// change took its place it is made again from the record read anew: if it
/// is no longer the change the person confirmed, nothing is sent and they
/// look again (and are asked again).
fn apply(r: &dyn Records, me: &Key, id: &Key, build: &dyn Fn(&Access) -> Result<Value, String>) -> Result<(), String> {
    let mut confirmed: Option<Value> = None;
    let mut tries = 0;
    loop {
        let rd = r.read(id)?;
        let mut op = build(&rd.access)?;
        // what a newer app hid stays hidden
        if op["do"] == "hide" && !rd.unknown.is_empty() {
            let known = op["more"].as_array().cloned().unwrap_or_default();
            op["more"] = known.into_iter().chain(rd.unknown.iter().map(|n| json!(n))).collect();
        }
        match &confirmed {
            Some(c) if *c != op => return Err("the organisation changed meanwhile: look again".into()),
            _ => confirmed = Some(op.clone()),
        }
        let (parsed, after) = tried(&rd.access, me, &op)?;
        // who is not in yet is invited; the change is made after their yes
        let new = if rd.access.kind == Kind::Personal { vec![] } else { taken_in(&rd.access, &after, &parsed) };
        if !new.is_empty() && r.invites()? {
            return match (&parsed, new.as_slice()) {
                (Op::Grant(Grant { who: AWho::Team(_), .. }), _) => Err("some of this team are not in the organisation yet: add them first".into()),
                (_, [one]) => match r.invite(id, rd.next, one, &op) {
                    Err(e) if lost_place(&e) && tries < 4 => {
                        tries += 1;
                        continue;
                    }
                    other => other,
                },
                _ => Err("one person at a time".into()),
            };
        }
        match r.change(id, rd.next, &op) {
            Err(e) if lost_place(&e) && tries < 4 => tries += 1,
            other => return other,
        }
    }
}

fn person(names: &Names, username: &str) -> Result<Key, String> {
    (names.person)(username).ok_or_else(|| format!("{username} is not a member"))
}

/// Asking again with the PIN the window sent, if any
pub type AskAgain<'a> = dyn Fn(&Option<Zeroizing<String>>) -> Result<(), String> + 'a;

/// The ops one action of the window makes, in order, applied one by one.
/// `again` asks again before anything is sent where the action shares
/// private data with someone new or removes someone. Returns the record's id
pub fn change(
    action: &Org,
    r: &dyn Records,
    me: &Key,
    names: &Names,
    again: &AskAgain,
) -> Result<Key, String> {
    action.check()?;
    let id = match action {
        Org::List | Org::Spaces | Org::Found { .. } | Org::Answer { .. } => return Err("not a change to a record".into()),
        Org::Read { id }
        | Org::Add { id, .. }
        | Org::SetRole { id, .. }
        | Org::Grant { id, .. }
        | Org::Ungrant { id, .. }
        | Org::Remove { id, .. }
        | Org::Leave { id }
        | Org::Withdraw { id, .. }
        | Org::AddTeam { id, .. }
        | Org::DropTeam { id, .. }
        | Org::Join { id, .. }
        | Org::Part { id, .. }
        | Org::EditTeam { id, .. }
        | Org::Configure { id, .. }
        | Org::Hide { id, .. }
        | Org::Open { id, .. } => hex_key(id)?,
    };
    // every change to who reaches what asks again, before anything is sent
    // (core's org.rs says which); the window cannot leave the PIN out
    if action.asks_again() {
        again(&action.pin().cloned())?;
    }
    let one = |op: Value| apply(r, me, &id, &move |_: &Access| Ok(op.clone()));
    let made = |build: &dyn Fn(&Access) -> Result<Value, String>| apply(r, me, &id, build);
    match action {
        Org::List | Org::Spaces | Org::Found { .. } | Org::Read { .. } | Org::Answer { .. } => {}
        Org::Withdraw { person: p, .. } => {
            let k = hex_key(p)?;
            // gone already is what was asked for
            if let Some(i) = r.invited(&id)?.iter().find(|i| i.person == k) {
                r.withdraw(i)?;
            }
        }
        Org::Add { username, role, rung, at, .. } => {
            let k = person(names, username)?;
            made(&|a: &Access| {
                if belongs(a, &k) {
                    return Err(format!("{username} is in already"));
                }
                match (role, rung, at) {
                    (Some(role), _, _) => Ok(json!({ "do": "add", "key": hex::encode(k), "role": role })),
                    (None, Some(rung), Some(at)) => Ok(
                        json!({ "do": "grant", "who": { "person": hex::encode(k) }, "rung": rung, "at": at_json(at) }),
                    ),
                    _ => Err("a role, or a grant somewhere".into()),
                }
            })?;
        }
        Org::SetRole { person: p, role, .. } => {
            let k = hex_key(p)?;
            let new = role_from(role).ok_or("not a role")?;
            made(&|a: &Access| {
                // every add goes through Add, which asks again
                if !belongs(a, &k) {
                    return Err("not in this organisation: add them instead".into());
                }
                // someone with grants only is given a role; a role holder another
                Ok(match role_of(a, &k) {
                    Some(_) => json!({ "do": "setRole", "key": p, "role": role_name(new) }),
                    None => json!({ "do": "add", "key": p, "role": role_name(new) }),
                })
            })?;
        }
        Org::Grant { who, rung, at, .. } => {
            one(json!({ "do": "grant", "who": who_of(who), "rung": rung, "at": at_json(at) }))?;
        }
        Org::Ungrant { who, at, .. } => one(json!({ "do": "ungrant", "who": who_of(who), "at": at_json(at) }))?,
        Org::Remove { person: p, .. } => {
            one(json!({ "do": "remove", "key": p }))?;
        }
        Org::Leave { .. } => one(json!({ "do": "leave" }))?,
        Org::AddTeam { name, people, rung, at, .. } => {
            let keys = people.iter().map(|u| person(names, u)).collect::<Result<Vec<_>, _>>()?;
            if keys.contains(me) {
                return Err("not for yourself: nobody puts themselves in a team".into());
            }
            let before = r.read(&id)?.access;
            tried(&before, me, &json!({ "do": "addTeam", "name": name }))?;
            let from = before.next_team;
            one(json!({ "do": "addTeam", "name": name }))?;
            // the team just made: this name, numbered from where the record
            // stood (another device may have made one in between)
            let a = r.read(&id)?.access;
            let team = a
                .teams
                .iter()
                .filter(|t| t.id >= from && t.name == name.as_bytes())
                .map(|t| t.id)
                .max()
                .ok_or("the team was not made")?;
            // the grant first, while nobody is in it: a team someone is in
            // is never granted to by them
            if let (Some(rung), Some(at)) = (rung, at) {
                one(json!({ "do": "grant", "who": { "team": team }, "rung": rung, "at": at_json(at) }))?;
            }
            for k in keys {
                one(json!({ "do": "join", "team": team, "key": hex::encode(k) }))?;
            }
        }
        Org::DropTeam { team, .. } => one(json!({ "do": "dropTeam", "team": team }))?,
        Org::Join { team, usernames, .. } => {
            let keys = usernames.iter().map(|u| person(names, u)).collect::<Result<Vec<_>, _>>()?;
            for k in keys {
                one(json!({ "do": "join", "team": team, "key": hex::encode(k) }))?;
            }
        }
        Org::Part { team, person: p, .. } => one(json!({ "do": "part", "team": team, "key": p }))?,
        Org::EditTeam { team, join, part, ungrant, rung, at, .. } => {
            let keys = join.iter().map(|u| person(names, u)).collect::<Result<Vec<_>, _>>()?;
            if keys.contains(me) {
                return Err("not for yourself: nobody puts themselves in a team".into());
            }
            if let Some(old) = ungrant {
                one(json!({ "do": "ungrant", "who": { "team": team }, "at": at_json(old) }))?;
            }
            for p in part {
                one(json!({ "do": "part", "team": team, "key": p }))?;
            }
            if let (Some(rung), Some(at)) = (rung, at) {
                one(json!({ "do": "grant", "who": { "team": team }, "rung": rung, "at": at_json(at) }))?;
            }
            for k in keys {
                one(json!({ "do": "join", "team": team, "key": hex::encode(k) }))?;
            }
        }
        Org::Configure { storage, leaving, .. } => {
            made(&|a: &Access| {
                Ok(json!({ "do": "configure", "storage": storage, "leaving": leaving, "removers": removers_name(a.org.settings.removers) }))
            })?;
        }
        Org::Hide { apps, .. } => {
            one(hide_json(apps))?;
        }
        Org::Open { service, .. } => {
            one(json!({ "do": "open", "service": service }))?;
        }
    }
    Ok(id)
}

pub use commonty_app_device::shared::ORGANISATIONS;

/// Each organisation's record, as this device first saw it: whose -> record
pub type Pins = std::collections::BTreeMap<Key, Key>;

/// A record for an organisation: the one pinned on first sight, else this
/// one becomes it. Another record for an organisation already seen is
/// refused: a Worker could otherwise swap in a record of its choosing
pub fn pin(pins: &mut Pins, whose: &Key, record: &Key) -> Result<(), String> {
    match pins.get(whose) {
        Some(r) if r != record => Err("the users service shows another record for this organisation than before: it is not to be trusted".into()),
        Some(_) => Ok(()),
        None => {
            pins.insert(*whose, *record);
            Ok(())
        }
    }
}

// an organisation listed for this account whose record is not shown, and why
fn not_shown(record: &Key, name: &str, why: &str) -> Value {
    json!({
        "id": hex::encode(record), "name": name, "kind": "work", "title": name, "role": null,
        "grantsOnly": true, "sections": [], "manage": false,
        "error": why,
    })
}

// a users service from before invitations has none
fn none_before(r: Result<Vec<Invited>, String>) -> Result<Vec<Invited>, String> {
    match r {
        Err(e) if e.contains("(404)") => Ok(vec![]),
        other => other,
    }
}

/// What an invitation gives, in words
fn gives(i: &Invited) -> (Value, String) {
    match op_from(&i.what.op) {
        Ok(Parsed::Op(Op::Add(_, r))) => (json!(role_name(r)), label_of(role_name(r))),
        Ok(Parsed::Op(Op::Grant(g))) => (Value::Null, format!("Everything · {}", label_of(rung_name(g.rung)))),
        _ => (Value::Null, "Team".into()),
    }
}

/// An organisation's page with those it waits for
pub fn with_invited(mut v: Value, r: &dyn Records, id: &Key, names: &Names) -> Value {
    let all = if v["can"]["add"] == true { r.invited(id) } else { Ok(vec![]) };
    let all = all.unwrap_or_else(|e| {
        eprintln!("an organisation's invitations: {e}");
        vec![]
    });
    v["invited"] = all
        .iter()
        .map(|i| json!({ "key": hex::encode(i.person), "username": (names.name_of)(&i.person), "gives": gives(i).1, "accepted": i.what.yes.is_some() }))
        .collect();
    v
}

/// One invitation of this person's own
pub fn invitation_view(i: &Invited, title: &str, by: Option<String>) -> Value {
    let (role, label) = gives(i);
    json!({ "id": hex::encode(i.record), "title": title, "kind": i.kind, "role": role, "gives": label, "by": by, "accepted": i.what.yes.is_some(), "shown": i.what.said.signature })
}

/// The users Worker's records, read and changed by this device
struct Live<'a> {
    users: &'a Users,
    account: Key,
    me: Arc<dyn DeviceKey>,
}

impl Records for Live<'_> {
    fn read(&self, id: &Key) -> Result<Read, String> {
        let ch = self.users.access_read(id, &self.account, &Speak(self.me.as_ref()))?;
        let unknown = unknown_hidden(ch.changes.iter().map(|s| s.change.op.as_str()));
        Ok(Read { next: ch.changes.len() as u64, whose: ch.create.whose, access: ch.access, unknown })
    }
    fn invites(&self) -> Result<bool, String> {
        self.users.invites()
    }
    fn invite(&self, id: &Key, next: u64, person: &Key, op: &Value) -> Result<(), String> {
        self.users.access_invite(id, next, person, op, &self.account, &Speak(self.me.as_ref()))
    }
    fn invited(&self, id: &Key) -> Result<Vec<Invited>, String> {
        none_before(self.users.access_invited(Some(id), &self.account, &Speak(self.me.as_ref())))
    }
    fn withdraw(&self, i: &Invited) -> Result<(), String> {
        self.users.access_answer(i, Say::Withdraw, &self.account, &Speak(self.me.as_ref()))
    }
    fn change(&self, id: &Key, index: u64, op: &Value) -> Result<(), String> {
        self.users.access_change(id, index, &self.account, &Speak(self.me.as_ref()), op)
    }
}

/// What org.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait OrgExt {
    fn org(&self, action: &Org) -> Result<Value, String>;
    fn org_with(&self, action: &Org, users: &Users, account: Key, me: Arc<dyn DeviceKey>) -> Result<Value, String>;
    fn org_pins(&self) -> Result<Pins, String>;
    fn save_org_pins(&self, pins: &Pins) -> Result<(), String>;
    fn load_access_seen(&self, users: &Users) -> Result<(), String>;
    fn save_access_seen(&self, users: &Users) -> Result<(), String>;
    /// The checked record a shared space is of, this account, and whose it is
    fn thing_access(&self, ns: &Namespace) -> Result<(Access, Key, Key), String>;
    /// Who sees one shared thing, with what they may do, and who may be added:
    /// an album's people, a password folder's
    fn thing_people(&self, ns: &Namespace) -> Result<Value, String>;
    /// Somebody given one shared thing, to read it or to write in it, or
    /// (None) taken off it again: asks for the PIN. The people as they are then
    fn thing_share(&self, ns: &Namespace, person: &str, rung: Option<&str>, pin: Option<Zeroizing<String>>) -> Result<Value, String>;
}

impl OrgExt for Device {
    fn thing_access(&self, ns: &Namespace) -> Result<(Access, Key, Key), String> {
        let account = self.account_key()?;
        let users = self.users()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let record = ns.parsed().map_err(|e| e.message())?.0;
        let chain = users.access_read(&record, &account, &Speak(device.as_ref()))?;
        Ok((chain.access, account, chain.create.whose))
    }

    fn thing_people(&self, ns: &Namespace) -> Result<Value, String> {
        let (a, me, _) = self.thing_access(ns)?;
        let (_, service, thing) = ns.parsed().map_err(|e| e.message())?;
        let at = Where::Thing(service, thing);
        let st = self.fresh_state()?;
        let name_of = |k: &Key| st.username(k).unwrap_or_else(|| hex::encode(&k[..4]));
        let mut people: Vec<Key> = a.org.members.iter().map(|m| m.key).collect();
        for g in &a.grants {
            if let AWho::Person(p) = g.who { if !people.contains(&p) { people.push(p); } }
        }
        let manage = allows(&a, &me, &at, Rung::Manage);
        let mut members = Vec::new();
        let mut others = Vec::new();
        for k in people {
            let l = rung_level(&a, &k, &at);
            let invited = a.grants.iter().any(|g| matches!(g.who, AWho::Person(p) if p == k) && g.at == at);
            if l >= level(Rung::Read) {
                members.push(json!({ "key": hex::encode(k), "username": name_of(&k), "me": k == me,
                    "rung": if l >= level(Rung::Write) { "write" } else { "read" },
                    "invited": invited, "canRemove": manage && invited && k != me }));
            } else if manage {
                others.push(json!({ "key": hex::encode(k), "username": name_of(&k) }));
            }
        }
        Ok(json!({ "members": members, "others": others, "canManage": manage }))
    }

    fn thing_share(&self, ns: &Namespace, person: &str, rung: Option<&str>, pin: Option<Zeroizing<String>>) -> Result<Value, String> {
        hex_key(person)?;
        let (id, at, who) = (ns.record.clone(), commonty_app_core::org::At::Thing(ns.service.clone(), ns.thing.clone()), commonty_app_core::org::Who::Person(person.into()));
        let made = self.org(&match rung {
            Some(r) => Org::Grant { id, who, rung: if r == "write" { "write" } else { "read" }.into(), at, pin },
            None => Org::Ungrant { id, who, at, pin },
        })?;
        // the grant is made: what cannot be read back is not its failure
        let mut v = self.thing_people(ns).unwrap_or_else(|e| json!({ "unkept": e }));
        if let Some(e) = made["syncError"].as_str() {
            v["unkept"] = json!(e);
        }
        Ok(v)
    }

    /// Settings, an organisation: listing, reading, founding and every
    /// change. The action was checked at the window's edge (core's org.rs)
    fn org(&self, action: &Org) -> Result<Value, String> {
        action.check()?;
        let account = self.account_key()?;
        let users = self.users()?;
        let me: Arc<dyn DeviceKey> = self.with_client(|c| Ok(c.device_key()))?;
        self.load_access_seen(&users)?;
        // the page of an organisation shows who said yes as in it
        if matches!(action, Org::Read { .. }) {
            let by = Speak(me.as_ref());
            self.take_in(&users, &users.access_mine(&account, &by, now())?, &account, &by);
        }
        let held = || users.access_held().iter().map(|(id, c)| (*id, c.len())).collect::<std::collections::BTreeMap<_, _>>();
        let before = held();
        let out = self.org_with(action, &users, account, me);
        if held() != before {
            self.hand_over();
        }
        // what was read stands only once it is remembered; a change made at
        // the users service is made, whatever this disk says
        let kept = self.save_access_seen(&users);
        let out = match action {
            Org::Spaces => self.spaces_or_last(out),
            _ => out,
        };
        let mut value = out?;
        match kept {
            Err(e) if value.is_object() => value["syncError"] = json!(e),
            other => other?,
        }
        if value["things"].is_array() {
            let id = value["id"].as_str().ok_or("the organisation has no record")?.to_owned();
            if !matches!(action, Org::Read { .. }) {
                if let Err(error) = self.shared_maintenance() { value["syncError"] = json!(error); }
            }
            match self.shared_choices(&id) {
                Ok(choices) => {
                    let things = value["things"].as_array_mut().ok_or("invalid shared item list")?;
                    // what an app keeps among the files is its own to share (Pages' share panel)
                    for choice in choices.into_iter().filter(|c| c["label"] != ".commonty") {
                        if let Some(old) = things.iter_mut().find(|old| old["at"] == choice["at"]) { *old = choice; }
                        else { things.push(choice); }
                    }
                }
                Err(error) => value["syncError"] = json!(error),
            }
        }
        Ok(value)
    }

    fn org_with(&self, action: &Org, users: &Users, account: Key, me: Arc<dyn DeviceKey>) -> Result<Value, String> {
        let st = self.fresh_state()?;
        let name_of = |k: &Key| st.username(k);
        let person = |u: &str| {
            st.account_named(u).filter(|k| names_log::is_member(&st.names, k))
        };
        let names = Names { name_of: &name_of, person: &person };
        let live = Live { users, account, me: me.clone() };
        let named = |whose: &Key| st.username(whose).unwrap_or_else(|| hex::encode(&whose[..4]));
        match action {
            Org::List => {
                let listed = users.access_mine(&account, &Speak(me.as_ref()), now())?;
                // organisations only, one record each: the one this device
                // first saw for it, never another the Worker lists later
                let pins = self.org_pins()?;
                let mut wanted: Vec<(Key, Key)> = Vec::new();
                for l in &listed {
                    let org = names_log::account_of(&st.names.accounts, &l.whose)
                        .is_some_and(|i| !names_log::is_person(&st.names.accounts[i]));
                    let ok = pins.get(&l.whose).is_none_or(|r| *r == l.record);
                    if org && ok && !wanted.iter().any(|(_, w)| *w == l.whose) {
                        wanted.push((l.record, l.whose));
                    }
                }
                // an organisation listed only under another record: said, not shown
                let mut refused: Vec<Value> = Vec::new();
                for l in &listed {
                    if let Some(r) = pins.get(&l.whose) {
                        if *r != l.record && !wanted.iter().any(|(_, w)| *w == l.whose) && !refused.iter().any(|x| x["id"] == hex::encode(r)) {
                            refused.push(not_shown(r, &named(&l.whose), "The users service shows another record than before"));
                        }
                    }
                }
                // each record read and checked side by side
                let read: Vec<Option<Read>> = std::thread::scope(|s| {
                    let live = &live;
                    let jobs: Vec<_> = wanted.iter().map(|(r, _)| s.spawn(move || live.read(r))).collect();
                    jobs.into_iter()
                        .map(|j| match j.join() {
                            Ok(Ok(r)) => Some(r),
                            Ok(Err(e)) => {
                                eprintln!("an organisation's record: {e}");
                                None
                            }
                            Err(_) => None,
                        })
                        .collect()
                });
                let mut pins = pins;
                let mut list: Vec<Value> = wanted
                    .iter()
                    .zip(read)
                    .filter_map(|((id, whose), r)| {
                        // said, not passed over: what is kept of it here stays
                        let Some(r) = r else { return Some(not_shown(id, &named(whose), "Its record could not be read just now")) };
                        let shown = r.whose == *whose && r.access.kind != Kind::Personal && belongs(&r.access, &account) && !r.access.closed;
                        if r.whose == *whose && pin(&mut pins, whose, id).is_err() {
                            return None;
                        }
                        let founded = names_log::account_of(&st.names.accounts, whose)
                            .is_some_and(|i| matches!(st.names.accounts[i].kind, names_log::Kind::Organisation(f) if f == account));
                        shown.then(|| {
                            let mut o = summary_view(id, &named(whose), &r.access, &account, founded);
                            // the window offers what adds or takes back only with it
                            if !self.space_writes() { o["adds"] = json!(false); }
                            o
                        })
                    })
                    .collect();
                self.save_org_pins(&pins)?;
                list.extend(refused);
                Ok(json!(list))
            }
            Org::Spaces => {
                let orgs = self.org_with(&Org::List, users, account, me)?;
                let orgs: Vec<Value> = orgs.as_array().cloned().unwrap_or_default().into_iter().filter(|o| o["error"].is_null()).collect();
                let username = st.username(&account).unwrap_or_default();
                let mut v = spaces(&username, &orgs, self.settings().space.as_deref());
                // what is not told of now is told of next time: the spaces show anyway
                let own = none_before(users.access_invited(None, &account, &Speak(live.me.as_ref()))).unwrap_or_else(|e| {
                    eprintln!("invitations into organisations: {e}");
                    vec![]
                });
                let org = |k: &Key| names_log::account_of(&st.names.accounts, k).is_some_and(|i| !names_log::is_person(&st.names.accounts[i]));
                v["invited"] = own
                    .iter()
                    .filter(|i| org(&i.whose))
                    .map(|i| invitation_view(i, &named(&i.whose), hex_key(&i.what.account).ok().and_then(|k| st.username(&k))))
                    .collect();
                Ok(v)
            }
            Org::Answer { id, shown, yes } => {
                let id = hex_key(id)?;
                let by = Speak(me.as_ref());
                let all = users.access_invited(None, &account, &by)?;
                let i = all.iter().find(|i| i.record == id).ok_or("that invitation is gone")?;
                if i.what.said.signature != *shown {
                    return Err("that invitation has changed: look at it again".into());
                }
                users.access_answer(i, if *yes { Say::Accept } else { Say::Decline }, &account, &by)?;
                Ok(Value::Null)
            }
            Org::Read { id } => {
                let id = hex_key(id)?;
                let r = live.read(&id)?;
                let mut pins = self.org_pins()?;
                pin(&mut pins, &r.whose, &id)?;
                self.save_org_pins(&pins)?;
                Ok(with_invited(view(&id, &named(&r.whose), &r.access, &account, &names), &live, &id, &names))
            }
            Org::Found { name, kind } => {
                let kind = if kind == "family" { Kind::Family } else { Kind::Work };
                // founded before by this account and its record never made: made now
                let founded = st.account_named(name).filter(|k| {
                    names_log::account_of(&st.names.accounts, k)
                        .is_some_and(|i| matches!(st.names.accounts[i].kind, names_log::Kind::Organisation(f) if f == account))
                });
                let org = match founded {
                    Some(k) => k,
                    None => users.found(&account, &Speak(me.as_ref()), name)?,
                };
                let id = users.access_create(&account, &Speak(me.as_ref()), &org, kind)?;
                let r = live.read(&id)?;
                let mut pins = self.org_pins()?;
                pin(&mut pins, &org, &id)?;
                self.save_org_pins(&pins)?;
                Ok(view(&id, name, &r.access, &account, &names))
            }
            _ => {
                let again = |pin: &Option<Zeroizing<String>>| self.ask_again(pin);
                let id = change(action, &live, &account, &names, &again)?;
                let r = live.read(&id)?;
                Ok(with_invited(view(&id, &named(&r.whose), &r.access, &account, &names), &live, &id, &names))
            }
        }
    }

    // which record is each organisation's, as this device first saw it
    fn org_pins(&self) -> Result<Pins, String> {
        let row = |(w, r): (String, String)| Some((hex_key(&w).ok()?, hex_key(&r).ok()?));
        Ok(trust::read(&self.dir, trust::ORGS, row)?.into_iter().collect())
    }

    fn save_org_pins(&self, pins: &Pins) -> Result<(), String> {
        let v: Vec<(String, String)> = pins.iter().map(|(w, r)| (hex::encode(w), hex::encode(r))).collect();
        trust::write(&self.dir, trust::ORGS, &v)
    }

    // the newest access records seen, kept in the app's data folder, so a
    // Worker cannot show this device an older or another history after a restart
    fn load_access_seen(&self, users: &Users) -> Result<(), String> {
        let row = |(k, n, h): (String, u64, String)| Some((hex_key(&k).ok()?, n, h));
        users.remember_access(&trust::read(&self.dir, trust::ACCESS_SEEN, row)?);
        Ok(())
    }

    fn save_access_seen(&self, users: &Users) -> Result<(), String> {
        let v: Vec<(String, u64, String)> =
            users.access_seen().into_iter().map(|(k, n, h)| (hex::encode(k), n, h)).collect();
        trust::write(&self.dir, trust::ACCESS_SEEN, &v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_accounts_core::access::new_access;
    use std::cell::RefCell;

    // records in memory, changed by the same rules the Worker runs
    struct Mem(RefCell<Vec<(Key, Access, Key)>>);

    impl Records for Mem {
        fn read(&self, id: &Key) -> Result<Read, String> {
            let v = self.0.borrow();
            let (_, a, w) = v.iter().find(|(i, _, _)| i == id).ok_or("no such record")?;
            Ok(Read { access: a.clone(), whose: *w, next: 0, unknown: vec![] })
        }
        fn change(&self, id: &Key, _: u64, op: &Value) -> Result<(), String> {
            let mut v = self.0.borrow_mut();
            let (_, a, _) = v.iter_mut().find(|(i, _, _)| i == id).ok_or("no such record")?;
            let Ok(Parsed::Op(op)) = op_from(&op.to_string()) else { return Err("bad op".into()) };
            act(a, &DAVID, &op, now(), &[]).map_err(words)
        }
    }

    const DAVID: Key = [1; 32];
    const RAVI: Key = [3; 32];
    const SAM: Key = [4; 32];
    const ID: Key = [9; 32];

    fn name_of(k: &Key) -> Option<String> {
        match k[0] {
            1 => Some("david".into()),
            3 => Some("ravi".into()),
            4 => Some("sam".into()),
            _ => None,
        }
    }

    fn person(u: &str) -> Option<Key> {
        match u {
            "david" => Some(DAVID),
            "ravi" => Some(RAVI),
            "sam" => Some(SAM),
            _ => None,
        }
    }

    fn ok(_: &Option<Zeroizing<String>>) -> Result<(), String> {
        Ok(())
    }

    fn act_json(j: Value) -> Org {
        serde_json::from_value(j).unwrap()
    }

    #[test]
    fn a_work_organisation_from_the_windows_actions() {
        let mem = Mem(RefCell::new(vec![(ID, new_access(DAVID, Kind::Work, now()), [7; 32])]));
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let run = |j: Value| change(&act_json(j), &mem, &DAVID, &names, &ok);
        run(json!({ "do": "add", "id": id, "username": "sam", "role": "member" })).unwrap();
        run(json!({ "do": "add", "id": id, "username": "ravi", "rung": "write", "at": { "service": "git" } })).unwrap();
        // in already, nobody unknown, never oneself
        assert!(run(json!({ "do": "add", "id": id, "username": "sam", "role": "guest" })).unwrap_err().contains("in already"));
        assert!(run(json!({ "do": "add", "id": id, "username": "nobody", "role": "guest" })).is_err());
        run(json!({ "do": "addTeam", "id": id, "name": "Design", "people": ["sam"], "rung": "write", "at": { "service": "files" } })).unwrap();
        assert!(run(json!({ "do": "addTeam", "id": id, "name": "Ops", "people": ["david"] })).is_err());

        let a = mem.read(&ID).unwrap().access;
        let v = view(&ID, "acme", &a, &DAVID, &names);
        assert_eq!(v["title"], "acme");
        assert_eq!(v["role"], "owner");
        let people = v["people"].as_array().unwrap();
        assert_eq!(people.iter().map(|p| p["username"].as_str().unwrap()).collect::<Vec<_>>(), ["david", "sam", "ravi"]);
        assert_eq!(people[0]["canRemove"], false);
        assert_eq!(people[2]["summary"], "Git · Write");
        assert_eq!(people[2]["grants"][0]["place"], "All of acme's Git");
        assert_eq!(people[1]["teams"], json!(["Design"]));
        assert_eq!(v["teams"][0]["summary"], "Files · Write");
        assert_eq!(v["can"]["roles"], json!(["guest", "member", "admin", "owner"]));

        // ravi sees his grant and nobody else
        let r = view(&ID, "acme", &a, &RAVI, &names);
        assert_eq!(r["grantsOnly"], true);
        assert_eq!(r["sections"], json!(["git"]));
        assert!(r["people"].as_array().unwrap().is_empty() && r["teams"].as_array().unwrap().is_empty());
        assert_eq!(r["mine"][0]["label"], "Git");
        // sam, a member: sees people, changes nothing
        let s = view(&ID, "acme", &a, &SAM, &names);
        assert!(s["people"].as_array().unwrap().iter().all(|p| p["canRemove"] == false && p["canChange"] == false));
        assert_eq!(s["can"]["teams"], false);

        // a role for ravi, then out
        let ravi = hex::encode(RAVI);
        run(json!({ "do": "setRole", "id": id, "person": ravi, "role": "guest" })).unwrap();
        assert_eq!(role_of(&mem.read(&ID).unwrap().access, &RAVI), Some(Role::Guest));
        run(json!({ "do": "remove", "id": id, "person": ravi })).unwrap();
        assert!(!belongs(&mem.read(&ID).unwrap().access, &RAVI));
        run(json!({ "do": "configure", "id": id, "storage": "shared", "leaving": "go" })).unwrap();
        let st = mem.read(&ID).unwrap().access.org.settings;
        assert_eq!((st.storage, st.leaving, st.removers), (StorageMode::Shared, Leaving::Go, Removers::OwnersAndAdmins));
    }

    #[test]
    fn asking_again_comes_before_anything_is_sent() {
        let mem = Mem(RefCell::new(vec![(ID, new_access(DAVID, Kind::Family, now()), [7; 32])]));
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let no = |_: &Option<Zeroizing<String>>| Err("wrong PIN".to_string());
        let run = |j: Value| change(&act_json(j), &mem, &DAVID, &names, &no);
        assert!(run(json!({ "do": "add", "id": id, "username": "sam", "role": "member" })).is_err());
        assert!(run(json!({ "do": "grant", "id": id, "who": { "person": hex::encode(SAM) }, "rung": "read", "at": "everything" })).is_err());
        assert!(!belongs(&mem.read(&ID).unwrap().access, &SAM));
        // a family: titled by its name, storage shared, a leaver's things go
        let v = view(&ID, "ourfamily", &mem.read(&ID).unwrap().access, &DAVID, &names);
        assert_eq!((v["title"].as_str(), v["settings"]["storage"].as_str(), v["settings"]["leaving"].as_str()), (Some("ourfamily"), Some("shared"), Some("go")));
    }

    // acme with sam a member, ravi with a Git grant, and a team with sam in it
    fn acme() -> Mem {
        let mem = Mem(RefCell::new(vec![(ID, new_access(DAVID, Kind::Work, now()), [7; 32])]));
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        for j in [
            json!({ "do": "add", "id": id, "username": "sam", "role": "member" }),
            json!({ "do": "add", "id": id, "username": "ravi", "rung": "write", "at": { "service": "git" } }),
            json!({ "do": "addTeam", "id": id, "name": "Design", "people": ["sam"], "rung": "read", "at": { "service": "files" } }),
        ] {
            change(&act_json(j), &mem, &DAVID, &names, &ok).unwrap();
        }
        mem
    }

    #[test]
    fn every_change_to_who_reaches_what_asks_again() {
        let mem = acme();
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let (sam, ravi) = (hex::encode(SAM), hex::encode(RAVI));
        let no = |_: &Option<Zeroizing<String>>| Err("wrong PIN".to_string());
        let before = format!("{:?}", mem.read(&ID).unwrap().access);
        for j in [
            // a grants-only person given a role, up to owner; a hand-over; a demotion
            json!({ "do": "setRole", "id": id, "person": ravi, "role": "owner" }),
            json!({ "do": "setRole", "id": id, "person": sam, "role": "owner" }),
            json!({ "do": "setRole", "id": id, "person": sam, "role": "guest" }),
            // a team's grant; more for someone already in
            json!({ "do": "grant", "id": id, "who": { "team": 0 }, "rung": "manage", "at": "everything" }),
            json!({ "do": "grant", "id": id, "who": { "person": sam }, "rung": "manage", "at": "everything" }),
            // take-backs
            json!({ "do": "ungrant", "id": id, "who": { "person": ravi }, "at": { "service": "git" } }),
            json!({ "do": "dropTeam", "id": id, "team": 0 }),
            json!({ "do": "part", "id": id, "team": 0, "person": sam }),
            json!({ "do": "editTeam", "id": id, "team": 0, "part": [sam] }),
        ] {
            assert_eq!(change(&act_json(j.clone()), &mem, &DAVID, &names, &no).unwrap_err(), "wrong PIN", "{j}");
        }
        assert_eq!(format!("{:?}", mem.read(&ID).unwrap().access), before, "nothing was sent");
        // settings and leaving are not about who reaches what
        change(&act_json(json!({ "do": "configure", "id": id, "storage": "shared", "leaving": "go" })), &mem, &DAVID, &names, &no).unwrap();
    }

    #[test]
    fn the_worker_takes_every_app_that_can_be_hidden() {
        assert_eq!(commonty_app_core::org::HIDEABLE, commonty_accounts_worker::orgs::HIDEABLE);
    }

    #[test]
    fn only_who_manages_acme_hides_its_apps() {
        let mem = acme();
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let hide = |me: &Key, apps: Value| change(&act_json(json!({ "do": "hide", "id": id, "apps": apps })), &mem, me, &names, &ok);
        // ravi writes to Git by a grant, sam is a member: neither hides anything
        assert!(hide(&RAVI, json!(["git"])).is_err());
        assert!(hide(&SAM, json!(["git"])).is_err());
        assert_eq!(mem.read(&ID).unwrap().access.org.settings.hidden, 0);
        assert_eq!(view(&ID, "acme", &mem.read(&ID).unwrap().access, &SAM, &names)["can"]["hide"], false);
        hide(&DAVID, json!(["git", "photos"])).unwrap();
        let a = mem.read(&ID).unwrap().access;
        assert_eq!(summary_view(&ID, "acme", &a, &SAM, false)["hidden"], json!(["photos", "git"]));
        assert_eq!(summary_view(&ID, "acme", &a, &DAVID, true)["canHide"], true);
        hide(&DAVID, json!(["git", "pages"])).unwrap();
        assert_eq!(summary_view(&ID, "acme", &mem.read(&ID).unwrap().access, &SAM, false)["hidden"], json!(["git", "pages"]));
        hide(&DAVID, json!(["git", "photos"])).unwrap();
        // the other settings leave them hidden
        change(&act_json(json!({ "do": "configure", "id": id, "storage": "owners", "leaving": "stay" })), &mem, &DAVID, &names, &ok).unwrap();
        assert_eq!(mem.read(&ID).unwrap().access.org.settings.hidden, 0b110);
        hide(&DAVID, json!([])).unwrap();
        assert_eq!(mem.read(&ID).unwrap().access.org.settings.hidden, 0);
    }

    // acme's changes as they were sent, read back as from the users Worker
    struct Written(Mem, std::cell::RefCell<Vec<String>>);

    impl Records for Written {
        fn read(&self, id: &Key) -> Result<Read, String> {
            Ok(Read { unknown: unknown_hidden(self.1.borrow().iter().map(String::as_str)), ..self.0.read(id)? })
        }
        fn change(&self, id: &Key, i: u64, op: &Value) -> Result<(), String> {
            self.0.change(id, i, op)?;
            self.1.borrow_mut().push(op.to_string());
            Ok(())
        }
    }

    #[test]
    fn hiding_an_app_keeps_what_a_newer_app_hid() {
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let acme = Written(acme(), Default::default());
        acme.change(&ID, 0, &json!({ "do": "hide", "apps": ["git"], "more": ["pages", "chess", "go"] })).unwrap();
        let last = || serde_json::from_str::<Value>(acme.1.borrow().last().unwrap()).unwrap();
        let shown = || summary_view(&ID, "acme", &acme.read(&ID).unwrap().access, &SAM, false)["hidden"].clone();
        let hide = |apps: Value| change(&act_json(json!({ "do": "hide", "id": id, "apps": apps })), &acme, &DAVID, &names, &ok).unwrap();
        assert_eq!(shown(), json!(["git", "pages"]), "the unknown words are not shown");
        // another app, with Pages as it was
        hide(json!(["git", "pages", "photos"]));
        assert_eq!(last(), json!({ "do": "hide", "apps": ["git", "photos"], "more": ["pages", "chess", "go"] }));
        // another kind of change between the two
        change(&act_json(json!({ "do": "configure", "id": id, "storage": "owners", "leaving": "stay" })), &acme, &DAVID, &names, &ok).unwrap();
        // Pages shown again, then everything
        hide(json!(["git"]));
        assert_eq!(last(), json!({ "do": "hide", "apps": ["git"], "more": ["chess", "go"] }));
        hide(json!([]));
        assert_eq!((last()["more"].clone(), shown()), (json!(["chess", "go"]), json!([])));
    }

    #[test]
    fn a_team_changed_at_once() {
        let mem = acme();
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let j = json!({ "do": "editTeam", "id": id, "team": 0, "join": ["ravi"], "part": [hex::encode(SAM)],
            "ungrant": { "service": "files" }, "rung": "write", "at": { "service": "git" } });
        change(&act_json(j), &mem, &DAVID, &names, &ok).unwrap();
        let a = mem.read(&ID).unwrap().access;
        assert_eq!(a.teams[0].people, vec![RAVI]);
        let g: Vec<_> = a.grants.iter().filter(|g| matches!(g.who, AWho::Team(0))).collect();
        assert_eq!((g.len(), g[0].at, g[0].rung), (1, Where::Service(Service::Git), Rung::Write));
    }

    // a Worker where someone else's change takes the place first, `n` times
    struct Busy(Mem, std::cell::Cell<u32>);

    impl Records for Busy {
        fn read(&self, id: &Key) -> Result<Read, String> {
            self.0.read(id)
        }
        fn change(&self, id: &Key, i: u64, op: &Value) -> Result<(), String> {
            if self.1.get() > 0 {
                self.1.set(self.1.get() - 1);
                return Err("the users service refused (409): refused: Index".into());
            }
            self.0.change(id, i, op)
        }
    }

    #[test]
    fn a_place_taken_first_is_tried_again() {
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let take_back = json!({ "do": "ungrant", "id": id, "who": { "person": hex::encode(RAVI) }, "at": { "service": "git" } });
        let busy = Busy(acme(), std::cell::Cell::new(3));
        change(&act_json(take_back.clone()), &busy, &DAVID, &names, &ok).unwrap();
        assert!(!belongs(&busy.0.read(&ID).unwrap().access, &RAVI));
        // a few times, not for ever
        let busy = Busy(acme(), std::cell::Cell::new(100));
        assert!(change(&act_json(take_back), &busy, &DAVID, &names, &ok).unwrap_err().contains("Index"));
    }

    // the first send loses its place to another device's change, made here
    struct Racing(Mem, std::cell::Cell<Option<Value>>);

    impl Records for Racing {
        fn read(&self, id: &Key) -> Result<Read, String> {
            self.0.read(id)
        }
        fn change(&self, id: &Key, i: u64, op: &Value) -> Result<(), String> {
            if let Some(other) = self.1.take() {
                self.0.change(id, i, &other)?;
                return Err("the users service refused (409): refused: Index".into());
            }
            self.0.change(id, i, op)
        }
    }

    #[test]
    fn a_change_whose_meaning_moved_is_not_sent_again() {
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        // ravi has grants only: a role for him is an add; meanwhile someone
        // makes him a guest, so the same action now means another change
        let racing = Racing(acme(), std::cell::Cell::new(Some(json!({ "do": "add", "key": hex::encode(RAVI), "role": "guest" }))));
        let set = json!({ "do": "setRole", "id": id, "person": hex::encode(RAVI), "role": "member" });
        assert!(change(&act_json(set), &racing, &DAVID, &names, &ok).unwrap_err().contains("changed meanwhile"));
        assert_eq!(role_of(&racing.0.read(&ID).unwrap().access, &RAVI), Some(Role::Guest));
        // an answer that only mentions Index is not taken for a lost place
        assert!(!lost_place("the users service refused (409): refused: NoIndexHere"));
        assert!(lost_place("the users service refused (409): refused: Index"));
    }

    #[test]
    fn an_organisation_keeps_the_record_first_seen() {
        let mut pins = Pins::new();
        pin(&mut pins, &[7; 32], &ID).unwrap();
        pin(&mut pins, &[7; 32], &ID).unwrap();
        assert!(pin(&mut pins, &[7; 32], &[8; 32]).unwrap_err().contains("not to be trusted"));
        pin(&mut pins, &[6; 32], &[8; 32]).unwrap();
        assert_eq!(pins.get(&[7; 32]), Some(&ID));
    }

    #[test]
    fn a_role_is_never_given_to_someone_not_in_it() {
        let mem = Mem(RefCell::new(vec![(ID, new_access(DAVID, Kind::Work, now()), [7; 32])]));
        let names = Names { name_of: &name_of, person: &person };
        let id = hex::encode(ID);
        let e = change(&act_json(json!({ "do": "setRole", "id": id, "person": hex::encode(SAM), "role": "member" })), &mem, &DAVID, &names, &ok)
            .unwrap_err();
        assert!(e.contains("add them instead"), "{e}");
        assert!(!belongs(&mem.read(&ID).unwrap().access, &SAM));
    }

    #[test]
    fn spaces_are_ones_own_then_each_organisation() {
        let a = new_access(DAVID, Kind::Work, now());
        let acme = summary_view(&ID, "acme", &a, &DAVID, true);
        let id = hex::encode(ID);
        let s = spaces("david", &[acme], Some(&id));
        assert_eq!(s["current"], id);
        assert_eq!(s["spaces"][0]["kind"], "person");
        assert_eq!(s["spaces"][0]["sections"], json!(["files", "git", "photos", "movies", "music"]));
        assert_eq!(s["spaces"][1]["title"], "acme");
        // a remembered space one no longer belongs to: one's own
        assert_eq!(spaces("david", &[], Some(&id))["current"], Value::Null);
        // families before the rest
        let fam = summary_view(&[8; 32], "ourfamily", &new_access(DAVID, Kind::Family, now()), &DAVID, true);
        let s = spaces("david", &[summary_view(&ID, "acme", &a, &DAVID, true), fam], None);
        assert_eq!(s["spaces"].as_array().unwrap().iter().map(|x| x["title"].as_str().unwrap()).collect::<Vec<_>>(), ["david", "ourfamily", "acme"]);
    }

    #[test]
    fn every_change_is_one_the_worker_parses() {
        let k = hex::encode([5u8; 32]);
        for j in [
            json!({ "do": "add", "key": k, "role": "member" }),
            json!({ "do": "grant", "who": { "person": k }, "rung": "write", "at": at_json(&At::Thing("git".into(), k.clone())) }),
            json!({ "do": "ungrant", "who": who_of(&Who::Team(2)), "at": at_json(&At::Service("photos".into())) }),
            json!({ "do": "configure", "storage": "owners", "leaving": "stay", "removers": removers_name(Removers::Owners) }),
            json!({ "do": "join", "team": 1, "key": k }),
        ] {
            assert!(matches!(op_from(&j.to_string()), Ok(Parsed::Op(_))), "{j}");
        }
    }
}
