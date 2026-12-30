//! The walk's organisations (walk.rs): real access records in memory, made
//! and changed by the same rules the users Worker runs, and shown through
//! the same views and changes as the app's own (org.rs). The walk's account
//! is david: owner of acme (work) and of a family, with grants only at studio.
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_accounts::access::Invited;
use commonty_accounts_worker::invited::{Invitation, Said};
use commonty_app_org::org::{ask_first, change, invitation_view, with_invited, spaces, summary_view, view, Names, Read, Records};
use commonty_accounts_core::access::{act, belongs, new_access, Access, Grant, Kind, Op, Rung, Service, Where, Who};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::org::Role;
use commonty_accounts_worker::orgs::{op_from, Parsed};
use commonty_app_core::org::Org;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;

const DAVID: Key = [1; 32];
const LINGYUN: Key = [2; 32];
const SAM: Key = [3; 32];
const RAVI: Key = [4; 32];
const TOM: Key = [5; 32];
const MIRA: Key = [6; 32];

struct World {
    // (record, its rules' fold, whose)
    records: Vec<(Key, Access, Key)>,
    // (account, name, a person)
    names: Vec<(Key, String, bool)>,
    made: u8,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn did(a: &mut Access, by: Key, op: Op) {
    act(a, &by, &op, now(), &[]).expect("the walk's organisations follow the rules");
}

fn grant(who: Who, rung: Rung, at: Where) -> Op {
    Op::Grant(Grant { who, rung, at })
}

fn made() -> World {
    let docs = Where::Thing(Service::Git, [0xd0; 32]);
    let design = Where::Thing(Service::Files, [0xd1; 32]);
    let mut acme = new_access(DAVID, Kind::Work, now());
    did(&mut acme, DAVID, Op::Add(LINGYUN, Role::Admin));
    did(&mut acme, DAVID, Op::Add(SAM, Role::Member));
    did(&mut acme, DAVID, Op::AddTeam(b"Design".to_vec()));
    did(&mut acme, DAVID, grant(Who::Team(0), Rung::Write, design));
    did(&mut acme, DAVID, Op::Join(0, LINGYUN));
    did(&mut acme, DAVID, Op::Join(0, SAM));
    // a team david is in, granted by an admin before he joined
    did(&mut acme, LINGYUN, Op::AddTeam(b"Ops".to_vec()));
    did(&mut acme, LINGYUN, grant(Who::Team(1), Rung::Manage, Where::Service(Service::Git)));
    did(&mut acme, LINGYUN, Op::Join(1, DAVID));
    did(&mut acme, DAVID, grant(Who::Person(RAVI), Rung::Write, Where::Service(Service::Git)));
    did(&mut acme, DAVID, grant(Who::Person(RAVI), Rung::Comment, docs));

    let mut family = new_access(DAVID, Kind::Family, now());
    did(&mut family, DAVID, Op::Add(LINGYUN, Role::Owner));
    did(&mut family, DAVID, Op::Add(SAM, Role::Member));
    did(&mut family, DAVID, Op::AddTeam(b"Parents".to_vec()));
    did(&mut family, DAVID, grant(Who::Team(0), Rung::Manage, Where::Service(Service::Photos)));
    did(&mut family, LINGYUN, Op::Join(0, DAVID));
    did(&mut family, DAVID, Op::Join(0, LINGYUN));

    // david with grants only: a contractor on studio's Git
    let mut studio = new_access(MIRA, Kind::Work, now());
    did(&mut studio, MIRA, grant(Who::Person(DAVID), Rung::Write, Where::Service(Service::Git)));

    let name = |k: Key, n: &str, person: bool| (k, n.to_string(), person);
    World {
        records: vec![([0xb1; 32], acme, [0xa1; 32]), ([0xb2; 32], family, [0xa2; 32]), ([0xb3; 32], studio, [0xa3; 32])],
        names: vec![
            name(DAVID, "david", true),
            name(LINGYUN, "lingyun", true),
            name(SAM, "sam", true),
            name(RAVI, "ravi", true),
            name(TOM, "tom", true),
            name(MIRA, "mira", true),
            name([0xa1; 32], "acme", false),
            name([0xa2; 32], "ourfamily", false),
            name([0xa3; 32], "studio", false),
        ],
        made: 0,
    }
}

fn with<T>(f: impl FnOnce(&mut World) -> T) -> T {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    f(w.get_or_insert_with(made))
}

struct Mem;

impl Records for Mem {
    fn read(&self, id: &Key) -> Result<Read, String> {
        with(|w| {
            let (_, a, whose) = w.records.iter().find(|(i, _, _)| i == id).ok_or("no such record")?;
            Ok(Read { access: a.clone(), whose: *whose, next: 0, unknown: vec![] })
        })
    }
    fn change(&self, id: &Key, _: u64, op: &Value) -> Result<(), String> {
        let Ok(Parsed::Op(op)) = op_from(&op.to_string()) else {
            return Err("not a change the users service takes".into());
        };
        with(|w| {
            let (_, a, _) = w.records.iter_mut().find(|(i, _, _)| i == id).ok_or("no such record")?;
            act(a, &DAVID, &op, now(), &[]).map_err(|r| format!("{r:?}"))
        })
    }
    fn invites(&self) -> Result<bool, String> {
        Ok(INVITES.load(SeqCst))
    }
    fn invite(&self, id: &Key, _: u64, person: &Key, op: &Value) -> Result<(), String> {
        let i = invitation(*id, *id, *person, DAVID, op);
        WAITS.lock().unwrap_or_else(|e| e.into_inner()).push(i);
        Ok(())
    }
    fn invited(&self, id: &Key) -> Result<Vec<Invited>, String> {
        Ok(WAITS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|i| i.record == *id && i.person != DAVID).cloned().collect())
    }
    fn withdraw(&self, i: &Invited) -> Result<(), String> {
        WAITS.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x != i);
        Ok(())
    }
}

