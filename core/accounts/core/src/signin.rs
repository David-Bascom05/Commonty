// Ways in (docs/design/accounts.md, Signing in and Losing things). An
// account in the names log is a key: the key its invite named, or the fleet
// owner's. At sign-up it registers its ways in: its root (the storage owner
// key, which the recovery key holds) and its first way, a device. Later ways
// (devices, security keys, passkeys, a password) are added and removed by
// any way already in. From registration on, the account speaks only through
// its root or a listed way: whatever key its invite named no longer counts,
// and a removed way never comes back, so a revoked device is refused for good.
// The root itself is replaced only by the root (`Root`, the recovery key
// replaced: docs/design/storage.md): co-signed by the new root, a key nobody
// uses; the old root joins the removed keys and speaks for nobody again. The
// account's storage name, the first root, stays (`storage`).
// Every key speaks for at most one account. A key is added only when it
// co-signed the step (`proven`, checked by the caller like every signature),
// so nobody lists someone else's key, and a removal is never refused for
// room: growth is bounded when adding. An account an admin removed from the
// names log speaks no more at all: nothing it signs is taken, no way is added
// or removed, and its ways are dropped (`drop_ways`), never to come back.

use crate::log::{account_of, contains_key, is_member, is_removed, same_key, Action, Entry, Key, Names, Request};

pub const DEVICE: u8 = 0;
pub const SECURITY_KEY: u8 = 1;
pub const PASSKEY: u8 = 2;
pub const PASSWORD: u8 = 3;

// at most this many ways listed at once, so the log stays small
pub const MAX_WAYS: usize = 32;
// and at most this many ways ever added (listed and removed), so the state
// stays small; removing is never refused for it
pub const MAX_KEYS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub key: Key,
    pub kind: u8,
}

#[derive(Clone, Debug)]
pub struct Ways {
    // the names log's account key
    pub account: Key,
    // the root in force: the recovery key speaks with it
    pub root: Key,
    // the account's name in storage: the first root, kept when the root moves
    pub storage: Key,
    pub ways: Vec<Way>,
    pub removed: Vec<Key>,
    // the highest sequence number of the account's sign-in steps
    pub last: u64,
}

#[derive(Clone, Debug)]
pub struct SignIn {
    pub accounts: Vec<Ways>,
}

#[derive(Clone, Copy, Debug)]
pub enum Change {
    // the account's root and its first way, once, signed by the account's key
    Register(Key, Way),
    Add(Way),
    Remove(Key),
    // the root handed over to a new key, by the root in force alone
    Root(Key),
}

#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub account: Key,
    // the key that signed: the root or a listed way (the account's key for Register)
    pub by: Key,
    pub seq: u64,
    pub change: Change,
    // every key the step adds, besides the account's own, co-signed it
    pub proven: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInRefused {
    Replayed,
    NoAccount,
    Registered,
    NotRegistered,
    // the signer does not speak for the account
    NotSpeaker,
    // the key already speaks for an account, or did
    Taken,
    NotListed,
    // a way does not remove itself
    Itself,
    BadKind,
    TooManyWays,
    // a key the step adds did not co-sign it
    NotProven,
    // the account was removed from the names log
    Removed,
}

pub fn new_sign_in() -> SignIn {
    SignIn {
        accounts: Vec::new(),
    }
}

fn kind_ok(k: u8) -> bool {
    k <= PASSWORD
}

fn way_is(w: &Way, k: &Key) -> bool {
    same_key(&w.key, k)
}

