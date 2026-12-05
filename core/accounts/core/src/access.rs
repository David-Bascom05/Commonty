// Access (docs/design/accounts.md, Access and Organisations): the one ladder
// every service checks, grants of a rung somewhere to a person or a team, and
// the key sets that follow them. An access record is the fold of its signed
// changes through `act`; the users Worker, every device and every box run the
// same fold, so nothing outside these rules is ever taken.
//
// Roles stay `org`'s (who may promote, demote, remove; never the last owner;
// ownership passing on) and give each role holder a default rung everywhere.
// Grants come on top. Keys: one set per service and one per thing that has a
// grant of its own; a set goes to everyone whose rung reaches all of it, and
// moves to a new epoch whenever someone stops reaching it.

use crate::log::{same_key, Key};
use crate::org;
use crate::org::{Org, Role, Settings};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rung {
    // see it
    Read,
    // read, discuss and organise (issues, labels, comments)
    Comment,
    // change content (push, merge, edit files)
    Write,
    // settings and sharing
    Manage,
    // delete and hand over: the owner role only
    Owner,
}

pub fn level(r: Rung) -> u8 {
    match r {
        Rung::Read => 1,
        Rung::Comment => 2,
        Rung::Write => 3,
        Rung::Manage => 4,
        Rung::Owner => 5,
    }
}

// a role's rung for everything the organisation owns
pub fn default_rung(r: Role) -> Rung {
    match r {
        Role::Owner => Rung::Owner,
        Role::Admin => Rung::Manage,
        Role::Member => Rung::Write,
        Role::Guest => Rung::Read,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Files,
    Git,
    Photos,
}

pub const SERVICES: usize = 3;

pub fn service_at(i: usize) -> Service {
    match i {
        0 => Service::Files,
        1 => Service::Git,
        _ => Service::Photos,
    }
}

pub fn same_service(a: Service, b: Service) -> bool {
    matches!(
        (a, b),
        (Service::Files, Service::Files)
            | (Service::Git, Service::Git)
            | (Service::Photos, Service::Photos)
    )
}

// a thing's id, made by its service (opaque to everyone else)
pub type Thing = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Everything,
    Service(Service),
    Thing(Service, Thing),
}

// whether `outer` reaches all of `inner`
pub fn covers(outer: &Where, inner: &Where) -> bool {
    match outer {
        Where::Everything => true,
        Where::Service(s) => match inner {
            Where::Everything => false,
            Where::Service(t) => same_service(*s, *t),
            Where::Thing(t, _) => same_service(*s, *t),
        },
        Where::Thing(s, a) => match inner {
            Where::Thing(t, b) => same_service(*s, *t) && same_key(a, b),
            _ => false,
        },
    }
}

pub fn same_where(a: &Where, b: &Where) -> bool {
    covers(a, b) && covers(b, a)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Person(Key),
    Team(u64),
}

