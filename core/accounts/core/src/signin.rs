// Ways in (docs/design/accounts.md, Signing in and Losing things). An
// account in the names log is a key: the key its invite named, or the fleet
// owner's. At sign-up it registers its ways in: its root (the storage owner
// key, which the recovery key holds) and its first way, a device. Later ways
// (devices, security keys, passkeys, a password) are added and removed by
// any way already in. From registration on, the account speaks only through
// its root or a listed way: whatever key its invite named no longer counts,
// and a removed way never comes back, so a revoked device is refused for good.
// The root itself is replaced only by the root (`Root`, the recovery key
// replaced: docs/design/storage.md), witnessed by a vouched way and
// co-signed by the new root, a key nobody uses; the old root joins the
// removed keys and speaks for nobody again. The account's storage name, the
// first root, stays (`storage`).
//
// Vouched ways (docs/design/accounts.md, Losing things): the first way, and
// any a vouched way added. A way the root alone (or an unvouched way) added
// is not vouched, so a holder of the old recovery key alone vouches for
// nobody. The root or an unvouched way removes a vouched way only after
// asking and waiting `WAIT` of log time, and any step a vouched way signs
// meanwhile (`Contest`, or any other) cancels the asking: an owner with a
// device keeps it, an owner who lost every device waits and then removes the
// lost ones. With no vouched way left, any listed way witnesses the
// hand-over, which vouches for every way listed then.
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
// the same bound on each of an account's two counts of keys added
pub const MAX_ADDS: u64 = 256;
// how long the root or an unvouched way waits to remove a vouched way: a
// week of log time, for a device of the owner's to contest it (David's to
// tune: longer protects an owner away longer, shorter lets an owner with only
// the recovery key replace it sooner)
pub const WAIT: u64 = 7 * 24 * 3600;

// a vouched way the root or an unvouched way asked to remove, and when
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub key: Key,
    pub since: u64,
}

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
    // the ways a vouched way brought in, and those asked to be removed
    pub vouched: Vec<Key>,
    pub pending: Vec<Pending>,
    // keys a vouched way added, and keys the root or an unvouched way added
    // (since the last rotation): each bounded by MAX_KEYS on its own, so the
    // old recovery key's adds never use up the owner's
    pub vouched_adds: u64,
    pub other_adds: u64,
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
    // the root handed over to a new key, by the root in force, witnessed by
    // a vouched way (any way when none is vouched)
    Root(Key, Key),
    // a vouched way cancels every removal asked of a vouched way
    Contest,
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
    // log time, the Worker's stamp (not signed)
    pub at: u64,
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
    // a vouched way's removal asked by the root or an unvouched way: not yet
    Waiting,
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
    let adds = if contains_key(&s.accounts[a].vouched, by) {
        s.accounts[a].vouched_adds
    } else {
        s.accounts[a].other_adds
    };
    if adds >= MAX_ADDS {
        return Err(SignInRefused::TooManyWays);
    }
    Ok(())
}

fn pending_is(p: &Pending, k: &Key) -> bool {
    same_key(&p.key, k)
}

// when the removal of `k` was asked, if it was
pub fn pending_since(pending: &[Pending], k: &Key) -> Option<u64> {
    let mut i = 0;
    while i < pending.len() {
        if pending_is(&pending[i], k) {
            return Some(pending[i].since);
        }
        i += 1;
    }
    None
}

// whether a removal is only asked now: of a vouched way, by the root or an
// unvouched way, not asked before
fn only_asks(w: &Ways, k: &Key, by: &Key) -> bool {
    contains_key(&w.vouched, k)
        && !contains_key(&w.vouched, by)
        && matches!(pending_since(&w.pending, k), None)
}

