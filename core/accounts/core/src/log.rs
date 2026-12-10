// The names log (docs/design/accounts.md, Who joins and Names): an
// append-only list of signed entries, and the state it builds. Signatures are
// checked outside; an `Entry` here is a fact "signed by `signer`". The same
// `apply` runs in the Worker and in every client that replays the log, so a
// Worker that lies can drop, delay or reorder entries but never make one that
// gives a name to a key that did not sign for it.
//
// Limits keep the log small and stop squatting: an account renames at most
// once per 30 days of log time and keeps at most 5 earlier names (then renames
// are refused, never freed: a freed name could be taken to impersonate), and a
// member has at most 5 invite requests open.
//
// Admins cancel open invites, make an admin a member again and remove members;
// the owner is never made a member or removed. A removed account keeps its
// names (never freed, as above) but speaks no more: it renames, asks, signs
// in and is made an admin no more, and its key is never invited again.
//
// Guests (docs/design/games.md, Guests) take their names here too, from the
// same namespace: a member's invite is enough (the key a link's secret makes,
// open GUEST_INVITE_LIFE), with no admin. A guest's account stays until the
// guest closes it or an admin removes it; either way its names stay held.

use crate::username::{same, standing, valid, Name};

pub type Key = [u8; 32];

pub const MAX_OLD_NAMES: usize = 5;
pub const MAX_OPEN_REQUESTS: usize = 5;
// seconds of log time between two renames of one account
pub const RENAME_GAP: u64 = 30 * 24 * 60 * 60;
// seconds between two heartbeats of one account: the log grows by at most one a day each
pub const HEARTBEAT_GAP: u64 = 24 * 60 * 60;
// organisations one account may found, ever: names are never freed
pub const MAX_FOUNDED: usize = 5;
// guests one member may have brought in at once: live guest accounts their
// invites made (not closed or removed) and their open guest invites together,
// so no member hoards names through guests
pub const MAX_GUESTS: usize = 20;
// and at most MAX_GUESTS guest accounts made by one member's invites in any
// GUEST_WINDOW of log time, closed and removed ones counted, so closing and
// inviting again squats no names (a guest's `seen` is its claim: guests send
// no heartbeats)
pub const GUEST_WINDOW: u64 = 30 * 24 * 60 * 60;
// seconds of log time a guest invite stays open
pub const GUEST_INVITE_LIFE: u64 = 7 * 24 * 60 * 60;

// What an account is (docs/design/accounts.md, Access). An organisation's key
// is an id with no secret behind it: nobody signs as it; its access record
// says who acts for it. A guest joins things it is invited to and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Person,
    // founded by this person's account
    Organisation(Key),
    // a guest, by this member's invite
    Guest(Key),
}

#[derive(Clone, Debug)]
pub struct Account {
    pub key: Key,
    pub kind: Kind,
    pub name: Name,
    // earlier names: still this account's, so links redirect and nobody else
    // can take them
    pub old: Vec<Name>,
    pub admin: bool,
    // log time of the last rename (meaningful once `old` is not empty)
    pub renamed_at: u64,
    // log time the account was last seen: its claim or its latest heartbeat
    pub seen: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Counter {
    pub key: Key,
    pub last: u64,
}

// `by` (a member) asks that `key` be invited
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub by: Key,
    pub key: Key,
}

// `by` (a member) lets `key` claim a guest's name before `until` (log time)
#[derive(Clone, Copy, Debug)]
pub struct GuestInvite {
    pub by: Key,
    pub key: Key,
    pub until: u64,
}

#[derive(Clone, Debug)]
pub struct Names {
    // the fleet's owner, who approves admins: the fleet's key until the
    // first claim (it can only invite then), the first account from then on
    pub owner: Key,
    pub accounts: Vec<Account>,
    pub invited: Vec<Key>,
    pub requests: Vec<Request>,
    pub proposed: Vec<Key>,
    // accounts an admin removed: their names stay held, they act no more
    pub removed: Vec<Key>,
    // members' open guest invites; each key is in `invited` too
    pub guest_invites: Vec<GuestInvite>,
    // the highest sequence number each key has used
    pub counters: Vec<Counter>,
    // log time of the latest entry
    pub now: u64,
}