// a users service with invitations, and those that wait
static INVITES: AtomicBool = AtomicBool::new(false);
static WAITS: Mutex<Vec<Invited>> = Mutex::new(Vec::new());

fn invitation(record: Key, whose: Key, person: Key, account: Key, op: &Value) -> Invited {
    let said = Said { by: String::new(), at: 0, signature: "a7".into() };
    Invited { record, whose, kind: "work".into(), person, what: Invitation { op: op.to_string(), account: hex::encode(account), said, since: 0, at: now(), yes: None } }
}

fn name_of(k: &Key) -> Option<String> {
    with(|w| w.names.iter().find(|(x, _, _)| x == k).map(|(_, n, _)| n.clone()))
}

fn person(u: &str) -> Option<Key> {
    with(|w| w.names.iter().find(|(_, n, p)| *p && n == u).map(|(k, _, _)| *k))
}

fn shown(id: &Key) -> Result<Value, String> {
    let r = Mem.read(id)?;
    let names = Names { name_of: &name_of, person: &person };
    Ok(with_invited(view(id, &name_of(&r.whose).unwrap_or_default(), &r.access, &DAVID, &names), &Mem, id, &names))
}

static ADDED: AtomicBool = AtomicBool::new(false);
pub(crate) static ACCEPTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn set(value: &Value) {
    if let Some(on) = value["orgAdded"].as_bool() { ADDED.store(on, SeqCst); }
    if let Some(on) = value["orgInvites"].as_bool() { INVITES.store(on, SeqCst); }
    // lingyun invites david to theirs, which is in nobody's list yet
    if value["orgInvited"] == true {
        let op = json!({ "do": "add", "key": hex::encode(DAVID), "role": "member" });
        WAITS.lock().unwrap_or_else(|e| e.into_inner()).push(invitation([0xa7; 32], [0xa8; 32], DAVID, LINGYUN, &op));
    }
    // a person in no family and no organisation yet, and back again
    if let Some(on) = value["orgNone"].as_bool() {
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if on && kept.is_none() {
            let none = World { records: vec![], ..made() };
            *kept = Some(with(|w| std::mem::replace(w, none)));
        } else if !on {
            if let Some(was) = kept.take() { with(|w| *w = was); }
        }
    }
}
static KEPT: Mutex<Option<World>> = Mutex::new(None);