pub fn listed(ways: &[Way], k: &Key) -> bool {
    let mut i = 0;
    while i < ways.len() {
        if way_is(&ways[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// the registration of an account, by its names-log key
pub fn find(s: &SignIn, account: &Key) -> Option<usize> {
    let mut i = 0;
    while i < s.accounts.len() {
        if same_key(&s.accounts[i].account, account) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// the root or a listed way
pub fn speaks(w: &Ways, by: &Key) -> bool {
    same_key(&w.root, by) || listed(&w.ways, by)
}

fn uses(w: &Ways, k: &Key) -> bool {
    same_key(&w.account, k) || speaks(w, k) || contains_key(&w.removed, k)
}

// the key is some registration's account, root, way or removed way
pub fn taken(s: &SignIn, k: &Key) -> bool {
    let mut i = 0;
    while i < s.accounts.len() {
        if uses(&s.accounts[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// whether `by` may sign for the names-log key `signer`: once registered, only
// its root and its ways; before, the key itself; once removed, nobody
pub fn speaker_ok(s: &SignIn, names: &Names, signer: &Key, by: &Key) -> bool {
    if is_removed(names, signer) {
        return false;
    }
    match find(s, signer) {
        Some(i) => speaks(&s.accounts[i], by),
        None => same_key(signer, by),
    }
}

fn request_names(r: &Request, k: &Key) -> bool {
    same_key(&r.key, k)
}

// an open request for the key to be invited
pub fn asked_for(names: &Names, k: &Key) -> bool {
    let mut i = 0;
    while i < names.requests.len() {
        if request_names(&names.requests[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// the key is in the names log: an account, the owner, invited or asked for
pub fn named(names: &Names, k: &Key) -> bool {
    if same_key(&names.owner, k) {
        return true;
    }
    if contains_key(&names.invited, k) {
        return true;
    }
    if asked_for(names, k) {
        return true;
    }
    has_account(names, k)
}

// (a match inside `||` does not translate for Aeneas)
fn has_account(names: &Names, k: &Key) -> bool {
    !matches!(account_of(&names.accounts, k), None)
}

// a key no account is using: anything else invited or claiming would let one
// key speak for two accounts
fn fresh(s: &SignIn, names: &Names, k: &Key) -> bool {
    !taken(s, k) && matches!(account_of(&names.accounts, k), None)
}

// a key that may become a way in: nobody's, and not waiting in the names log
// to become someone's
fn free_way(s: &SignIn, names: &Names, k: &Key) -> bool {
    !taken(s, k) && !named(names, k)
}

// The sign-in rule on a names-log entry, beside log::check: who signed it
// speaks for its signer, and no key in use by an account is invited or claims.
pub fn check_entry(s: &SignIn, names: &Names, e: &Entry, by: &Key) -> Result<(), SignInRefused> {
    if !speaker_ok(s, names, &e.signer, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    match &e.action {
        Action::Invite(k) => {
            if !fresh(s, names, k) {
                return Err(SignInRefused::Taken);
            }
        }
        Action::RequestInvite(k) => {
            if !fresh(s, names, k) {
                return Err(SignInRefused::Taken);
            }
        }
        Action::Claim(_) => {
            if taken(s, &e.signer) {
                return Err(SignInRefused::Taken);
            }
        }
        _ => {}
    }
    Ok(())
}

fn check_register(
    s: &SignIn,
    names: &Names,
    st: &Step,
    root: &Key,
    w: &Way,
) -> Result<(), SignInRefused> {
    if !is_member(names, &st.account) {
        return Err(SignInRefused::NoAccount);
    }
    if !matches!(find(s, &st.account), None) {
        return Err(SignInRefused::Registered);
    }
    if !same_key(&st.by, &st.account) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !kind_ok(w.kind) {
        return Err(SignInRefused::BadKind);
    }
    if !st.proven {
        return Err(SignInRefused::NotProven);
    }
    if same_key(root, &w.key) || !free_way(s, names, &w.key) {
        return Err(SignInRefused::Taken);
    }
    // the account's own key may be its root (the fleet owner's is); any
    // other root is a key nobody uses
    if !same_key(root, &st.account) && !free_way(s, names, root) {
        return Err(SignInRefused::Taken);
    }
    Ok(())
}

fn check_add(
    s: &SignIn,
    names: &Names,
    a: usize,
    w: &Way,
    by: &Key,
    proven: bool,
) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !kind_ok(w.kind) {
        return Err(SignInRefused::BadKind);
    }
    if !proven {
        return Err(SignInRefused::NotProven);
    }
    if !free_way(s, names, &w.key) {
        return Err(SignInRefused::Taken);
    }
    if s.accounts[a].ways.len() >= MAX_WAYS {
        return Err(SignInRefused::TooManyWays);
    }
    if s.accounts[a].ways.len() + s.accounts[a].removed.len() >= MAX_KEYS {
        return Err(SignInRefused::TooManyWays);
    }
    Ok(())
}

// A new root: only the root in force hands over, co-signed by the new one,
// which must be a key nobody uses or waits for; the old one is kept among the
// removed, bounded like an added way
fn check_root(
    s: &SignIn,
    names: &Names,
    a: usize,
    k: &Key,
    by: &Key,
    proven: bool,
) -> Result<(), SignInRefused> {
    if !same_key(&s.accounts[a].root, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !proven {
        return Err(SignInRefused::NotProven);
    }
    if !free_way(s, names, k) {
        return Err(SignInRefused::Taken);
    }
    // never more than MAX_WAYS are listed; the check keeps the sum below in range
    if s.accounts[a].ways.len() > MAX_WAYS {
        return Err(SignInRefused::TooManyWays);
    }
    if s.accounts[a].ways.len() + s.accounts[a].removed.len() >= MAX_KEYS {
        return Err(SignInRefused::TooManyWays);
    }
    Ok(())
}

fn check_remove(s: &SignIn, a: usize, k: &Key, by: &Key) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !listed(&s.accounts[a].ways, k) {
        return Err(SignInRefused::NotListed);
    }
    if same_key(k, by) {
        return Err(SignInRefused::Itself);
    }
    Ok(())
}

pub fn check(s: &SignIn, names: &Names, st: &Step) -> Result<(), SignInRefused> {
    if is_removed(names, &st.account) {
        return Err(SignInRefused::Removed);
    }
    match &st.change {
        Change::Register(root, w) => check_register(s, names, st, root, w),
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => {
                if st.seq <= s.accounts[a].last {
                    return Err(SignInRefused::Replayed);
                }
                check_add(s, names, a, w, &st.by, st.proven)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => {
                if st.seq <= s.accounts[a].last {
                    return Err(SignInRefused::Replayed);
                }
                check_remove(s, a, k, &st.by)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Root(k) => match find(s, &st.account) {
            Some(a) => {
                if st.seq <= s.accounts[a].last {
                    return Err(SignInRefused::Replayed);
                }
                check_root(s, names, a, k, &st.by, st.proven)
            }
            None => Err(SignInRefused::NotRegistered),
        },
    }
}

fn without(ways: &[Way], k: &Key) -> Vec<Way> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < ways.len() {
        if !way_is(&ways[i], k) {
            out.push(ways[i]);
        }
        i += 1;
    }
    out
}

fn add_way(accounts: &mut Vec<Ways>, a: usize, w: &Way, seq: u64) {
    if a < accounts.len() {
        accounts[a].ways.push(*w);
        accounts[a].last = seq;
    }
}

fn move_root(accounts: &mut Vec<Ways>, a: usize, k: &Key, seq: u64) {
    if a < accounts.len() {
        let old = accounts[a].root;
        accounts[a].removed.push(old);
        accounts[a].root = *k;
        accounts[a].last = seq;
    }
}

fn remove_way(accounts: &mut Vec<Ways>, a: usize, k: &Key, seq: u64) {
    if a < accounts.len() {
        let rest = without(&accounts[a].ways, k);
        accounts[a].ways = rest;
        accounts[a].removed.push(*k);
        accounts[a].last = seq;
    }
}

fn effect(s: &mut SignIn, st: &Step) {
    match &st.change {
        Change::Register(root, w) => {
            let mut ways = Vec::new();
            ways.push(*w);
            s.accounts.push(Ways {
                account: st.account,
                root: *root,
                storage: *root,
                ways,
                removed: Vec::new(),
                last: st.seq,
            });
        }
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => add_way(&mut s.accounts, a, w, st.seq),
            None => {}
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => remove_way(&mut s.accounts, a, k, st.seq),
            None => {}
        },
        Change::Root(k) => match find(s, &st.account) {
            Some(a) => move_root(&mut s.accounts, a, k, st.seq),
            None => {}
        },
    }
}

// every way of a removed account dropped: each stays taken (in `removed`),
// so it never speaks for anyone again
fn drop_all(accounts: &mut Vec<Ways>, a: usize) {
    if a < accounts.len() {
        let mut i = 0;
        while i < accounts[a].ways.len() {
            let k = accounts[a].ways[i].key;
            accounts[a].removed.push(k);
            i += 1;
        }
        accounts[a].ways = Vec::new();
    }
}

// After the names log removed `account`: its ways go
pub fn drop_ways(s: &mut SignIn, account: &Key) {
    match find(s, account) {
        Some(a) => drop_all(&mut s.accounts, a),
        None => {}
    }
}

pub fn apply(s: &mut SignIn, names: &Names, st: &Step) -> Result<(), SignInRefused> {
    check(s, names, st)?;
    effect(s, st);
    Ok(())
}

fn counts(w: &Way) -> bool {
    w.kind != PASSWORD
}

fn count_ways(ways: &[Way]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < ways.len() {
        if counts(&ways[i]) {
            n += 1;
        }
        i += 1;
    }
    n
}

// the ways in besides the recovery key and a password (accounts.md: a device,
// a security key or a passkey); below 2 the account is reminded to add one
pub fn ways_in(s: &SignIn, account: &Key) -> usize {
    match find(s, account) {
        Some(a) => count_ways(&s.accounts[a].ways),
        None => 0,
    }
}

pub fn reminder(s: &SignIn, account: &Key) -> bool {
    ways_in(s, account) < 2
}