#[derive(Clone, Debug)]
pub enum Action {
    // signer takes a name: invited (or the owner), and no account yet
    Claim(Name),
    // signer's account changes name; the old one stays its own
    Rename(Name),
    // an admin lets this key claim a name (before any account, the fleet's
    // key, whose newest invite is the only one open)
    Invite(Key),
    // a member asks for this key to be invited
    RequestInvite(Key),
    // an admin proposes this account as an admin
    ProposeAdmin(Key),
    // the fleet's owner approves a proposed admin
    ApproveAdmin(Key),
    // an admin declines the open requests to invite this key
    DeclineRequest(Key),
    // the signer's account signed in: what organisations count as active
    Heartbeat,
    // an admin takes back an open invite of this key
    CancelInvite(Key),
    // an admin makes this admin a member again (never the owner)
    Demote(Key),
    // an admin removes this account from the fleet (never the owner)
    Remove(Key),
    // a member founds an organisation: its name, and its key (an unused id)
    Found(Name, Key),
    // a member lets this key claim a guest's name: the key a link's secret makes
    InviteGuest(Key),
    // a guest closes its own account: its names stay held, it acts no more
    Close,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub signer: Key,
    pub seq: u64,
    pub action: Action,
    // Log time in seconds, stamped by the Worker when it takes the entry in
    // (not signed: the signer cannot know it). Untrusted but monotone: an entry
    // earlier than the one before is refused, so a lying Worker can at most
    // let one account's own signed renames come sooner.
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    // the sequence number is not above the signer's last one
    Replayed,
    BadName,
    NameHeld,
    NotInvited,
    HasAccount,
    NoAccount,
    NotAdmin,
    NotOwner,
    NotProposed,
    AlreadyAdmin,
    AlreadyInvited,
    AlreadyRequested,
    SameName,
    // log time went backwards
    Stale,
    // renamed less than RENAME_GAP ago
    TooSoon,
    // already MAX_OLD_NAMES earlier names
    TooManyNames,
    // already MAX_OPEN_REQUESTS open requests
    TooManyRequests,
    NotRequested,
    // the owner is never made a member or removed
    IsOwner,
    // the account is not an admin
    NotAnAdmin,
    // the account was removed
    Removed,
    // the key is already in the log
    KeyInUse,
    // MAX_FOUNDED organisations already
    TooManyFounded,
    // MAX_GUESTS guests and open guest invites already
    TooManyGuests,
    // the guest invite is past GUEST_INVITE_LIFE
    Expired,
    // only a guest closes its own account
    NotAGuest,
}

pub fn new_names(owner: Key) -> Names {
    Names {
        owner,
        accounts: Vec::new(),
        invited: Vec::new(),
        requests: Vec::new(),
        proposed: Vec::new(),
        removed: Vec::new(),
        guest_invites: Vec::new(),
        counters: Vec::new(),
        now: 0,
    }
}