pub fn same_who(a: &Who, b: &Who) -> bool {
    match (a, b) {
        (Who::Person(x), Who::Person(y)) => same_key(x, y),
        (Who::Team(x), Who::Team(y)) => *x == *y,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Grant {
    pub who: Who,
    pub rung: Rung,
    pub at: Where,
}

#[derive(Clone, Debug)]
pub struct Team {
    pub id: u64,
    // shown only; at most TEAM_NAME bytes, checked as text by the caller
    pub name: Vec<u8>,
    pub people: Vec<Key>,
}

// a key set: a service's, or a thing's own. A thing's set lives while a grant
// on that thing reaches someone its service's keys do not; otherwise it is kept
// only as its last epoch (not live), so an epoch is never handed out twice
#[derive(Clone, Copy, Debug)]
pub struct KeySet {
    pub at: Where,
    pub epoch: u64,
    pub live: bool,
}

// how many thing key sets an account has had made: each pays for its own
#[derive(Clone, Copy, Debug)]
pub struct Made {
    pub by: Key,
    pub sets: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    // the title and the starting settings: Family, Work, or a person's own
    Family,
    Work,
    Personal,
}

#[derive(Clone, Debug)]
pub struct Access {
    pub kind: Kind,
    // roles, settings, succession
    pub org: Org,
    pub teams: Vec<Team>,
    pub grants: Vec<Grant>,
    pub keys: Vec<KeySet>,
    pub made: Vec<Made>,
    pub next_team: u64,
    pub closed: bool,
}

// Bounds on the record's size only, far above honest use: no cap is put on
// anyone's things. A thing's key set is made only when a grant needs it and
// comes back as itself, so churning grants uses none up.
pub const MAX_GRANTS: usize = 65536;
pub const MAX_TEAMS: usize = 4096;
pub const MAX_TEAM_PEOPLE: usize = 65536;
pub const MAX_ROLES: usize = 65536;
pub const MAX_KEYSETS: usize = 65536;
// thing key sets one account may have made in one record
pub const MAX_MADE: u64 = 16384;
pub const TEAM_NAME: usize = 64;

#[derive(Clone, Debug)]
pub enum Op {
    // a role, as `org` rules it: add someone with a role, change a role
    Add(Key, Role),
    SetRole(Key, Role),
    // out of the organisation: role, grants and teams at once
    Remove(Key),
    Leave,
    Configure(Settings),
    // a grant made or changed: one per who and where
    Grant(Grant),
    Ungrant(Who, Where),
    AddTeam(Vec<u8>),
    DropTeam(u64),
    Join(u64, Key),
    Part(u64, Key),
    // ownership passing on, by `org::succeed` (who signs it does not matter)
    Succeed,
    // the organisation deleted: nothing is taken after
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Closed,
    NotPerson,
    NotAllowed,
    // raising one's own rung
    Itself,
    NoSuchTeam,
    NoSuchGrant,
    AlreadyMember,
    LastOwner,
    BadName,
    Full,
    Exhausted,
    NoSuccessor,
    // `org` refused it
    Org(org::Refused),
}

pub fn new_access(founder: Key, kind: Kind, now: u64) -> Access {
    let settings = match kind {
        Kind::Family => org::family(),
        Kind::Work => org::work(),
        Kind::Personal => org::work(),
    };
    let mut keys = Vec::new();
    let mut i = 0;
    while i < SERVICES {
        keys.push(KeySet {
            at: Where::Service(service_at(i)),
            epoch: 0,
            live: true,
        });
        i += 1;
    }
    Access {
        kind,
        org: org::new_org(founder, settings, now),
        teams: Vec::new(),
        grants: Vec::new(),
        keys,
        made: Vec::new(),
        next_team: 0,
        closed: false,
    }
}

fn team_index(teams: &[Team], id: u64) -> Option<usize> {
    let mut i = 0;
    while i < teams.len() {
        if teams[i].id == id {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn key_in(v: &[Key], k: &Key) -> bool {
    let mut i = 0;
    while i < v.len() {
        if same_key(&v[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// whether the team `id` has `k` in it
pub fn in_team(teams: &[Team], id: u64, k: &Key) -> bool {
    match team_index(teams, id) {
        Some(t) => key_in(&teams[t].people, k),
        None => false,
    }
}

// whether a grant is to `k`, itself or through a team
pub fn reaches_person(teams: &[Team], who: &Who, k: &Key) -> bool {
    match who {
        Who::Person(p) => same_key(p, k),
        Who::Team(t) => in_team(teams, *t, k),
    }
}

pub fn role_of(a: &Access, k: &Key) -> Option<Role> {
    match org::member_of(&a.org.members, k) {
        Some(i) => Some(a.org.members[i].role),
        None => None,
    }
}

fn higher(best: Option<Rung>, r: Rung) -> Option<Rung> {
    match best {
        None => Some(r),
        Some(b) => {
            if level(r) > level(b) {
                Some(r)
            } else {
                Some(b)
            }
        }
    }
}

// `k`'s rung over all of `at`: the highest of its role's default and every
// grant to it or its teams that covers `at`; None when nothing reaches it
pub fn rung_at(a: &Access, k: &Key, at: &Where) -> Option<Rung> {
    let mut best = match role_of(a, k) {
        Some(r) => Some(default_rung(r)),
        None => None,
    };
    let mut i = 0;
    while i < a.grants.len() {
        if covers(&a.grants[i].at, at) && reaches_person(&a.teams, &a.grants[i].who, k) {
            best = higher(best, a.grants[i].rung);
        }
        i += 1;
    }
    best
}

pub fn rung_level(a: &Access, k: &Key, at: &Where) -> u8 {
    match rung_at(a, k, at) {
        Some(r) => level(r),
        None => 0,
    }
}

// what every service asks at its edge: may `k` do what needs `need` at `at`
pub fn allows(a: &Access, k: &Key, at: &Where, need: Rung) -> bool {
    !a.closed && rung_level(a, k, at) >= level(need)
}

// whether `k` belongs: a role, a grant of its own, or a team
pub fn belongs(a: &Access, k: &Key) -> bool {
    if !matches!(role_of(a, k), None) {
        return true;
    }
    if direct_grants(&a.grants, k) > 0 {
        return true;
    }
    let mut i = 0;
    while i < a.teams.len() {
        if key_in(&a.teams[i].people, k) {
            return true;
        }
        i += 1;
    }
    false
}

fn direct_grants(grants: &[Grant], k: &Key) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < grants.len() {
        if same_who(&grants[i].who, &Who::Person(*k)) {
            n += 1;
        }
        i += 1;
    }
    n
}

// Keys. A key set reaches a person whose rung covers all of it; holders are
// handed its current epoch, and nobody else is.

pub fn holds(a: &Access, k: &Key, set: &Where) -> bool {
    !a.closed && rung_level(a, k, set) >= level(Rung::Read)
}

// the key sets `k` is given: (where, epoch), every one it holds and no other
pub fn keys_for(a: &Access, k: &Key) -> Vec<KeySet> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < a.keys.len() {
        if a.keys[i].live && holds(a, k, &a.keys[i].at) {
            out.push(a.keys[i]);
        }
        i += 1;
    }
    out
}

fn keyset_index(keys: &[KeySet], at: &Where) -> Option<usize> {
    let mut i = 0;
    while i < keys.len() {
        if same_where(&keys[i].at, at) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn live_index(keys: &[KeySet], at: &Where) -> Option<usize> {
    match keyset_index(keys, at) {
        Some(i) => {
            if keys[i].live {
                Some(i)
            } else {
                None
            }
        }
        None => None,
    }
}

// the key set a thing's data is sealed under: its own if it has one, else its
// service's
pub fn keyset_of(a: &Access, s: Service, t: &Thing) -> KeySet {
    match live_index(&a.keys, &Where::Thing(s, *t)) {
        Some(i) => a.keys[i],
        None => match keyset_index(&a.keys, &Where::Service(s)) {
            Some(i) => a.keys[i],
            None => KeySet {
                at: Where::Service(s),
                epoch: 0,
                live: true,
            },
        },
    }
}

// the services `k` reaches anything in: the sections its app shows
pub fn sections(a: &Access, k: &Key) -> Vec<Service> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < SERVICES {
        let s = service_at(i);
        if reaches_service(a, k, s) {
            out.push(s);
        }
        i += 1;
    }
    out
}

fn grant_in_service(g: &Grant, s: Service) -> bool {
    match g.at {
        Where::Everything => true,
        Where::Service(t) => same_service(s, t),
        Where::Thing(t, _) => same_service(s, t),
    }
}

pub fn reaches_service(a: &Access, k: &Key, s: Service) -> bool {
    if a.closed {
        return false;
    }
    if !matches!(role_of(a, k), None) {
        return true;
    }
    let mut i = 0;
    while i < a.grants.len() {
        if grant_in_service(&a.grants[i], s) && reaches_person(&a.teams, &a.grants[i].who, k) {
            return true;
        }
        i += 1;
    }
    false
}

// Changes.

fn grant_index(grants: &[Grant], who: &Who, at: &Where) -> Option<usize> {
    let mut i = 0;
    while i < grants.len() {
        if same_who(&grants[i].who, who) && same_where(&grants[i].at, at) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// whether a grant to `who` would reach the actor
fn reaches_actor(teams: &[Team], who: &Who, actor: &Key) -> bool {
    reaches_person(teams, who, actor)
}

// the actor may manage `at` and hand out `r` there
fn may_grant(a: &Access, actor: &Key, at: &Where, r: Rung) -> bool {
    let mine = rung_level(a, actor, at);
    mine >= level(Rung::Manage) && level(r) <= mine && level(r) <= level(Rung::Manage)
}

fn may_ungrant(a: &Access, actor: &Key, at: &Where, r: Rung) -> bool {
    may_manage(a, actor, at) && level(r) <= rung_level(a, actor, at)
}

fn may_manage(a: &Access, actor: &Key, at: &Where) -> bool {
    rung_level(a, actor, at) >= level(Rung::Manage)
}

fn grants_without_who(grants: &[Grant], who: &Who) -> Vec<Grant> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < grants.len() {
        if !same_who(&grants[i].who, who) {
            out.push(grants[i]);
        }
        i += 1;
    }
    out
}

fn grants_without(grants: &[Grant], j: usize) -> Vec<Grant> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < grants.len() {
        if i != j {
            out.push(grants[i]);
        }
        i += 1;
    }
    out
}

fn keys_without(v: &[Key], k: &Key) -> Vec<Key> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if !same_key(&v[i], k) {
            out.push(v[i]);
        }
        i += 1;
    }
    out
}

fn teams_without_person(teams: &[Team], k: &Key) -> Vec<Team> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < teams.len() {
        out.push(Team {
            id: teams[i].id,
            name: teams[i].name.clone(),
            people: keys_without(&teams[i].people, k),
        });
        i += 1;
    }
    out
}

fn teams_without(teams: &[Team], id: u64) -> Vec<Team> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < teams.len() {
        if teams[i].id != id {
            out.push(teams[i].clone());
        }
        i += 1;
    }
    out
}

// the actor may take away every grant `k` has of its own (no team or role)
fn may_remove_grantee(a: &Access, actor: &Key, k: &Key) -> bool {
    let mut i = 0;
    while i < a.grants.len() {
        if same_who(&a.grants[i].who, &Who::Person(*k)) && !may_manage(a, actor, &a.grants[i].at) {
            return false;
        }
        i += 1;
    }
    let mut t = 0;
    while t < a.teams.len() {
        if key_in(&a.teams[t].people, k) && !may_manage(a, actor, &Where::Everything) {
            return false;
        }
        t += 1;
    }
    true
}

// everyone out at once: grants of their own and every team
fn drop_person(a: &mut Access, k: &Key) {
    a.grants = grants_without_who(&a.grants, &Who::Person(*k));
    a.teams = teams_without_person(&a.teams, k);
}

fn role_op(a: &mut Access, actor: &Key, op: &org::Op, now: u64) -> Result<(), Refused> {
    match org::act(&mut a.org, actor, op, now) {
        Ok(()) => Ok(()),
        Err(org::Refused::LastOwner) => Err(Refused::LastOwner),
        Err(r) => Err(Refused::Org(r)),
    }
}

fn made_by(made: &[Made], k: &Key) -> u64 {
    let mut i = 0;
    while i < made.len() {
        if same_key(&made[i].by, k) {
            return made[i].sets;
        }
        i += 1;
    }
    0
}

fn count_made(made: &mut Vec<Made>, k: &Key) -> Result<(), Refused> {
    let mut i = 0;
    while i < made.len() {
        if same_key(&made[i].by, k) {
            let n = match made[i].sets.checked_add(1) {
                Some(n) => n,
                None => return Err(Refused::Exhausted),
            };
            made[i].sets = n;
            return Ok(());
        }
        i += 1;
    }
    made.push(Made { by: *k, sets: 1 });
    Ok(())
}

// a thing's own key set live again, or made, paid for by `actor`
fn need_keyset(a: &mut Access, actor: &Key, at: &Where) -> Result<(), Refused> {
    match keyset_index(&a.keys, at) {
        Some(i) => {
            if i < a.keys.len() {
                a.keys[i].live = true;
            }
            Ok(())
        }
        None => {
            if a.keys.len() >= MAX_KEYSETS || made_by(&a.made, actor) >= MAX_MADE {
                return Err(Refused::Full);
            }
            count_made(&mut a.made, actor)?;
            a.keys.push(KeySet {
                at: *at,
                epoch: 0,
                live: true,
            });
            Ok(())
        }
    }
}

fn service_of(at: &Where) -> Option<Service> {
    match at {
        Where::Thing(s, _) => Some(*s),
        _ => None,
    }
}

// whether a grant on a thing reaches `p` where its service's keys do not
fn grant_needs_set(a: &Access, g: &Grant, p: &Key) -> bool {
    match service_of(&g.at) {
        Some(s) => reaches_person(&a.teams, &g.who, p) && !holds(a, p, &Where::Service(s)),
        None => false,
    }
}

// every thing grant reaching `p` that its service's keys do not cover gets
// its thing's set
fn sets_for_person(a: &mut Access, actor: &Key, p: &Key) -> Result<(), Refused> {
    let mut i = 0;
    while i < a.grants.len() {
        let g = a.grants[i];
        if grant_needs_set(a, &g, p) {
            need_keyset(a, actor, &g.at)?;
        }
        i += 1;
    }
    Ok(())
}

fn sets_for_people(a: &mut Access, actor: &Key, people: &[Key]) -> Result<(), Refused> {
    let mut i = 0;
    while i < people.len() {
        sets_for_person(a, actor, &people[i])?;
        i += 1;
    }
    Ok(())
}

fn grants_at(grants: &[Grant], at: &Where) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < grants.len() {
        if same_where(&grants[i].at, at) {
            n += 1;
        }
        i += 1;
    }
    n
}

// a thing whose last grant went keeps only its set's epoch
fn free_unused(a: &mut Access, places: &[Where]) {
    let mut i = 0;
    while i < places.len() {
        match service_of(&places[i]) {
            Some(_) => {
                if grants_at(&a.grants, &places[i]) == 0 {
                    match keyset_index(&a.keys, &places[i]) {
                        Some(j) => {
                            if j < a.keys.len() {
                                a.keys[j].live = false;
                            }
                        }
                        None => {}
                    }
                }
            }
            None => {}
        }
        i += 1;
    }
}

// the change itself; `act` checks, then moves key sets on
fn change(a: &mut Access, actor: &Key, op: &Op, now: u64, seen: &[u64]) -> Result<(), Refused> {
    match op {
        Op::Add(k, r) => {
            if a.org.members.len() >= MAX_ROLES {
                return Err(Refused::Full);
            }
            if same_key(k, actor) {
                return Err(Refused::Itself);
            }
            role_op(a, actor, &org::Op::Add(*k, *r), now)
        }
        Op::SetRole(k, r) => role_op(a, actor, &org::Op::SetRole(*k, *r), now),
        Op::Configure(s) => role_op(a, actor, &org::Op::Configure(*s), now),
        Op::Remove(k) => {
            if same_key(k, actor) {
                return Err(Refused::Itself);
            }
            match role_of(a, k) {
                Some(_) => role_op(a, actor, &org::Op::Remove(*k), now)?,
                None => {
                    if !belongs(a, k) {
                        return Err(Refused::NotPerson);
                    }
                    if !may_remove_grantee(a, actor, k) {
                        return Err(Refused::NotAllowed);
                    }
                }
            }
            drop_person(a, k);
            Ok(())
        }
        Op::Leave => {
            if !belongs(a, actor) {
                return Err(Refused::NotPerson);
            }
            match role_of(a, actor) {
                Some(_) => role_op(a, actor, &org::Op::Leave, now)?,
                None => {}
            }
            drop_person(a, actor);
            Ok(())
        }
        Op::Grant(g) => {
            if reaches_actor(&a.teams, &g.who, actor) {
                return Err(Refused::Itself);
            }
            match g.who {
                Who::Team(t) => {
                    if matches!(team_index(&a.teams, t), None) {
                        return Err(Refused::NoSuchTeam);
                    }
                }
                Who::Person(_) => {}
            }
            if !may_grant(a, actor, &g.at, g.rung) {
                return Err(Refused::NotAllowed);
            }
            match grant_index(&a.grants, &g.who, &g.at) {
                Some(i) => {
                    // changing a grant: the actor must also stand above the old one
                    if level(a.grants[i].rung) > rung_level(a, actor, &g.at) {
                        return Err(Refused::NotAllowed);
                    }
                    if i < a.grants.len() {
                        a.grants[i].rung = g.rung;
                    }
                    Ok(())
                }
                None => {
                    if a.grants.len() >= MAX_GRANTS {
                        return Err(Refused::Full);
                    }
                    a.grants.push(*g);
                    Ok(())
                }
            }
        }
        Op::Ungrant(who, at) => {
            let i = match grant_index(&a.grants, who, at) {
                Some(i) => i,
                None => return Err(Refused::NoSuchGrant),
            };
            // one's own grant may always be given up
            let own = match who {
                Who::Person(p) => same_key(p, actor),
                Who::Team(_) => false,
            };
            if !own && !may_ungrant(a, actor, at, a.grants[i].rung) {
                return Err(Refused::NotAllowed);
            }
            a.grants = grants_without(&a.grants, i);
            Ok(())
        }
        Op::AddTeam(name) => {
            if !may_manage(a, actor, &Where::Everything) {
                return Err(Refused::NotAllowed);
            }
            if name.len() == 0 || name.len() > TEAM_NAME {
                return Err(Refused::BadName);
            }
            if a.teams.len() >= MAX_TEAMS {
                return Err(Refused::Full);
            }
            let next = match a.next_team.checked_add(1) {
                Some(n) => n,
                None => return Err(Refused::Exhausted),
            };
            a.teams.push(Team {
                id: a.next_team,
                name: name.clone(),
                people: Vec::new(),
            });
            a.next_team = next;
            Ok(())
        }
        Op::DropTeam(id) => {
            if !may_manage(a, actor, &Where::Everything) {
                return Err(Refused::NotAllowed);
            }
            if matches!(team_index(&a.teams, *id), None) {
                return Err(Refused::NoSuchTeam);
            }
            a.grants = grants_without_who(&a.grants, &Who::Team(*id));
            a.teams = teams_without(&a.teams, *id);
            Ok(())
        }
        Op::Join(id, k) => {
            if same_key(k, actor) {
                return Err(Refused::Itself);
            }
            if !may_manage(a, actor, &Where::Everything) {
                return Err(Refused::NotAllowed);
            }
            let t = match team_index(&a.teams, *id) {
                Some(t) => t,
                None => return Err(Refused::NoSuchTeam),
            };
            if key_in(&a.teams[t].people, k) {
                return Err(Refused::AlreadyMember);
            }
            if a.teams[t].people.len() >= MAX_TEAM_PEOPLE {
                return Err(Refused::Full);
            }
            a.teams[t].people.push(*k);
            Ok(())
        }
        Op::Part(id, k) => {
            if !same_key(k, actor) && !may_manage(a, actor, &Where::Everything) {
                return Err(Refused::NotAllowed);
            }
            let t = match team_index(&a.teams, *id) {
                Some(t) => t,
                None => return Err(Refused::NoSuchTeam),
            };
            if !key_in(&a.teams[t].people, k) {
                return Err(Refused::NotPerson);
            }
            let left = keys_without(&a.teams[t].people, k);
            a.teams[t].people = left;
            Ok(())
        }
        Op::Succeed => {
            if !belongs(a, actor) {
                return Err(Refused::NotPerson);
            }
            match org::succeed(&mut a.org, seen, now) {
                Ok(_) => Ok(()),
                Err(org::Refused::NoSuccessor) => Err(Refused::NoSuccessor),
                Err(r) => Err(Refused::Org(r)),
            }
        }
        Op::Close => {
            match role_of(a, actor) {
                Some(Role::Owner) => {}
                _ => return Err(Refused::NotAllowed),
            }
            a.closed = true;
            Ok(())
        }
    }
}

// the people whose reach an op can take away: everyone else keeps theirs
pub fn affected(a: &Access, actor: &Key, op: &Op) -> Vec<Key> {
    let mut out = Vec::new();
    match op {
        Op::Remove(k) => out.push(*k),
        Op::Leave => out.push(*actor),
        Op::Part(_, k) => out.push(*k),
        Op::Ungrant(who, _) => match who {
            Who::Person(p) => out.push(*p),
            Who::Team(t) => match team_index(&a.teams, *t) {
                Some(i) => out = a.teams[i].people.clone(),
                None => {}
            },
        },
        Op::DropTeam(t) => match team_index(&a.teams, *t) {
            Some(i) => out = a.teams[i].people.clone(),
            None => {}
        },
        // a role change keeps a role (every default reaches everything), and
        // succession only moves owners
        _ => {}
    }
    out
}

fn someone_lost(before: &Access, after: &Access, people: &[Key], set: &Where) -> bool {
    let mut i = 0;
    while i < people.len() {
        if holds(before, &people[i], set) && !holds(after, &people[i], set) {
            return true;
        }
        i += 1;
    }
    false
}

// the people whose reach may now need a thing's own set: those who lost some
// (their service keys may be gone) and those given more
fn gaining(a: &Access, op: &Op) -> Vec<Key> {
    let mut out = Vec::new();
    match op {
        Op::Join(_, k) => out.push(*k),
        Op::Grant(g) => match g.who {
            Who::Person(p) => out.push(p),
            Who::Team(t) => match team_index(&a.teams, t) {
                Some(i) => out = a.teams[i].people.clone(),
                None => {}
            },
        },
        _ => {}
    }
    out
}

// the places whose grants an op takes away
fn emptied(a: &Access, actor: &Key, op: &Op) -> Vec<Where> {
    let mut out = Vec::new();
    match op {
        Op::Ungrant(_, at) => out.push(*at),
        Op::Remove(k) => out = places_of(&a.grants, &Who::Person(*k)),
        Op::Leave => out = places_of(&a.grants, &Who::Person(*actor)),
        Op::DropTeam(t) => out = places_of(&a.grants, &Who::Team(*t)),
        _ => {}
    }
    out
}

fn places_of(grants: &[Grant], who: &Who) -> Vec<Where> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < grants.len() {
        if same_who(&grants[i].who, who) {
            out.push(grants[i].at);
        }
        i += 1;
    }
    out
}

// every key set someone stopped reaching moves to its next epoch
fn move_epochs(before: &Access, after: &mut Access, people: &[Key]) -> Result<(), Refused> {
    let mut i = 0;
    while i < after.keys.len() {
        let set = after.keys[i].at;
        if someone_lost(before, after, people, &set) {
            let e = match after.keys[i].epoch.checked_add(1) {
                Some(e) => e,
                None => return Err(Refused::Exhausted),
            };
            after.keys[i].epoch = e;
        }
        i += 1;
    }
    Ok(())
}

// One signed change by the account `actor` at log time `now`; `seen` is each
// role holder's last sign-in from the names log, in `org.members` order (only
// `Succeed` reads it). A refused change leaves the record as it was.
pub fn act(a: &mut Access, actor: &Key, op: &Op, now: u64, seen: &[u64]) -> Result<(), Refused> {
    if a.closed {
        return Err(Refused::Closed);
    }
    let before = a.clone();
    let people = affected(&before, actor, op);
    let more = gaining(&before, op);
    let places = emptied(&before, actor, op);
    let mut next = a.clone();
    change(&mut next, actor, op, now, seen)?;
    // a set not live keeps moving too: whoever stops reaching it never gets
    // its epoch back when it comes back
    move_epochs(&before, &mut next, &people)?;
    free_unused(&mut next, &places);
    sets_for_people(&mut next, actor, &people)?;
    sets_for_people(&mut next, actor, &more)?;
    *a = next;
    Ok(())
}
