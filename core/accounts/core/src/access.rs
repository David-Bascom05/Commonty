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
use crate::org::{Org, Removers, Role, Settings};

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
    // added after records were first made: its key set comes by `Op::Open`
    Movies,
    // any kind after these, by its number (4 to SERVICES - 1). Every version
    // folds it like the rest, so grants, key sets and epochs come out the same
    // where a version knows nothing of the kind: it only does not show it
    Later(u8),
}

// how many kinds a record has room for
pub const SERVICES: usize = 16;
// the kinds this version has a name and a place for, the first ones
pub const NAMED: usize = 4;
// the services every record starts with a key set for; a later one's set is
// made by an `Open` change, so a record folds the same under every version
pub const FOUNDED: usize = 3;

pub fn service_at(i: usize) -> Service {
    match i {
        0 => Service::Files,
        1 => Service::Git,
        2 => Service::Photos,
        3 => Service::Movies,
        _ => Service::Later(i as u8),
    }
}

pub fn same_service(a: Service, b: Service) -> bool {
    svc_index(a) == svc_index(b)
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

// a key set: a service's, or a thing's own while a grant on the thing reaches
// someone its service's keys do not. Its epoch comes from the record's one
// counter, which only goes up, so a set made again never reuses an epoch.
#[derive(Clone, Copy, Debug)]
pub struct KeySet {
    pub at: Where,
    pub epoch: u64,
}

// the thing key sets an account's grants made in the current window
#[derive(Clone, Copy, Debug)]
pub struct Made {
    pub by: Key,
    pub since: u64,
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
    // the next epoch handed to any key set
    pub next_epoch: u64,
    pub made: Vec<Made>,
    // every set made in the record's current window, whoever's change made it
    pub made_all: Made,
    pub next_team: u64,
    pub closed: bool,
}

// Bounds on the record's size only, far above honest use: no cap is put on
// anyone's things. Thing key sets need no bound of their own: one lives only
// while a grant on its thing needs it, so there are never more than grants.
// The largest change (a full team's grants dropped) does at most about
// MAX_TEAM_PEOPLE * MAX_GRANTS * log MAX_GRANTS steps; the benchmark in
// tests/access.rs holds it well inside the Worker's time.
pub const MAX_GRANTS: usize = 16384;
pub const MAX_TEAMS: usize = 1024;
pub const MAX_TEAM_PEOPLE: usize = 256;
pub const MAX_ROLES: usize = 16384;
// thing key sets one account's grants may make in a day; taking back is never
// counted
pub const MAX_MADE: u64 = 4096;
// thing key sets the whole record may make in a day
pub const MAX_MADE_ALL: u64 = 16384;
pub const MADE_WINDOW: u64 = 24 * 60 * 60;
pub const TEAM_NAME: usize = 64;

#[derive(Clone, Debug)]
pub enum Op {
    // a role, as `org` rules it: add someone with a role, change a role
    Add(Key, Role),
    SetRole(Key, Role),
    // out of the organisation: role, grants and teams at once
    Remove(Key),
    Leave,
    // the storage, leaving and removing settings; never the hidden apps
    Configure(Settings),
    // the apps hidden in the organisation's space, by whoever may configure it
    Hide(u8),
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
    // a service added after the record was made gets its key set, at a fresh
    // epoch, by someone who may write there
    Open(Service),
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
    // the service's key set is there already
    Opened,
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
    while i < FOUNDED {
        keys.push(KeySet {
            at: Where::Service(service_at(i)),
            epoch: i as u64,
        });
        i += 1;
    }
    Access {
        kind,
        org: org::new_org(founder, settings, now),
        teams: Vec::new(),
        grants: Vec::new(),
        keys,
        next_epoch: FOUNDED as u64,
        made: Vec::new(),
        made_all: Made {
            by: [0; 32],
            since: now,
            sets: 0,
        },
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
        let g = grants[i];
        if same_who(&g.who, &Who::Person(*k)) {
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
    let r = reach_of(a, k);
    let mut i = 0;
    while i < a.keys.len() {
        if reach_level(&r, &a.keys[i].at) >= level(Rung::Read) {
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

// the key set a thing's data is sealed under: its own if it has one, else its
// service's
pub fn keyset_of(a: &Access, s: Service, t: &Thing) -> KeySet {
    match keyset_index(&a.keys, &Where::Thing(s, *t)) {
        Some(i) => a.keys[i],
        None => match keyset_index(&a.keys, &Where::Service(s)) {
            Some(i) => a.keys[i],
            None => KeySet {
                at: Where::Service(s),
                epoch: 0,
            },
        },
    }
}

// the services `k` reaches anything in: the sections its app shows, never a
// kind this version has no name for
pub fn sections(a: &Access, k: &Key) -> Vec<Service> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < NAMED {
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

// Reach: one person's rungs, worked out once from every grant, for the
// changes that look at many key sets. `reach_level` is `rung_level`.

#[derive(Clone, Copy, Debug)]
pub struct ThingReach {
    pub svc: u8,
    pub id: Thing,
    pub level: u8,
}

#[derive(Clone, Debug)]
pub struct Reach {
    pub ever: u8,
    pub svc: [u8; SERVICES],
    // sorted by service and id, one each
    pub things: Vec<ThingReach>,
}

pub fn svc_index(s: Service) -> u8 {
    match s {
        Service::Files => 0,
        Service::Git => 1,
        Service::Photos => 2,
        Service::Movies => 3,
        Service::Later(n) => n,
    }
}

fn team_has(t: &Team, k: &Key) -> bool {
    key_in(&t.people, k)
}

// the teams `k` is in
pub fn teams_of(teams: &[Team], k: &Key) -> Vec<u64> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < teams.len() {
        if team_has(&teams[i], k) {
            out.push(teams[i].id);
        }
        i += 1;
    }
    out
}

fn id_in(ids: &[u64], id: u64) -> bool {
    let mut i = 0;
    while i < ids.len() {
        if ids[i] == id {
            return true;
        }
        i += 1;
    }
    false
}

fn reaches_with(who: &Who, k: &Key, mine: &[u64]) -> bool {
    match who {
        Who::Person(p) => same_key(p, k),
        Who::Team(t) => id_in(mine, *t),
    }
}

fn max_u8(a: u8, b: u8) -> u8 {
    if a > b {
        a
    } else {
        b
    }
}

// -1, 0, 1 as 0, 1, 2: (service, id) order
fn cmp_thing(a: &ThingReach, b: &ThingReach) -> u8 {
    if a.svc < b.svc {
        return 0;
    }
    if a.svc > b.svc {
        return 2;
    }
    cmp_id(&a.id, &b.id)
}

fn cmp_id(a: &Thing, b: &Thing) -> u8 {
    let mut i = 0;
    while i < 32 {
        if a[i] < b[i] {
            return 0;
        }
        if a[i] > b[i] {
            return 2;
        }
        i += 1;
    }
    1
}

fn merge(x: &[ThingReach], y: &[ThingReach]) -> Vec<ThingReach> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < x.len() || j < y.len() {
        if j >= y.len() || (i < x.len() && cmp_thing(&x[i], &y[j]) != 2) {
            out.push(x[i]);
            i += 1;
        } else {
            out.push(y[j]);
            j += 1;
        }
    }
    out
}

fn sort_things(v: &[ThingReach]) -> Vec<ThingReach> {
    if v.len() <= 1 {
        return v.to_vec();
    }
    let m = v.len() / 2;
    let left = sort_things(&v[0..m]);
    let right = sort_things(&v[m..v.len()]);
    merge(&left, &right)
}

// one entry per thing, the highest level
fn dedup_things(v: &[ThingReach]) -> Vec<ThingReach> {
    let mut out: Vec<ThingReach> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let n = out.len();
        if n > 0 && cmp_thing(&out[n - 1], &v[i]) == 1 {
            out[n - 1].level = max_u8(out[n - 1].level, v[i].level);
        } else {
            out.push(v[i]);
        }
        i += 1;
    }
    out
}

pub fn reach_of(a: &Access, k: &Key) -> Reach {
    let mut r = Reach {
        ever: 0,
        svc: [0; SERVICES],
        things: Vec::new(),
    };
    if a.closed {
        return r;
    }
    match role_of(a, k) {
        Some(role) => r.ever = level(default_rung(role)),
        None => {}
    }
    let mine = teams_of(&a.teams, k);
    let mut raw = Vec::new();
    let mut i = 0;
    while i < a.grants.len() {
        let g = a.grants[i];
        if reaches_with(&g.who, k, &mine) {
            let l = level(g.rung);
            match g.at {
                Where::Everything => r.ever = max_u8(r.ever, l),
                Where::Service(s) => {
                    let x = svc_index(s) as usize;
                    if x < SERVICES {
                        r.svc[x] = max_u8(r.svc[x], l);
                    }
                }
                Where::Thing(s, t) => raw.push(ThingReach {
                    svc: svc_index(s),
                    id: t,
                    level: l,
                }),
            }
        }
        i += 1;
    }
    r.things = dedup_things(&sort_things(&raw));
    r
}

fn thing_level(things: &[ThingReach], want: &ThingReach) -> u8 {
    let mut lo = 0;
    let mut hi = things.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let c = cmp_thing(&things[mid], want);
        if c == 1 {
            return things[mid].level;
        }
        if c == 0 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    0
}

pub fn reach_level(r: &Reach, at: &Where) -> u8 {
    match at {
        Where::Everything => r.ever,
        Where::Service(s) => {
            let x = svc_index(*s) as usize;
            if x < SERVICES {
                max_u8(r.ever, r.svc[x])
            } else {
                r.ever
            }
        }
        Where::Thing(s, t) => {
            let x = svc_index(*s) as usize;
            let base = if x < SERVICES { max_u8(r.ever, r.svc[x]) } else { r.ever };
            let want = ThingReach {
                svc: svc_index(*s),
                id: *t,
                level: 0,
            };
            max_u8(base, thing_level(&r.things, &want))
        }
    }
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

// a team named by a grant is there
fn who_exists(teams: &[Team], who: &Who) -> bool {
    match who {
        Who::Team(t) => !matches!(team_index(teams, *t), None),
        Who::Person(_) => true,
    }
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
        let g = grants[i];
        if !same_who(&g.who, who) {
            out.push(g);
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
    own_grants_managed(a, actor, k) && (!in_any_team(&a.teams, k) || may_manage(a, actor, &Where::Everything))
}

fn own_grants_managed(a: &Access, actor: &Key, k: &Key) -> bool {
    let mut i = 0;
    while i < a.grants.len() {
        let g = a.grants[i];
        if same_who(&g.who, &Who::Person(*k)) && !may_manage(a, actor, &g.at) {
            return false;
        }
        i += 1;
    }
    true
}

fn in_any_team(teams: &[Team], k: &Key) -> bool {
    let mut t = 0;
    while t < teams.len() {
        if key_in(&teams[t].people, k) {
            return true;
        }
        t += 1;
    }
    false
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

// a window's count moved on to `now`, reset once a day has passed
fn roll(m: &mut Made, now: u64) {
    let fresh = match m.since.checked_add(MADE_WINDOW) {
        Some(end) => now >= end,
        None => false,
    };
    if fresh {
        m.since = now;
        m.sets = 0;
    }
}

// whether `k` and the record may still make a set by a grant at `now`
fn may_make(a: &Access, k: &Key, now: u64) -> bool {
    let mut all = a.made_all;
    roll(&mut all, now);
    if all.sets >= MAX_MADE_ALL {
        return false;
    }
    let mut i = 0;
    while i < a.made.len() {
        if same_key(&a.made[i].by, k) {
            let mut m = a.made[i];
            roll(&mut m, now);
            return m.sets < MAX_MADE;
        }
        i += 1;
    }
    true
}

// one more set made by `k`'s change at `now`, counted for it, and for the
// record when a grant made it (`strict`); counting never refuses. A take-back
// counts only against its actor, so nobody's take-backs hold up others' grants.
fn count_made(a: &mut Access, k: &Key, strict: bool, now: u64) {
    if strict {
        roll(&mut a.made_all, now);
        a.made_all.sets = a.made_all.sets.saturating_add(1);
    }
    let mut i = 0;
    while i < a.made.len() {
        if same_key(&a.made[i].by, k) {
            roll(&mut a.made[i], now);
            a.made[i].sets = a.made[i].sets.saturating_add(1);
            return;
        }
        i += 1;
    }
    a.made.push(Made {
        by: *k,
        since: now,
        sets: 1,
    });
}

fn fresh_epoch(a: &mut Access) -> Result<u64, Refused> {
    let e = a.next_epoch;
    a.next_epoch = match e.checked_add(1) {
        Some(n) => n,
        None => return Err(Refused::Exhausted),
    };
    Ok(e)
}

// the thing grants reaching `p` that its service's keys do not cover, but
// for those `taken` already names (each then taken); `r` is `p`'s reach
fn needed_by(a: &Access, p: &Key, r: &Reach, taken: &mut Vec<bool>) -> Vec<Where> {
    let mine = teams_of(&a.teams, p);
    let mut out = Vec::new();
    let mut i = 0;
    while i < a.grants.len() && i < taken.len() {
        if !taken[i] {
            let g = a.grants[i];
            match g.at {
                Where::Thing(s, _) => {
                    if reaches_with(&g.who, p, &mine) && reach_level(r, &Where::Service(s)) == 0 {
                        out.push(g.at);
                        taken[i] = true;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    out
}

// The places any of `people` needs, each grant's once however many it
// reaches. `known`: the people's reaches already worked out, in order; the
// rest are worked out here
fn needed_by_all(a: &Access, people: &[Key], known: &[Reach]) -> Vec<Where> {
    let mut taken = Vec::new();
    let mut g = 0;
    while g < a.grants.len() {
        taken.push(false);
        g += 1;
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < people.len() {
        let more = if i < known.len() {
            needed_by(a, &people[i], &known[i], &mut taken)
        } else {
            needed_by(a, &people[i], &reach_of(a, &people[i]), &mut taken)
        };
        out.extend_from_slice(&more);
        i += 1;
    }
    out
}

// Every needed place without a set gets one, at a fresh epoch, counted for
// `actor`. A grant past its window or the record's is refused; a take-back is
// counted the same but always goes through (`strict` false), so the actor's
// next grant is what waits. Sets never outnumber grants.
fn make_sets(a: &mut Access, places: &[Where], actor: &Key, strict: bool, now: u64) -> Result<(), Refused> {
    let want = thing_list(places);
    let have = thing_list(&keyset_places(&a.keys));
    let mut i = 0;
    while i < want.len() {
        let t = want[i];
        if thing_level(&have, &t) == 0 {
            if strict && !may_make(a, actor, now) {
                return Err(Refused::Full);
            }
            count_made(a, actor, strict, now);
            let e = fresh_epoch(a)?;
            a.keys.push(KeySet {
                at: Where::Thing(service_at(t.svc as usize), t.id),
                epoch: e,
            });
        }
        i += 1;
    }
    Ok(())
}

fn keyset_places(keys: &[KeySet]) -> Vec<Where> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < keys.len() {
        let k = keys[i];
        out.push(k.at);
        i += 1;
    }
    out
}

// things as a sorted list, to look up at once
fn thing_list(places: &[Where]) -> Vec<ThingReach> {
    let mut raw = Vec::new();
    let mut i = 0;
    while i < places.len() {
        let at = places[i];
        match at {
            Where::Thing(s, t) => raw.push(ThingReach {
                svc: svc_index(s),
                id: t,
                level: 1,
            }),
            _ => {}
        }
        i += 1;
    }
    dedup_things(&sort_things(&raw))
}

fn grant_places(grants: &[Grant]) -> Vec<Where> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < grants.len() {
        let g = grants[i];
        out.push(g.at);
        i += 1;
    }
    out
}

// a thing whose last grant went loses its set; the counter keeps its epoch
// from ever coming back
fn free_unused(a: &mut Access, places: &[Where]) {
    let gone = thing_list(places);
    if gone.len() == 0 {
        return;
    }
    let still = thing_list(&grant_places(&a.grants));
    let mut kept = Vec::new();
    let mut k = 0;
    while k < a.keys.len() {
        let set = a.keys[k];
        if !set_unused(&set, &gone, &still) {
            kept.push(set);
        }
        k += 1;
    }
    a.keys = kept;
}

fn set_unused(set: &KeySet, gone: &[ThingReach], still: &[ThingReach]) -> bool {
    match set.at {
        Where::Thing(s, t) => {
            let want = ThingReach {
                svc: svc_index(s),
                id: t,
                level: 0,
            };
            thing_level(gone, &want) > 0 && thing_level(still, &want) == 0
        }
        _ => false,
    }
}

fn same_removers(x: Removers, y: Removers) -> bool {
    matches!(
        (x, y),
        (Removers::Owners, Removers::Owners) | (Removers::OwnersAndAdmins, Removers::OwnersAndAdmins)
    )
}

fn is_owner_of(a: &Access, k: &Key) -> bool {
    match role_of(a, k) {
        Some(Role::Owner) => true,
        _ => false,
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
        Op::Configure(s) => {
            // who may remove members is an owner's to change: an admin never
            // widens its own power
            if !same_removers(s.removers, a.org.settings.removers) && !is_owner_of(a, actor) {
                return Err(Refused::NotAllowed);
            }
            let kept = Settings { storage: s.storage, leaving: s.leaving, removers: s.removers, hidden: a.org.settings.hidden };
            role_op(a, actor, &org::Op::Configure(kept), now)
        }
        Op::Hide(h) => {
            let s = a.org.settings;
            let next = Settings { storage: s.storage, leaving: s.leaving, removers: s.removers, hidden: *h };
            role_op(a, actor, &org::Op::Configure(next), now)
        }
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
            if !who_exists(&a.teams, &g.who) {
                return Err(Refused::NoSuchTeam);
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
        Op::Open(s) => {
            let at = Where::Service(*s);
            if keyset_index(&a.keys, &at).is_some() {
                return Err(Refused::Opened);
            }
            if rung_level(a, actor, &at) < level(Rung::Write) {
                return Err(Refused::NotAllowed);
            }
            let e = fresh_epoch(a)?;
            a.keys.push(KeySet { at, epoch: e });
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
        let g = grants[i];
        if same_who(&g.who, who) {
            out.push(g.at);
        }
        i += 1;
    }
    out
}

// each person's reach, worked out once
fn reaches(a: &Access, people: &[Key]) -> Vec<Reach> {
    let mut out = Vec::new();
    let mut p = 0;
    while p < people.len() {
        out.push(reach_of(a, &people[p]));
        p += 1;
    }
    out
}

// every key set someone stopped reaching moves to its next epoch: `before`
// is each person's reach before the change, in `people`'s order; returns
// their reaches after it
fn move_epochs(before: &[Reach], after: &mut Access, people: &[Key]) -> Result<Vec<Reach>, Refused> {
    let mut lost = Vec::new();
    let mut i = 0;
    while i < after.keys.len() {
        lost.push(false);
        i += 1;
    }
    let mut now = Vec::new();
    let mut p = 0;
    while p < people.len() && p < before.len() {
        let ra = reach_of(after, &people[p]);
        mark_lost(&before[p], &ra, &after.keys, &mut lost);
        now.push(ra);
        p += 1;
    }
    let mut k = 0;
    while k < after.keys.len() {
        if k < lost.len() && lost[k] {
            let e = fresh_epoch(after)?;
            after.keys[k].epoch = e;
        }
        k += 1;
    }
    Ok(now)
}

fn mark_lost(rb: &Reach, ra: &Reach, keys: &[KeySet], lost: &mut Vec<bool>) {
    let mut k = 0;
    while k < keys.len() {
        let at = keys[k].at;
        if reach_level(rb, &at) > 0 && reach_level(ra, &at) == 0 && k < lost.len() {
            lost[k] = true;
        }
        k += 1;
    }
}

// What a grant or a join changed, put back when the sets it needs are
// refused: the only changes that make sets under the window's bound.
enum Undo {
    Nothing,
    Pushed,
    Rung(usize, Rung),
    Joined(usize, Key),
}

fn undo_of(a: &Access, op: &Op) -> Undo {
    match op {
        Op::Grant(g) => match grant_index(&a.grants, &g.who, &g.at) {
            Some(i) => Undo::Rung(i, a.grants[i].rung),
            None => Undo::Pushed,
        },
        Op::Join(id, k) => match team_index(&a.teams, *id) {
            Some(t) => Undo::Joined(t, *k),
            None => Undo::Nothing,
        },
        _ => Undo::Nothing,
    }
}

fn put_back(a: &mut Access, u: Undo) {
    match u {
        Undo::Nothing => {}
        Undo::Pushed => {
            if a.grants.len() > 0 {
                a.grants = grants_without(&a.grants, a.grants.len() - 1);
            }
        }
        Undo::Rung(i, r) => {
            if i < a.grants.len() {
                a.grants[i].rung = r;
            }
        }
        Undo::Joined(t, k) => {
            if t < a.teams.len() {
                let left = keys_without(&a.teams[t].people, &k);
                a.teams[t].people = left;
            }
        }
    }
}

// the sets `places` needs that the record does not have yet
fn sets_wanted(a: &Access, places: &[Where]) -> u64 {
    let want = thing_list(places);
    let have = thing_list(&keyset_places(&a.keys));
    let mut n = 0u64;
    let mut i = 0;
    while i < want.len() {
        if thing_level(&have, &want[i]) == 0 {
            n += 1;
        }
        i += 1;
    }
    n
}

// whether `k`'s change at `now` may make `n` more sets by a grant
fn room_for(a: &Access, k: &Key, n: u64, now: u64) -> bool {
    if n == 0 {
        return true;
    }
    let mut all = a.made_all;
    roll(&mut all, now);
    if all.sets.saturating_add(n) > MAX_MADE_ALL {
        return false;
    }
    let mut i = 0;
    while i < a.made.len() {
        if same_key(&a.made[i].by, k) {
            let mut m = a.made[i];
            roll(&mut m, now);
            return m.sets.saturating_add(n) <= MAX_MADE;
        }
        i += 1;
    }
    n <= MAX_MADE
}

// One signed change by the account `actor` at log time `now`; `seen` is each
// role holder's last sign-in from the names log, in `org.members` order (only
// `Succeed` reads it). A refused change leaves the record as it was. The
// record is changed in place, never copied: everything that can refuse is
// checked before anything changes, and the one refusal after (a grant's sets
// past the window) puts back the grant or join it made.
pub fn act(a: &mut Access, actor: &Key, op: &Op, now: u64, seen: &[u64]) -> Result<(), Refused> {
    if a.closed {
        return Err(Refused::Closed);
    }
    // epochs a change can use: one per set moved, one per set made, never
    // more sets than grants
    let most = (a.keys.len() as u64).saturating_add(a.grants.len() as u64).saturating_add(2);
    if a.next_epoch.checked_add(most).is_none() {
        return Err(Refused::Exhausted);
    }
    let people = affected(a, actor, op);
    let more = gaining(a, op);
    let places = emptied(a, actor, op);
    let before = reaches(a, &people);
    let undo = undo_of(a, op);
    change(a, actor, op, now, seen)?;
    let after = move_epochs(&before, a, &people)?;
    free_unused(a, &places);
    // sets someone now needs, counted for the actor: never refused for those
    // who lost reach, refused past the window for what the change gave
    let lost_need = needed_by_all(a, &people, &after);
    make_sets(a, &lost_need, actor, false, now)?;
    let gave = needed_by_all(a, &more, &[]);
    if !room_for(a, actor, sets_wanted(a, &gave), now) {
        put_back(a, undo);
        return Err(Refused::Full);
    }
    make_sets(a, &gave, actor, true, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn key(i: u8) -> Key {
        [i; 32]
    }

    fn place(svc: u8, id: u8) -> Where {
        match svc {
            0 => Where::Everything,
            1 => Where::Service(Service::Git),
            2 => Where::Thing(Service::Git, key(id)),
            _ => Where::Thing(Service::Files, key(id)),
        }
    }

    // as `needed_by_all` was before 2026-12-24: every person's needed places,
    // each grant's once for each of them it reaches
    fn each_persons_every_place(a: &Access, people: &[Key]) -> Vec<Where> {
        let mut out = Vec::new();
        for p in people {
            let (r, mine) = (reach_of(a, p), teams_of(&a.teams, p));
            for g in &a.grants {
                if let Where::Thing(s, _) = g.at {
                    if reaches_with(&g.who, p, &mine) && reach_level(&r, &Where::Service(s)) == 0 {
                        out.push(g.at);
                    }
                }
            }
        }
        out
    }

    fn sets(places: &[Where]) -> Vec<(u8, Thing)> {
        thing_list(places).iter().map(|t| (t.svc, t.id)).collect()
    }

    proptest! {
        #[test]
        fn a_place_once_however_many_need_it_is_the_same_sets(
            roles in prop::collection::vec((1u8..6, 0u8..4), 0..4),
            teams in prop::collection::vec(prop::collection::vec(1u8..6, 0..4), 0..4),
            grants in prop::collection::vec((any::<bool>(), 0u8..6, 0u8..4, 0u8..4, 0usize..3), 0..24),
            people in prop::collection::vec(1u8..6, 0..6),
            known in 0usize..6,
        ) {
            let mut a = new_access(key(9), Kind::Work, 0);
            for (k, r) in roles {
                let role = [Role::Owner, Role::Admin, Role::Member, Role::Guest][r as usize];
                let _ = act(&mut a, &key(9), &Op::Add(key(k), role), 0, &[]);
            }
            for (i, t) in teams.iter().enumerate() {
                a.teams.push(Team { id: i as u64, name: b"t".to_vec(), people: t.iter().map(|k| key(*k)).collect() });
            }
            for (team, who, svc, id, rung) in grants {
                let who = if team { Who::Team(u64::from(who) % 4) } else { Who::Person(key(who)) };
                let rung = [Rung::Read, Rung::Write, Rung::Manage][rung];
                a.grants.push(Grant { who, rung, at: place(svc, id) });
            }
            let people: Vec<Key> = people.into_iter().map(key).collect();
            let known: Vec<Reach> = people.iter().take(known).map(|p| reach_of(&a, p)).collect();
            let once = needed_by_all(&a, &people, &known);
            prop_assert_eq!(sets(&once), sets(&each_persons_every_place(&a, &people)));
            prop_assert!(once.len() <= a.grants.len());
        }
    }
}