pub fn same_key(a: &Key, b: &Key) -> bool {
    let mut i = 0;
    while i < 32 {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub fn contains_key(v: &[Key], k: &Key) -> bool {
    let mut i = 0;
    while i < v.len() {
        if same_key(&v[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

fn in_names(v: &[Name], n: &[u8]) -> bool {
    let mut i = 0;
    while i < v.len() {
        if same(v[i].bytes(), n) {
            return true;
        }
        i += 1;
    }
    false
}

// the account's current name or one of its earlier ones
pub fn holds(a: &Account, n: &[u8]) -> bool {
    same(a.name.bytes(), n) || in_names(&a.old, n)
}

// which account holds the name, if any
pub fn holder(accounts: &[Account], n: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < accounts.len() {
        if holds(&accounts[i], n) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn account_of(accounts: &[Account], k: &Key) -> Option<usize> {
    let mut i = 0;
    while i < accounts.len() {
        if same_key(&accounts[i].key, k) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn last_seq(counters: &[Counter], k: &Key) -> u64 {
    let mut i = 0;
    while i < counters.len() {
        if same_key(&counters[i].key, k) {
            return counters[i].last;
        }
        i += 1;
    }
    0
}

// (a field borrowed inside a counting loop does not translate: proofs/code/BLOCKERS.md)
fn request_by(r: &Request, k: &Key) -> bool {
    same_key(&r.by, k)
}

fn request_for(r: &Request, k: &Key) -> bool {
    same_key(&r.key, k)
}

// open requests made by `by`
pub fn open_requests(v: &[Request], by: &Key) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < v.len() {
        if request_by(&v[i], by) {
            n += 1;
        }
        i += 1;
    }
    n
}

// the requests that do not name `k`, in order
fn without_requests(v: &[Request], k: &Key) -> Vec<Request> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if !request_for(&v[i], k) {
            out.push(v[i]);
        }
        i += 1;
    }
    out
}

fn requested(v: &[Request], k: &Key) -> bool {
    let mut i = 0;
    while i < v.len() {
        if request_for(&v[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// whether an admin removed the account
pub fn is_removed(s: &Names, k: &Key) -> bool {
    contains_key(&s.removed, k)
}

pub fn is_person(a: &Account) -> bool {
    matches!(a.kind, Kind::Person)
}

pub fn is_guest_account(a: &Account) -> bool {
    matches!(a.kind, Kind::Guest(_))
}

fn is_org(a: &Account) -> bool {
    matches!(a.kind, Kind::Organisation(_))
}

// a guest's account, not closed or removed
pub fn is_guest(s: &Names, k: &Key) -> bool {
    match account_of(&s.accounts, k) {
        Some(i) => is_guest_account(&s.accounts[i]) && !is_removed(s, k),
        None => false,
    }
}

fn guest_invite_for(g: &GuestInvite, k: &Key) -> bool {
    same_key(&g.key, k)
}

fn guest_invite_by(g: &GuestInvite, k: &Key) -> bool {
    same_key(&g.by, k)
}

// the open guest invite of `k`, if any
pub fn guest_invite_of(v: &[GuestInvite], k: &Key) -> Option<usize> {
    let mut i = 0;
    while i < v.len() {
        if guest_invite_for(&v[i], k) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// guest invites `by` has open at time `at`
pub fn open_guest_invites(v: &[GuestInvite], by: &Key, at: u64) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < v.len() {
        if guest_invite_by(&v[i], by) && at < v[i].until {
            n += 1;
        }
        i += 1;
    }
    n
}

// live guest accounts `by`'s invites made: guests, not closed or removed
pub fn guests_of(s: &Names, by: &Key) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < s.accounts.len() {
        if guest_by(&s.accounts[i], by) && !is_removed(s, &s.accounts[i].key) {
            n += 1;
        }
        i += 1;
    }
    n
}

// guest accounts `by`'s invites made in the GUEST_WINDOW before `at`, closed
// and removed ones included
pub fn recent_guests(s: &Names, by: &Key, at: u64) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < s.accounts.len() {
        if guest_by(&s.accounts[i], by) && at < s.accounts[i].seen.saturating_add(GUEST_WINDOW) {
            n += 1;
        }
        i += 1;
    }
    n
}

fn guest_by(a: &Account, by: &Key) -> bool {
    match a.kind {
        Kind::Guest(b) => same_key(&b, by),
        _ => false,
    }
}

// the guest invites `by` did not make, in order
fn without_guest_invites_by(v: &[GuestInvite], by: &Key) -> Vec<GuestInvite> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if !guest_invite_by(&v[i], by) {
            out.push(v[i]);
        }
        i += 1;
    }
    out
}

// the invited keys but those of `by`'s open guest invites, in order: a
// removed member's guest invites go, and with them their keys' right to claim
fn without_invited_guests_of(invited: &[Key], v: &[GuestInvite], by: &Key) -> Vec<Key> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < invited.len() {
        let gone = match guest_invite_of(v, &invited[i]) {
            Some(j) => guest_invite_by(&v[j], by),
            None => false,
        };
        if !gone {
            out.push(invited[i]);
        }
        i += 1;
    }
    out
}

// the guest invites that are not of `k`, in order
fn without_guest_invite(v: &[GuestInvite], k: &Key) -> Vec<GuestInvite> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if !guest_invite_for(&v[i], k) {
            out.push(v[i]);
        }
        i += 1;
    }
    out
}

// a member: a person's account, and not removed. Every check of membership
// asks this, so none can miss a removal (an account's key stays in `accounts`
// for good) and no organisation counts as one
pub fn is_member(s: &Names, k: &Key) -> bool {
    match account_of(&s.accounts, k) {
        Some(i) => is_person(&s.accounts[i]) && !is_removed(s, k),
        None => false,
    }
}

// the organisations `k` founded
pub fn founded(accounts: &[Account], k: &Key) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < accounts.len() {
        let kind = accounts[i].kind;
        match kind {
            Kind::Organisation(f) => {
                if same_key(&f, k) {
                    n += 1;
                }
            }
            Kind::Person => {}
            Kind::Guest(_) => {}
        }
        i += 1;
    }
    n
}

// whether the log names `k` anywhere: the owner, an account, an invite, a
// request, a proposal
pub fn key_in_log(s: &Names, k: &Key) -> bool {
    same_key(&s.owner, k)
        || !matches!(account_of(&s.accounts, k), None)
        || contains_key(&s.invited, k)
        || requested(&s.requests, k)
        || contains_key(&s.proposed, k)
}

// the owner's key, or an admin's account
pub fn is_admin(s: &Names, k: &Key) -> bool {
    if same_key(&s.owner, k) {
        return true;
    }
    match account_of(&s.accounts, k) {
        Some(i) => s.accounts[i].admin,
        None => false,
    }
}

// the owner, or an invited key
fn may_join(s: &Names, k: &Key) -> bool {
    same_key(&s.owner, k) || contains_key(&s.invited, k)
}

// a guest invite lapses GUEST_INVITE_LIFE after it was made, and holds only
// while its maker is a member
fn guest_invite_live(s: &Names, signer: &Key, at: u64) -> Result<(), Refused> {
    match guest_invite_of(&s.guest_invites, signer) {
        Some(i) => {
            if at >= s.guest_invites[i].until {
                return Err(Refused::Expired);
            }
            if !is_member(s, &s.guest_invites[i].by) {
                return Err(Refused::NotInvited);
            }
        }
        None => {}
    }
    Ok(())
}

fn check_claim(s: &Names, signer: &Key, n: &Name, at: u64) -> Result<(), Refused> {
    if !standing(n.bytes()) {
        return Err(Refused::BadName);
    }
    if !matches!(account_of(&s.accounts, signer), None) {
        return Err(Refused::HasAccount);
    }
    if !may_join(s, signer) {
        return Err(Refused::NotInvited);
    }
    guest_invite_live(s, signer, at)?;
    if !matches!(holder(&s.accounts, n.bytes()), None) {
        return Err(Refused::NameHeld);
    }
    Ok(())
}

// whether account `a` may rename at time `at`
fn rename_allowed(a: &Account, at: u64) -> Result<(), Refused> {
    if a.old.len() >= MAX_OLD_NAMES {
        return Err(Refused::TooManyNames);
    }
    if a.old.len() > 0 {
        match a.renamed_at.checked_add(RENAME_GAP) {
            Some(t) => {
                if at < t {
                    return Err(Refused::TooSoon);
                }
            }
            None => return Err(Refused::TooSoon),
        }
    }
    Ok(())
}

fn check_rename(s: &Names, signer: &Key, n: &Name, at: u64) -> Result<(), Refused> {
    if !standing(n.bytes()) {
        return Err(Refused::BadName);
    }
    let a = match account_of(&s.accounts, signer) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    // people and guests rename; an organisation's names are its founder's to choose
    if is_org(&s.accounts[a]) {
        return Err(Refused::NoAccount);
    }
    if is_removed(s, signer) {
        return Err(Refused::Removed);
    }
    if same(s.accounts[a].name.bytes(), n.bytes()) {
        return Err(Refused::SameName);
    }
    rename_allowed(&s.accounts[a], at)?;
    match holder(&s.accounts, n.bytes()) {
        Some(h) => {
            if h != a {
                return Err(Refused::NameHeld);
            }
        }
        None => {}
    }
    Ok(())
}

fn check_found(s: &Names, signer: &Key, n: &Name, org: &Key) -> Result<(), Refused> {
    if !is_member(s, signer) {
        if is_removed(s, signer) {
            return Err(Refused::Removed);
        }
        return Err(Refused::NoAccount);
    }
    if !standing(n.bytes()) {
        return Err(Refused::BadName);
    }
    if key_in_log(s, org) {
        return Err(Refused::KeyInUse);
    }
    if !matches!(holder(&s.accounts, n.bytes()), None) {
        return Err(Refused::NameHeld);
    }
    if founded(&s.accounts, signer) >= MAX_FOUNDED {
        return Err(Refused::TooManyFounded);
    }
    Ok(())
}

fn check_invite(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    if !matches!(account_of(&s.accounts, k), None) {
        return Err(Refused::HasAccount);
    }
    if contains_key(&s.invited, k) {
        return Err(Refused::AlreadyInvited);
    }
    Ok(())
}

// a member's own invite is enough for a guest: no admin, at most
// MAX_GUESTS live guests and open invites, each for a key nobody uses
fn check_invite_guest(s: &Names, signer: &Key, k: &Key, at: u64) -> Result<(), Refused> {
    if !is_member(s, signer) {
        if is_removed(s, signer) {
            return Err(Refused::Removed);
        }
        return Err(Refused::NoAccount);
    }
    if key_in_log(s, k) {
        return Err(Refused::KeyInUse);
    }
    let brought = guests_of(s, signer);
    if brought >= MAX_GUESTS {
        return Err(Refused::TooManyGuests);
    }
    let open = open_guest_invites(&s.guest_invites, signer, at);
    if open >= MAX_GUESTS - brought {
        return Err(Refused::TooManyGuests);
    }
    let recent = recent_guests(s, signer, at);
    if recent >= MAX_GUESTS {
        return Err(Refused::TooManyGuests);
    }
    if open >= MAX_GUESTS - recent {
        return Err(Refused::TooManyGuests);
    }
    Ok(())
}

fn check_close(s: &Names, signer: &Key) -> Result<(), Refused> {
    if same_key(&s.owner, signer) {
        return Err(Refused::IsOwner);
    }
    let a = match account_of(&s.accounts, signer) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if !is_guest_account(&s.accounts[a]) {
        return Err(Refused::NotAGuest);
    }
    if is_removed(s, signer) {
        return Err(Refused::Removed);
    }
    Ok(())
}

fn check_request(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_member(s, signer) {
        if is_removed(s, signer) {
            return Err(Refused::Removed);
        }
        return Err(Refused::NoAccount);
    }
    if !matches!(account_of(&s.accounts, k), None) {
        return Err(Refused::HasAccount);
    }
    if contains_key(&s.invited, k) {
        return Err(Refused::AlreadyInvited);
    }
    if requested(&s.requests, k) {
        return Err(Refused::AlreadyRequested);
    }
    if open_requests(&s.requests, signer) >= MAX_OPEN_REQUESTS {
        return Err(Refused::TooManyRequests);
    }
    Ok(())
}

fn heartbeat_allowed(a: &Account, at: u64) -> Result<(), Refused> {
    match a.seen.checked_add(HEARTBEAT_GAP) {
        Some(t) => {
            if at < t {
                return Err(Refused::TooSoon);
            }
        }
        None => return Err(Refused::TooSoon),
    }
    Ok(())
}

fn check_heartbeat(s: &Names, signer: &Key, at: u64) -> Result<(), Refused> {
    let a = match account_of(&s.accounts, signer) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if !is_person(&s.accounts[a]) {
        return Err(Refused::NoAccount);
    }
    if is_removed(s, signer) {
        return Err(Refused::Removed);
    }
    heartbeat_allowed(&s.accounts[a], at)
}

fn check_decline(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    if !requested(&s.requests, k) {
        return Err(Refused::NotRequested);
    }
    Ok(())
}

fn check_propose(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    let a = match account_of(&s.accounts, k) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if !is_person(&s.accounts[a]) {
        return Err(Refused::NoAccount);
    }
    if s.accounts[a].admin {
        return Err(Refused::AlreadyAdmin);
    }
    if is_removed(s, k) {
        return Err(Refused::Removed);
    }
    if contains_key(&s.proposed, k) {
        return Err(Refused::AlreadyRequested);
    }
    Ok(())
}

fn check_approve(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !same_key(&s.owner, signer) {
        return Err(Refused::NotOwner);
    }
    let a = match account_of(&s.accounts, k) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if s.accounts[a].admin {
        return Err(Refused::AlreadyAdmin);
    }
    if is_removed(s, k) {
        return Err(Refused::Removed);
    }
    if !contains_key(&s.proposed, k) {
        return Err(Refused::NotProposed);
    }
    Ok(())
}

fn check_cancel(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    if !contains_key(&s.invited, k) {
        return Err(Refused::NotInvited);
    }
    // a used invite's key is its account's: only an open invite is cancelled
    match account_of(&s.accounts, k) {
        Some(_) => Err(Refused::HasAccount),
        None => Ok(()),
    }
}

fn check_demote(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    let a = match account_of(&s.accounts, k) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if same_key(&s.owner, k) {
        return Err(Refused::IsOwner);
    }
    if !s.accounts[a].admin {
        return Err(Refused::NotAnAdmin);
    }
    Ok(())
}

fn check_remove(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    if matches!(account_of(&s.accounts, k), None) {
        return Err(Refused::NoAccount);
    }
    if same_key(&s.owner, k) {
        return Err(Refused::IsOwner);
    }
    if is_removed(s, k) {
        return Err(Refused::Removed);
    }
    Ok(())
}

// whether the entry may be applied: replay and time first, then the action's own rules
pub fn check(s: &Names, e: &Entry) -> Result<(), Refused> {
    if e.seq <= last_seq(&s.counters, &e.signer) {
        return Err(Refused::Replayed);
    }
    if e.at < s.now {
        return Err(Refused::Stale);
    }
    match &e.action {
        Action::Claim(n) => check_claim(s, &e.signer, n, e.at),
        Action::Rename(n) => check_rename(s, &e.signer, n, e.at),
        Action::Invite(k) => check_invite(s, &e.signer, k),
        Action::RequestInvite(k) => check_request(s, &e.signer, k),
        Action::ProposeAdmin(k) => check_propose(s, &e.signer, k),
        Action::ApproveAdmin(k) => check_approve(s, &e.signer, k),
        Action::DeclineRequest(k) => check_decline(s, &e.signer, k),
        Action::Heartbeat => check_heartbeat(s, &e.signer, e.at),
        Action::CancelInvite(k) => check_cancel(s, &e.signer, k),
        Action::Demote(k) => check_demote(s, &e.signer, k),
        Action::Remove(k) => check_remove(s, &e.signer, k),
        Action::Found(n, k) => check_found(s, &e.signer, n, k),
        Action::InviteGuest(k) => check_invite_guest(s, &e.signer, k, e.at),
        Action::Close => check_close(s, &e.signer),
    }
}

// A new entry's names meet today's rule (`valid`); `check` asks only that a
// name stands, the rule of the log's first records
pub fn fresh(e: &Entry) -> Result<(), Refused> {
    match &e.action {
        Action::Claim(n) => {
            if !valid(n.bytes()) {
                return Err(Refused::BadName);
            }
        }
        Action::Rename(n) => {
            if !valid(n.bytes()) {
                return Err(Refused::BadName);
            }
        }
        Action::Found(n, _) => {
            if !valid(n.bytes()) {
                return Err(Refused::BadName);
            }
        }
        _ => {}
    }
    Ok(())
}

// The log's records before this index were taken under the first rule and
// need only stand; every later one is held to today's rule on replay too, so a
// Worker cannot slip a refused name in after the rule grew
pub const RULE_CUTOVER: u64 = 3;

// the name rule the record at `index` of the log meets
pub fn fresh_at(e: &Entry, index: u64) -> Result<(), Refused> {
    if index < RULE_CUTOVER {
        Ok(())
    } else {
        fresh(e)
    }
}

// whether a new entry may be added to the log
pub fn admit(s: &Names, e: &Entry) -> Result<(), Refused> {
    fresh(e)?;
    check(s, e)
}

fn set_seq(counters: &mut Vec<Counter>, k: &Key, seq: u64) {
    let mut i = 0;
    while i < counters.len() {
        if same_key(&counters[i].key, k) {
            counters[i].last = seq;
            return;
        }
        i += 1;
    }
    counters.push(Counter { key: *k, last: seq });
}

fn rename_account(accounts: &mut Vec<Account>, a: usize, n: &Name, at: u64) {
    if a < accounts.len() {
        let was = accounts[a].name.clone();
        accounts[a].old.push(was);
        accounts[a].name = n.clone();
        accounts[a].renamed_at = at;
    }
}

fn mark_seen(accounts: &mut Vec<Account>, a: usize, at: u64) {
    if a < accounts.len() {
        accounts[a].seen = at;
    }
}

fn make_admin(accounts: &mut Vec<Account>, a: usize) {
    if a < accounts.len() {
        accounts[a].admin = true;
    }
}

fn make_member(accounts: &mut Vec<Account>, a: usize) {
    if a < accounts.len() {
        accounts[a].admin = false;
    }
}

// the keys of `v` but `k`, in order
fn without_key(v: &[Key], k: &Key) -> Vec<Key> {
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

// what an entry `check` allowed does; it changes nothing outside the action
fn effect(s: &mut Names, e: &Entry) {
    match &e.action {
        Action::Claim(n) => {
            // the first account is the owner: the fleet's key has no say after
            // it, and no other first invite is left open
            if s.accounts.len() == 0 {
                s.owner = e.signer;
                s.invited = Vec::new();
            }
            let admin = same_key(&s.owner, &e.signer);
            // a guest invite makes a guest, by the member who made it
            let kind = match guest_invite_of(&s.guest_invites, &e.signer) {
                Some(i) => Kind::Guest(s.guest_invites[i].by),
                None => Kind::Person,
            };
            s.guest_invites = without_guest_invite(&s.guest_invites, &e.signer);
            s.accounts.push(Account {
                key: e.signer,
                kind,
                name: n.clone(),
                old: Vec::new(),
                admin,
                renamed_at: 0,
                seen: e.at,
            });
        }
        Action::Rename(n) => match account_of(&s.accounts, &e.signer) {
            Some(a) => rename_account(&mut s.accounts, a, n, e.at),
            None => {}
        },
        Action::Invite(k) => {
            // before any account only the fleet's key invites: one first
            // invite open at a time, a new one replacing it
            if s.accounts.len() == 0 {
                s.invited = Vec::new();
            }
            s.invited.push(*k);
            // the invite answers any requests for this key
            s.requests = without_requests(&s.requests, k);
        }
        Action::RequestInvite(k) => s.requests.push(Request {
            by: e.signer,
            key: *k,
        }),
        Action::ProposeAdmin(k) => s.proposed.push(*k),
        Action::ApproveAdmin(k) => match account_of(&s.accounts, k) {
            Some(a) => make_admin(&mut s.accounts, a),
            None => {}
        },
        Action::DeclineRequest(k) => s.requests = without_requests(&s.requests, k),
        Action::Heartbeat => match account_of(&s.accounts, &e.signer) {
            Some(a) => mark_seen(&mut s.accounts, a, e.at),
            None => {}
        },
        Action::CancelInvite(k) => {
            s.invited = without_key(&s.invited, k);
            s.guest_invites = without_guest_invite(&s.guest_invites, k);
        }
        // made a member again: proposed again from scratch, if at all
        Action::Demote(k) => {
            match account_of(&s.accounts, k) {
                Some(a) => make_member(&mut s.accounts, a),
                None => {}
            }
            s.proposed = without_key(&s.proposed, k);
        }
        Action::Remove(k) => {
            match account_of(&s.accounts, k) {
                Some(a) => make_member(&mut s.accounts, a),
                None => {}
            }
            s.proposed = without_key(&s.proposed, k);
            s.removed.push(*k);
            // a removed member's open guest invites go with them
            s.invited = without_invited_guests_of(&s.invited, &s.guest_invites, k);
            s.guest_invites = without_guest_invites_by(&s.guest_invites, k);
        }
        Action::Found(n, k) => s.accounts.push(Account {
            key: *k,
            kind: Kind::Organisation(e.signer),
            name: n.clone(),
            old: Vec::new(),
            admin: false,
            renamed_at: 0,
            seen: e.at,
        }),
        Action::InviteGuest(k) => {
            s.invited.push(*k);
            s.guest_invites.push(GuestInvite {
                by: e.signer,
                key: *k,
                until: e.at.saturating_add(GUEST_INVITE_LIFE),
            });
        }
        Action::Close => s.removed.push(e.signer),
    }
}

// apply one entry, or change nothing and say why not
pub fn apply(s: &mut Names, e: &Entry) -> Result<(), Refused> {
    check(s, e)?;
    effect(s, e);
    set_seq(&mut s.counters, &e.signer, e.seq);
    s.now = e.at;
    Ok(())
}

// a client's check of the whole log: every entry must apply, in order
pub fn replay(owner: Key, entries: &[Entry]) -> Result<Names, (usize, Refused)> {
    let mut s = new_names(owner);
    let mut i = 0;
    while i < entries.len() {
        match apply(&mut s, &entries[i]) {
            Ok(()) => {}
            Err(r) => return Err((i, r)),
        }
        i += 1;
    }
    Ok(s)
}