// its tests take turns: there is one of it
#[cfg(test)]
pub(crate) static ONE: Mutex<()> = Mutex::new(());

/// Who is in a space, by their account's key, with their name and role: what
/// the walk's Projects shares a team by
pub(crate) fn people_of(space: &str) -> Vec<(String, String, String)> {
    let Some(v) = commonty_accounts::users::hex32(space).ok().and_then(|id| shown(&id).ok()) else { return vec![] };
    let s = |p: &Value, k: &str| p[k].as_str().unwrap_or_default().to_string();
    v["people"].as_array().into_iter().flatten().filter(|p| p["role"].is_string()).map(|p| (s(p, "key"), s(p, "username"), s(p, "role"))).collect()
}

/// The `org` command, answered from the walk's organisations; `needs_pin`:
/// asking again wants the device PIN typed, as the walk's key store does
pub(crate) fn org(action: Value, needs_pin: bool) -> Result<Value, String> {
    let a: Org = serde_json::from_value(action).map_err(|e| format!("not an organisation action: {e}"))?;
    a.check()?;
    match &a {
        Org::List => { let mut l = json!(with(|w| w
            .records
            .iter()
            .filter(|(_, a, _)| belongs(a, &DAVID))
            .map(|(id, a, whose)| {
                let name = w.names.iter().find(|(k, _, _)| k == whose).map(|(_, n, _)| n.clone()).unwrap_or_default();
                // acme is another's, who added david, once the walk says so (`orgAdded`)
                summary_view(id, &name, a, &DAVID, name != "acme" || !ADDED.load(SeqCst))
            })
            .collect::<Vec<_>>()));
            ask_first(&mut l, &|_| ACCEPTED.load(SeqCst));
            Ok(l)
        }
        Org::Read { id } => shown(&commonty_accounts::users::hex32(id)?),
        Org::Spaces => {
            let orgs = org(json!({ "do": "list" }), needs_pin)?;
            let mut s = spaces("david", orgs.as_array().map(Vec::as_slice).unwrap_or_default(), None);
            ask_first(&mut s, &|_| ACCEPTED.load(SeqCst));
            s["invited"] = WAITS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|i| i.person == DAVID)
                .map(|i| invitation_view(i, "workshop", name_of(&LINGYUN))).collect();
            Ok(s)
        }
        Org::Answer { shown, yes, .. } => {
            let mut all = WAITS.lock().unwrap_or_else(|e| e.into_inner());
            if !all.iter().any(|i| i.person == DAVID && i.what.said.signature == *shown) {
                return Err("that is not the invitation the page showed".into());
            }
            if *yes {
                for i in all.iter_mut().filter(|i| i.person == DAVID) { i.what.yes = Some(i.what.said.clone()); }
            } else {
                all.retain(|i| i.person != DAVID);
            }
            Ok(Value::Null)
        }
        Org::Found { name, kind } => {
            if with(|w| w.names.iter().any(|(_, n, _)| n == name)) {
                return Err("that name is taken".into());
            }
            let id = with(|w| {
                w.made += 1;
                let (id, whose) = ([0xc0 + w.made; 32], [0xe0 + w.made; 32]);
                let kind = if kind == "family" { Kind::Family } else { Kind::Work };
                w.records.push((id, new_access(DAVID, kind, now()), whose));
                w.names.push((whose, name.clone(), false));
                id
            });
            shown(&id)
        }
        _ => {
            let names = Names { name_of: &name_of, person: &person };
            let again = |pin: &Option<zeroize::Zeroizing<String>>| {
                if needs_pin && pin.as_ref().is_none_or(|p| p.is_empty()) {
                    return Err("type the device PIN".to_string());
                }
                Ok(())
            };
            let id = change(&a, &Mem, &DAVID, &names, &again)?;
            shown(&id)
        }
    }
}