// A new root: only the root in force hands over, co-signed by the new one,
// which must be a key nobody uses or waits for; the old one is kept among the
// removed, bounded like an added way
fn check_root(
    s: &SignIn,
    names: &Names,
    a: usize,
    k: &Key,
    witness: &Key,
    by: &Key,
    proven: bool,
) -> Result<(), SignInRefused> {
    if !same_key(&s.accounts[a].root, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !proven {
        return Err(SignInRefused::NotProven);
    }
    // a vouched way witnesses it, or any listed way when none is vouched
    if !listed(&s.accounts[a].ways, witness) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !s.accounts[a].vouched.is_empty() && !contains_key(&s.accounts[a].vouched, witness) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !free_way(s, names, k) {
        return Err(SignInRefused::Taken);
    }
    // no cap ever refuses a rotation
    Ok(())
}

fn check_remove(s: &SignIn, a: usize, k: &Key, by: &Key, at: u64) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !listed(&s.accounts[a].ways, k) {
        return Err(SignInRefused::NotListed);
    }
    if same_key(k, by) {
        return Err(SignInRefused::Itself);
    }
    // a vouched way, by the root or an unvouched way: asked, then removed
    // once the wait is over
    let w = &s.accounts[a];
    if contains_key(&w.vouched, k) && !contains_key(&w.vouched, by) {
        match pending_since(&w.pending, k) {
            Some(since) => {
                if at < since.saturating_add(WAIT) {
                    return Err(SignInRefused::Waiting);
                }
            }
            None => {}
        }
    }
    Ok(())
}