/// The walk's steps through the Organisations tab, an organisation's page, a person's page, adding
/// a person and a grant, a team made and removed, the settings, a family,
/// grants only, founding one, and the spaces (walk.rs puts them before Locked)
#[cfg(not(target_os = "android"))]
pub(crate) const DESKTOP: &[(&str, &str, &str)] = &[
    // one somebody else added david to: Home says it waits, Settings asks, and a yes ends both
    ("OrgAdded", "__w.world({ orgAdded: true }).then(() => import('./space.js')).then((m) => m.loadSpaces()).then(() => __w.click('c-header .home'))",
     "=[...document.querySelectorAll('.home-page .home-check')].some((n) => n.textContent.includes('You were added to acme.'))"),
    ("OrgAsked", "__w.click('.home-page .home-check button', 'Answer')",
     "=(() => { const s = [...document.querySelectorAll('.org-list .sect')][0]; return s?.querySelector('h2').textContent === 'Invitations' && [...s.querySelectorAll('c-row .title .text')].map((t) => t.textContent).join() === 'acme' && [...s.querySelectorAll('.act')].map((b) => b.textContent).join() === 'Accept,Leave' && [...s.querySelectorAll('c-row')].every((r) => r.scrollWidth <= r.clientWidth); })()"),
    ("OrgAccepted", "__w.click('.org-list .sect .act', 'Accept')",
     "=document.querySelectorAll('.org-list .sect').length > 0 && ![...document.querySelectorAll('.org-list h2')].some((h) => h.textContent === 'Invitations')"),
    ("OrgAcceptedHome", "__w.click('c-header .home')", "=document.querySelector('.home-page') && !document.querySelector('.home-page').textContent.includes('You were added to')"),
    // one lingyun invites david to: on Home, answered in Settings, and said yes
    // to it waits to be taken in; a no ends it
    ("OrgInvited", "__w.world({ orgInvited: true }).then(() => import('./space.js')).then((m) => m.loadSpaces())",
     "=[...document.querySelectorAll('.home-page .home-check')].some((n) => n.textContent.includes('lingyun invites you to workshop.'))"),
    ("OrgInvitation", "__w.click('.home-page .home-check button', 'Answer')",
     "=(() => { const s = document.querySelector('.org-list .sect'); return s?.querySelector('h2').textContent === 'Invitations' && s.querySelector('c-row .title .text').textContent === 'workshop' && s.textContent.includes('From lingyun') && [...s.querySelectorAll('.act')].map((b) => b.textContent).join() === 'Accept,Decline' && ![...document.querySelectorAll('.org-list .sect')].slice(1).some((x) => x.textContent.includes('workshop')); })()"),
    ("OrgInvitationAccepted", "__w.click('.org-list .sect .act', 'Accept')",
     "=(() => { const s = document.querySelector('.org-list .sect'); return s?.textContent.includes('Accepted') && s.textContent.includes('You are in once lingyun is online') && [...s.querySelectorAll('.act')].map((b) => b.textContent).join() === 'Decline'; })()"),
    ("OrgInvitationDeclined", "__w.click('.org-list .sect .act', 'Decline'); setTimeout(() => document.querySelector('.org-list .sect .act.danger').click(), 300)",
     "=document.querySelectorAll('.org-list .sect').length > 0 && ![...document.querySelectorAll('.org-list h2')].some((h) => h.textContent === 'Invitations')"),
    ("OrgInvitationHome", "__w.click('c-header .home')", "=document.querySelector('.home-page') && !document.querySelector('.home-page').textContent.includes('invites you to')"),
    ("OrgList", "__w.menu('Settings'); setTimeout(() => __w.click('c-sidenav button', 'Organisations'), 400)",
     "=[...document.querySelectorAll('.org-list c-row .title .text')].map((t) => t.textContent).join() === 'ourfamily,acme,studio' && document.querySelectorAll('.org-list h2').length === 2"),
    ("OrgAcme", "[...document.querySelectorAll('.org-list c-row')].find((r) => r.querySelector('.title .text')?.textContent === 'acme').querySelector('.act').click()",
     "=document.querySelectorAll('.org-tab .sect')[0]?.querySelectorAll('c-row').length === 4 && document.querySelectorAll('.org-tab c-choice').length === 1 && !/Go with them|things/.test(document.querySelector('.org-tab').textContent)"),
    ("OrgPerson", "[...document.querySelectorAll('.org-tab c-row')].find((r) => r.querySelector('.title .text')?.textContent === 'ravi').querySelector('.act').click()",
     "=document.querySelectorAll('.org-tab c-choice .opt').length === 5 && document.querySelectorAll('.org-tab .sect')[1]?.querySelectorAll('c-row').length === 2"),
    ("OrgTakeBack", "[...document.querySelectorAll('.org-tab .sect')[1].querySelectorAll('c-row .act')].find((b) => b.textContent === 'Remove').click()", ".org-tab c-row .ask"),
    ("OrgTakenBack", "__w.type('.org-tab c-row #again input', '123456'); document.querySelector('.org-tab c-row .act.danger').click()",
     "=document.querySelectorAll('.org-tab .sect')[1]?.querySelectorAll('c-row').length === 1"),
    ("OrgRole", "__w.click('.org-tab c-choice .opt', 'Guest')", ".org-ask:not([hidden]) c-pin#again"),
    ("OrgRoleSet", "__w.type('.org-ask #again input', '123456'); __w.click('.org-ask c-button button', 'Make ravi a guest')",
     "=document.querySelector('.org-ask[hidden]') && document.querySelector('.org-tab c-choice .opt.on')?.textContent.startsWith('Guest')"),
    ("OrgAddGrant", "__w.click('c-button button', 'Add a grant')", "=document.querySelector('.org-flow h1')?.textContent === 'Add a grant for ravi'"),
    ("OrgGrantAdded", "__w.click('.org-flow c-choice .opt', 'Files'); __w.click('.org-flow c-choice .opt', 'Read'); __w.type('#again input', '123456'); __w.click('.org-flow c-button button', 'Save')",
     "=document.querySelectorAll('.org-tab .sect')[1]?.querySelectorAll('c-row').length === 2"),
    ("OrgAddPerson", "__w.click('c-settings .to button'); setTimeout(() => __w.click('c-button button', 'Add a person'), 400)", "c-field#org-username"),
    // friends are offered before anything is typed; sam, a friend too, is in it already
    ("OrgOffers", "", "=[...document.querySelectorAll('.org-flow .people-offers .pname')].map((n) => n.textContent).join() === 'cleo'"),
    // a users service with invitations: tom is invited, and in nothing yet
    ("OrgPersonInvited", "__w.world({ orgInvites: true }).then(() => { __w.type('#org-username input', 'tom'); __w.click('.org-flow c-choice .opt', 'Everything'); setTimeout(() => { __w.click('.org-flow c-choice .opt', 'Member'); __w.type('#again input', '123456'); __w.click('.org-flow c-button button', 'Add'); }, 300); })",
     "=(() => { const r = [...document.querySelectorAll('.org-tab c-row')].find((x) => x.querySelector('.title .text')?.textContent === 'tom'); return r?.textContent.includes('Invited') && r.textContent.includes('Member') && [...r.querySelectorAll('.act')].map((b) => b.textContent).join() === 'Withdraw'; })()"),
    ("OrgInviteWithdrawn", "(() => { const r = () => [...document.querySelectorAll('.org-tab c-row')].find((x) => x.querySelector('.title .text')?.textContent === 'tom'); r().querySelector('.act').click(); setTimeout(() => r().querySelector('.act.danger').click(), 300); })()",
     "=document.querySelector('.org-tab c-row') && ![...document.querySelectorAll('.org-tab c-row .title .text')].some((t) => t.textContent === 'tom')"),
    ("OrgAddAgain", "__w.world({ orgInvites: false }).then(() => __w.click('c-button button', 'Add a person'))", "c-field#org-username"),
    ("OrgPersonAdded", "__w.type('#org-username input', 'tom'); __w.click('.org-flow c-choice .opt', 'Everything'); setTimeout(() => { __w.click('.org-flow c-choice .opt', 'Member'); __w.type('#again input', '123456'); __w.click('.org-flow c-button button', 'Add'); }, 300)",
     "=[...document.querySelectorAll('.org-tab c-row .title .text')].some((t) => t.textContent === 'tom')"),
    ("OrgNewTeam", "__w.click('c-button button', 'New team')", "c-field#team-name"),
    ("OrgTeamMade", "(() => { __w.type('#team-name input', 'Web'); const i = document.querySelector('c-chips input'); i.value = 'tom'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); __w.click('.org-flow c-choice .opt', 'Files'); __w.click('.org-flow c-choice .opt', 'Read'); __w.type('#again input', '123456'); __w.click('.org-flow c-button button', 'Create team'); })()",
     "=[...document.querySelectorAll('.org-tab c-row .title .text')].some((t) => t.textContent === 'Web')"),
    ("OrgTeamDrop", "[...document.querySelectorAll('.org-tab c-row')].find((r) => r.querySelector('.title .text')?.textContent === 'Web').querySelectorAll('.act')[1].click()", ".org-tab c-row .ask"),
    ("OrgTeamDropped", "__w.type('.org-tab c-row #again input', '123456'); document.querySelector('.org-tab c-row .act.danger').click()",
     "=document.querySelector('.org-tab') && ![...document.querySelectorAll('.org-tab c-row .title .text')].some((t) => t.textContent === 'Web')"),
    ("OrgShared", "__w.click('.org-tab c-choice .opt', 'Shared')", "=document.querySelector('.org-tab c-choice .opt.on')?.textContent.startsWith('Shared')"),
    ("OrgFamily", "__w.click('c-settings .to button', 'Organisations'); setTimeout(() => [...document.querySelectorAll('.org-list c-row')].find((r) => r.querySelector('.title .text')?.textContent === 'ourfamily').querySelector('.act').click(), 400)",
     "=document.querySelector('.org-mark.family') && [...document.querySelectorAll('.org-tab c-row .title .text')].some((t) => t.textContent === 'Shared')"),
    ("OrgFamilyChange", "[...document.querySelectorAll('.org-tab c-row')].find((r) => r.querySelector('.title .text')?.textContent === 'Shared').querySelector('.act').click()", "=document.querySelectorAll('.org-tab c-choice').length === 1 && !/Go with them|things/.test(document.querySelector('.org-tab').textContent)"),
    // a person new to the family starts as a member of everything
    ("OrgFamilyAdd", "__w.click('c-button button', 'Add a person')",
     "=[...document.querySelectorAll('.org-flow .org-set .opt.on')].filter((o) => !o.closest('c-choice').hidden).map((o) => o.querySelector('input').value).join() === 'everything,member'"),
    ("OrgGrantsOnly", "__w.click('.org-flow .back-link'); setTimeout(() => __w.click('c-settings .to button', 'Organisations'), 300); setTimeout(() => [...document.querySelectorAll('.org-list c-row')].find((r) => r.querySelector('.title .text')?.textContent === 'studio').querySelector('.act').click(), 700)",
     "=document.querySelector('.org-tab h2')?.textContent === 'Your access' && !document.querySelector('.org-tab c-choice') && document.querySelectorAll('.org-tab c-row').length === 2"),
    ("OrgFound", "__w.click('c-settings .to button', 'Organisations'); setTimeout(() => [...document.querySelectorAll('.org-list .sect')].find((x) => x.querySelector('h2').textContent === 'Organisations').querySelector('c-button button').click(), 400)", "=document.querySelector('.org-flow h1')?.textContent === 'New organisation' && document.querySelector('c-field#org-name')"),
    ("OrgFounded", "__w.type('#org-name input', 'garden-club'); __w.click('.org-flow c-button button', 'Create')",
     "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent === 'Organisations' && [...document.querySelector('.org-head')?.childNodes ?? []].some((n) => n.data === 'garden-club')"),
    // spaces (docs/design/app.md, Spaces), picked through space.js while the
    // header's switcher is held: Home, Files and Git scoped to one; Search
    // in every space, a filter narrowing it
    ("SpaceAcme", "import('./space.js').then((m) => m.pickSpace('b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1')).then(() => __w.click('c-header .home'))",
     "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === 'Files,Git,Movies,Music,Pages' && document.querySelector('.big-search input').placeholder === 'Search'"),
    ("SpaceFiles", "__w.click('.home-page .app', 'Files')", "=[...document.querySelectorAll('.fs-row .t')].map((t) => t.textContent).join() === 'Design' && !document.querySelector('.fs c-sidebar c-button button').disabled"),
    ("SpaceFolder", "[...document.querySelectorAll('.fs-row')].find((r) => r.querySelector('.t').textContent === 'Design').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))", "=[...document.querySelectorAll('.fs-row .t')].map((t) => t.textContent).join() === 'overview.txt'"),
    ("SpaceWho", "document.querySelector('.fs-row').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Who has it'), 300)", "=[...document.querySelectorAll('.fs-pane .fs-past .fact')].map((f) => f.textContent).join() === 'davidCan open and change,samCan only open'"),
    ("SpaceMenu", "document.querySelector('.fs-pane header button').click(); document.querySelector('.fs-row').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 }))",
     "=[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent).join() === 'Open,Keep on this device,Rename,Move,Move to ourfamily,Move to garden-club,Who has it,Delete' && !document.querySelector('.c-menu button:disabled')"),
    // out of it: asked first, with who reads it there
    ("SpaceAcross", "document.querySelector('.fs-row').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Move to ourfamily'), 300)",
     "=document.querySelector('.c-popup')?.textContent.includes('Move overview.txt to ourfamily?') && document.querySelector('.c-popup').textContent.includes('Can open and change: david, ann') && !document.querySelector('.c-popup .c-btn.primary').disabled"),
    ("SpaceAcrossNot", "document.querySelector('.c-popup .c-btn.quiet').click()", "=!document.querySelector('.c-popup')"),
    ("SpaceRename", "document.querySelector('.fs-row').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Rename'), 300)", "=document.querySelector('.fs-row .fs-name')?.value === 'overview.txt'"),
    ("SpaceFile", "[...document.querySelectorAll('.fs-row')].find((r) => r.querySelector('.t').textContent === 'overview.txt').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))", "=document.querySelector('.fv-page, .viewer .page')?.textContent.trim() === \"Acme's private design\""),
    ("SpaceFileBack", "__w.click('c-header .home')", ".home-page"),
    // what was deleted there, for whoever may write there
    ("SpaceTrash", "__w.click('.home-page .app', 'Files'); setTimeout(() => __w.click('.fs c-sidebar button', 'Trash'), 300)",
     "=[...document.querySelectorAll('.fs-row .t')].map((t) => t.textContent).join() === 'old plan.txt' && [...document.querySelectorAll('.fs-row button')].some((b) => b.textContent === 'Put back')"),
    ("SpaceGit", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300)",
     "=document.querySelector('.git-home .main-col .empty')?.textContent === 'No repositories yet' && Boolean(document.querySelector('.git-home .head a.gbtn'))"),
    ("SpaceSearch", "__w.click('c-header .home'); setTimeout(() => { __w.type('.big-search input', 'lake'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }, 300)",
     "=[...document.querySelectorAll('.results c-tabs button')].map((b) => b.textContent).join().startsWith('Everywhere,david,ourfamily,acme,studio') && [...document.querySelectorAll('.results .sect h2')].map((h) => h.textContent).join() === 'Mail,Games,People,Files,Photos' && document.querySelector('.results .hit .space-of')?.textContent === 'david'"),
    ("SpaceFilter", "__w.click('.results c-tabs button', 'acme')",
     "=[...document.querySelectorAll('.results .sect h2')].map((h) => h.textContent).join() === 'Files,Git' && [...document.querySelectorAll('.results .empty')].every((e) => e.textContent === 'Nothing found')"),
    ("SpaceGitOnly", "import('./space.js').then((m) => m.pickSpace('b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3b3')).then(() => __w.click('c-header .home'))", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === 'Git'"),
    // a family's music: started once, then its songs; back in the person's own space, their own
    ("SpaceMusicStart", "import('./space.js').then((m) => m.pickSpace('b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2')).then(() => import('./app.js')).then((m) => m.go('music', { view: { kind: 'home' } }))",
     "=document.querySelector('.mu-start h2')?.textContent === 'A library for everyone here' && Boolean(document.querySelector('.mu-start c-button'))"),
    ("SpaceMusicStarted", "__w.click('.mu-start c-button button')", "=!document.querySelector('.mu-start') && [...document.querySelectorAll('.mu-home .mu-card b')].some((b) => b.textContent === 'Kitchen Waltz')"),
    ("SpaceMusicLate", "", "=/no longer change the shared music/.test(document.querySelector('.mu-late')?.textContent) && /moving to Trash “Porch Light”/.test(document.querySelector('.mu-late').textContent)"),
    ("SpaceMusicLateSeen", "[...document.querySelectorAll('.mu-late c-button')].at(-1).click()", "=!document.querySelector('.mu-late').textContent"),
    ("SpaceMusicOwn", "import('./space.js').then((m) => m.pickSpace(null)).then(() => import('./app.js')).then((m) => m.go('music', { view: { kind: 'home' } }))", "=document.querySelector('.mu-home') && ![...document.querySelectorAll('.mu-home b')].some((b) => b.textContent === 'Kitchen Waltz') && document.querySelector('.mu-start h2')?.textContent !== 'A library for everyone here'"),
    // Home keeps the order HomeKeys left it in: Git moved to after Photos
    ("SpaceOwn", "import('./space.js').then((m) => m.pickSpace(null)).then(() => __w.click('c-header .home'))", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeGitAt(3)"),
    // the header's switcher (header A): a pill beside the initial, its menu
    // the person's own space, then Family, then Organisations
    ("SpaceSwitcher", "__w.click('c-header .space')", "=!document.querySelector('c-header .spaces').hidden && [...document.querySelectorAll('c-header .spaces .group')].map((g) => g.textContent).join() === 'Family,Organisations' && document.querySelector('c-header .spaces [role=menuitemradio] .sname').textContent === 'david'"),
    ("SpaceSwitched", "[...document.querySelectorAll('c-header .spaces [role=menuitemradio]')].find((b) => b.querySelector('.sname').textContent === 'acme').click()", "=document.querySelector('c-header .space .sname')?.textContent === 'acme' && document.querySelector('c-header .home span:last-child')?.textContent === 'Commonty'"),
    // The remaining desktop and phone steps visit the person's own Mail
    // and Files. Exercise the reverse switch through the header as well.
    ("SpaceSwitchedHome", "__w.click('c-header .space'); [...document.querySelectorAll('c-header .spaces [role=menuitemradio]')].find((b) => b.querySelector('.sname').textContent === 'david').click()", "=document.querySelector('c-header .space .sname')?.textContent === 'david' && [...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeGitAt(3)"),
];

/// At phone width: an organisation's page, one column (before PhoneLocked)
#[cfg(not(target_os = "android"))]
pub(crate) const PHONE: &[(&str, &str, &str)] = &[(
    "PhoneOrg",
    // from Settings' list, whichever app the steps before left open
    "__w.menu('Settings'); setTimeout(() => { __w.click('c-sidenav button', 'Organisations'); setTimeout(() => [...document.querySelectorAll('.org-list c-row')].find((r) => r.querySelector('.title .text')?.textContent === 'acme').querySelector('.act').click(), 400); }, 400)",
    "=document.querySelectorAll('.org-tab c-row').length >= 4 && [...document.querySelectorAll('.org-tab > section')].every((x) => x.getBoundingClientRect().width <= 390)",
)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_walks_organisations() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let l = org(json!({ "do": "list" }), false).unwrap();
        let titles: Vec<_> = l.as_array().unwrap().iter().map(|o| o["title"].as_str().unwrap().to_string()).collect();
        assert_eq!(titles, ["acme", "ourfamily", "studio"]);
        assert_eq!(l[2]["grantsOnly"], true);
        assert_eq!(l[2]["sections"], json!(["git"]));
        let acme = hex::encode([0xb1; 32]);
        let v = org(json!({ "do": "read", "id": acme }), false).unwrap();
        assert_eq!(v["people"].as_array().unwrap().len(), 4);
        assert_eq!(v["teams"].as_array().unwrap().len(), 2);
        let ravi = v["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap();
        assert_eq!(ravi["grants"].as_array().unwrap().len(), 2);
        // asked again: no PIN, nothing added
        assert!(org(json!({ "do": "add", "id": acme, "username": "tom", "rung": "read", "at": "everything" }), true).is_err());
    }
}