// the first rule: speaks, listed, not itself
fn check_remove_first(s: &SignIn, a: usize, k: &Key, by: &Key) -> Result<(), SignInRefused> {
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

fn check_contest(s: &SignIn, a: usize, by: &Key) -> Result<(), SignInRefused> {
    if !contains_key(&s.accounts[a].vouched, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    Ok(())
}

// each step the one after the last: no gaps, so no number skips ahead and
// freezes the account
fn next_seq(last: u64, seq: u64) -> bool {
    if last == u64::MAX {
        return false;
    }
    seq == last + 1
}

// The log's sign-in records before this index were taken under the first
// rules (numbers only rising, a removal done at once); every later one meets
// today's, on replay too. Anything today's rules take, the first take too.
pub const SIGNIN_CUTOVER: u64 = 3;

// the first rules' order: a number above the last
fn seq_ok(last: u64, seq: u64, legacy: bool) -> bool {
    if legacy {
        return seq > last;
    }
    next_seq(last, seq)
}

pub fn check(s: &SignIn, names: &Names, st: &Step) -> Result<(), SignInRefused> {
    check_rules(s, names, st, false)
}

pub fn check_rules(s: &SignIn, names: &Names, st: &Step, legacy: bool) -> Result<(), SignInRefused> {
    if is_removed(names, &st.account) {
        return Err(SignInRefused::Removed);
    }
    match &st.change {
        Change::Register(root, w) => check_register(s, names, st, root, w),
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_add(s, names, a, w, &st.by, st.proven)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                if legacy {
                    return check_remove_first(s, a, k, &st.by);
                }
                check_remove(s, a, k, &st.by, st.at)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        // no sequence number: the root in force signs it, and the old one is
        // removed by it, so it never applies twice, and no other step stales it
        Change::Root(k, w) => match find(s, &st.account) {
            Some(a) => {
                check_root(s, names, a, k, w, &st.by, st.proven)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Contest => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_contest(s, a, &st.by)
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

fn add_way(accounts: &mut Vec<Ways>, a: usize, w: &Way, by: &Key, seq: u64) {
    if a < accounts.len() {
        if contains_key(&accounts[a].vouched, by) {
            accounts[a].vouched_adds = accounts[a].vouched_adds.saturating_add(1);
        } else {
            accounts[a].other_adds = accounts[a].other_adds.saturating_add(1);
        }
        accounts[a].ways.push(*w);
        accounts[a].last = seq;
    }
}

fn move_root(accounts: &mut Vec<Ways>, a: usize, k: &Key, witness: &Key) {
    if a < accounts.len() {
        let old = accounts[a].root;
        accounts[a].removed.push(old);
        accounts[a].root = *k;
        // whatever the old root asked is dropped with it, and its adds count no more
        accounts[a].pending = Vec::new();
        accounts[a].other_adds = 0;
        if accounts[a].vouched.is_empty() {
            // a hand-over with none vouched vouches for its witness alone
            let mut v = Vec::new();
            v.push(*witness);
            accounts[a].vouched = v;
        }
        // ways only a root key (the old one) or an unvouched way added go
        drop_unvouched(accounts, a);
    }
}

fn drop_unvouched(accounts: &mut Vec<Ways>, a: usize) {
    if a < accounts.len() {
        let mut kept = Vec::new();
        let mut gone = Vec::new();
        let mut i = 0;
        while i < accounts[a].ways.len() {
            let w = accounts[a].ways[i];
            if contains_key(&accounts[a].vouched, &w.key) {
                kept.push(w);
            } else {
                gone.push(w.key);
            }
            i += 1;
        }
        accounts[a].ways = kept;
        let mut j = 0;
        while j < gone.len() {
            accounts[a].removed.push(gone[j]);
            j += 1;
        }
    }
}

// a way a vouched way added is vouched
fn vouch(accounts: &mut Vec<Ways>, a: usize, k: &Key, by: &Key) {
    if a < accounts.len() && contains_key(&accounts[a].vouched, by) {
        accounts[a].vouched.push(*k);
    }
}

// a step a vouched way signed cancels every removal asked
fn contest(accounts: &mut Vec<Ways>, a: usize, by: &Key, seq: u64) {
    if a < accounts.len() && contains_key(&accounts[a].vouched, by) {
        accounts[a].pending = Vec::new();
        accounts[a].last = seq;
    }
}

fn ask_removal(accounts: &mut Vec<Ways>, a: usize, k: &Key, at: u64, seq: u64) {
    if a < accounts.len() {
        accounts[a].pending.push(Pending { key: *k, since: at });
        accounts[a].last = seq;
    }
}

fn keys_without(keys: &[Key], k: &Key) -> Vec<Key> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < keys.len() {
        if !same_key(&keys[i], k) {
            out.push(keys[i]);
        }
        i += 1;
    }
    out
}

fn pending_without(pending: &[Pending], k: &Key) -> Vec<Pending> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pending.len() {
        if !pending_is(&pending[i], k) {
            out.push(pending[i]);
        }
        i += 1;
    }
    out
}

// a removed way is no longer vouched nor asked about
fn unvouch(accounts: &mut Vec<Ways>, a: usize, k: &Key) {
    if a < accounts.len() {
        let v = keys_without(&accounts[a].vouched, k);
        accounts[a].vouched = v;
        let p = pending_without(&accounts[a].pending, k);
        accounts[a].pending = p;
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

fn effect(s: &mut SignIn, st: &Step, legacy: bool) {
    match &st.change {
        Change::Register(root, w) => {
            let mut ways = Vec::new();
            ways.push(*w);
            let mut vouched = Vec::new();
            vouched.push(w.key);
            s.accounts.push(Ways {
                account: st.account,
                root: *root,
                storage: *root,
                ways,
                removed: Vec::new(),
                last: st.seq,
                vouched,
                pending: Vec::new(),
                vouched_adds: 1,
                other_adds: 0,
            });
        }
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => {
                add_way(&mut s.accounts, a, w, &st.by, st.seq);
                vouch(&mut s.accounts, a, &w.key, &st.by);
                contest(&mut s.accounts, a, &st.by, st.seq);
            }
            None => {}
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => {
                if !legacy && only_asks(&s.accounts[a], k, &st.by) {
                    ask_removal(&mut s.accounts, a, k, st.at, st.seq);
                } else {
                    remove_way(&mut s.accounts, a, k, st.seq);
                    unvouch(&mut s.accounts, a, k);
                    contest(&mut s.accounts, a, &st.by, st.seq);
                }
            }
            None => {}
        },
        Change::Root(k, w) => match find(s, &st.account) {
            Some(a) => move_root(&mut s.accounts, a, k, w),
            None => {}
        },
        Change::Contest => match find(s, &st.account) {
            Some(a) => contest(&mut s.accounts, a, &st.by, st.seq),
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
    apply_rules(s, names, st, false)
}

// the record at `index` of the log: the first rules before SIGNIN_CUTOVER
pub fn apply_at(s: &mut SignIn, names: &Names, st: &Step, index: u64) -> Result<(), SignInRefused> {
    apply_rules(s, names, st, index < SIGNIN_CUTOVER)
}

fn apply_rules(s: &mut SignIn, names: &Names, st: &Step, legacy: bool) -> Result<(), SignInRefused> {
    check_rules(s, names, st, legacy)?;
    effect(s, st, legacy);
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
