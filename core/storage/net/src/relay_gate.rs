// Whom a relay on a box serves (docs/design/transport.md, Relays): the
// fleet's boxes, by the signed boxes list; and any member's device, by its
// account chain, which it shows as its relay token (base64url). The relay's
// own handshake has proved the key; a device's chain must be valid, its
// owner a current member of the users log at the root in force, and the key
// one of its newest link's devices (or the root).
//
// One rule, checked on every event: a connection is live from the moment
// it is let in (under the same lock as the decision) until the relay says it
// ended; `sweep` closes every live key the state now refuses. It runs on each
// newer chain, after each refresh of the boxes list or the users log
// (`recheck`), and every few seconds besides, so a connection let in just
// before its key was refused is closed at the next pass, and a kick asked
// for before the relay was there is queued until it is.
//
// The newest chain known per account is the one shown, the one this box
// holds in that owner's space, or the one kept on disk (written aside,
// synced, renamed), whichever is newest. A kept chain that cannot be read
// serves its account no one.
//
// Guests (docs/design/games.md, Guests) show a pass instead: their inviter's
// chain, the invite one of the inviter's devices signed (the thing, the
// link's public key, the box hosting it, until when), and the link key's
// signature over the guest's own key (commonty_accounts_guests::prove). A
// guest is served while the inviter is a member, the signing device is in
// the newest chain held for the inviter's account, and the pass has not run
// out; one key per invite; and the guests ledger the box holds (the names
// key's signed record, kept by commonty-network's Keeper, `GuestLedger`)
// grants the pass's thing to a guest whose newest chain lists the key. A
// gate with no ledger serves no guest. The ledger's word counts at once: a
// guest taken off is refused and swept out at the next pass. A pass lives a
// day at most (MOST_PASS): the inviter's device signs it again while the
// guest still reaches the thing.
// A NAS (docs/design/nas.md, The NAS's key) shows its owner's chain and a word
// on its key by one of the owner's devices (commonty_nas::pass): served while
// the owner is a member, that device is in the newest chain held, and the word
// has not run out. While it waits to be let in it shows the word alone
// (commonty_nas::pass::Ticket), and the chain is the one held here.
// A device whose Commonty is locked shows its network key's record beside the
// chain (docs/design/network-locked.md; commonty_network::netkey): served while
// the owner is a member, the newest chain lists the device that signed, the
// record has not ended, and neither this relay nor the box's keeper knows a
// newer one of that device.
// The relay cannot hold a guest to its host box (iroh's relay forwards to
// any key, with no hook per packet): the host box's own check of the guest
// key, end to end, is what keeps a guest to what it was invited to.

use crate::removed::RootGate;
use crate::wire::{hex, now, Key};
use base64::Engine;
use commonty_network::netkey::{self, NetKey};
use commonty_storage::account::{Account, ACCOUNT, MOST_ACCOUNT_BYTES};
use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_transport::relay::Admit;
use commonty_transport::{NodeKey, Roster};
use futures_util::future::BoxFuture;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, PartialEq, Eq)]
enum Who {
    Box,
    Device(Key),
    // a guest: its inviter's account, the device that signed, the invite's
    // link key and thing, and until when
    Guest { inviter: Key, device: Key, link: Key, thing: Arc<str>, until: u64 },
    // a NAS: its owner's account, the device that signed for it, until when
    Nas { owner: Key, device: Key, until: u64 },
    // a device by its network key: its account's space, its record
    Net { owner: Key, rec: NetKey },
}

// the longest a pass may run: a day, signed again while the grant holds
pub const MOST_PASS: u64 = 24 * 60 * 60;

// The guests ledger's word: whether it grants `thing` to a guest whose
// newest chain lists the device key `guest`. None when no ledger is held:
// then the guest is not served.
pub trait GuestLedger: Send + Sync {
    fn reaches(&self, guest: &Key, thing: &str) -> Option<bool>;
    /// whether a network key's record is one of the account whose space this
    /// is, and none newer is known
    fn net_key_stands(&self, _space: &Key, _rec: &NetKey) -> bool {
        false
    }
}

impl GuestLedger for commonty_network::kept::Keeper {
    fn reaches(&self, guest: &Key, thing: &str) -> Option<bool> {
        self.guest_reaches(guest, thing)
    }
    fn net_key_stands(&self, space: &Key, rec: &NetKey) -> bool {
        commonty_network::kept::Keeper::net_key_stands(self, space, rec)
    }
}
const GUEST_PREFIX: &str = "guest.";

// What a guest's device shows our relays and the storage Worker
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestPass {
    pub inviter: Vec<u8>,
    pub thing: String,
    pub link: Key,
    pub host: Key,
    pub until: u64,
    pub device: Key,
    pub sig: [u8; 64],
    pub proof: [u8; 64],
}

// what the inviter's device signs
pub fn invite_message(thing: &str, link: &Key, host: &Key, until: u64) -> String {
    format!("commonty guest relay invite v1\n{thing}\n{}\n{}\n{until}", hex(link), hex(host))
}

impl GuestPass {
    pub fn token(&self) -> String {
        let mut b = vec![];
        b.extend_from_slice(&(self.inviter.len() as u32).to_le_bytes());
        b.extend_from_slice(&self.inviter);
        b.extend_from_slice(&(self.thing.len() as u32).to_le_bytes());
        b.extend_from_slice(self.thing.as_bytes());
        for k in [&self.link, &self.host] {
            b.extend_from_slice(k);
        }
        b.extend_from_slice(&self.until.to_le_bytes());
        b.extend_from_slice(&self.device);
        b.extend_from_slice(&self.sig);
        b.extend_from_slice(&self.proof);
        format!("{GUEST_PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b))
    }

    pub fn parse(token: &str) -> Option<GuestPass> {
        let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(token.strip_prefix(GUEST_PREFIX)?).ok()?;
        let mut at = 0usize;
        let mut take = |n: usize| -> Option<&[u8]> {
            let out = b.get(at..at.checked_add(n)?)?;
            at += n;
            Some(out)
        };
        let len = |x: &[u8]| u32::from_le_bytes(x.try_into().unwrap()) as usize;
        let n = len(take(4)?);
        let inviter = take(n)?.to_vec();
        let n = len(take(4)?);
        let thing = String::from_utf8(take(n)?.to_vec()).ok()?;
        let link: Key = take(32)?.try_into().ok()?;
        let host: Key = take(32)?.try_into().ok()?;
        let until = u64::from_le_bytes(take(8)?.try_into().ok()?);
        let device: Key = take(32)?.try_into().ok()?;
        let sig: [u8; 64] = take(64)?.try_into().ok()?;
        let proof: [u8; 64] = take(64)?.try_into().ok()?;
        (take(1).is_none() && commonty_accounts_guests::valid_thing(&thing))
            .then_some(GuestPass { inviter, thing, link, host, until, device, sig, proof })
    }

    // the signatures, for the guest `key`: the device's over the invite,
    // the link key's over the guest's key; not the chain or the time
    pub fn signed_for(&self, key: &Key) -> bool {
        let Ok(dk) = ed25519_dalek::VerifyingKey::from_bytes(&self.device) else { return false };
        let msg = invite_message(&self.thing, &self.link, &self.host, self.until);
        let Ok(lk) = ed25519_dalek::VerifyingKey::from_bytes(&self.link) else { return false };
        dk.verify_strict(msg.as_bytes(), &ed25519_dalek::Signature::from_bytes(&self.sig)).is_ok()
            && lk
                .verify_strict(&commonty_accounts_guests::accept_message(key, &self.link), &ed25519_dalek::Signature::from_bytes(&self.proof))
                .is_ok()
    }
}

type Kick = Arc<dyn Fn(&NodeKey) + Send + Sync>;

#[derive(Default)]
struct State {
    chains: HashMap<Key, Account>,
    // accounts whose kept chain could not be read
    unreadable: HashSet<Key>,
    // each key let in, as what, and how many of its connections are open
    live: HashMap<NodeKey, (Who, usize)>,
    // each invite's guest key, the first one let in with it, and until when:
    // dropped once its last pass ran out and the key is gone
    links: HashMap<Key, (NodeKey, u64)>,
    // the highest number shown of each device's network key records
    nets: HashMap<(Key, Key), u64>,
    kick: Option<Kick>,
    // kicks asked for before the relay was there
    queued: Vec<NodeKey>,
}

pub struct RelayGate {
    pub boxes: Arc<Roster>,
    pub members: Option<Arc<RootGate>>,
    // the guests ledger: none, no guests
    guests: Option<Arc<dyn GuestLedger>>,
    // the owners' spaces on this box, where their accounts are kept
    pub store: Option<Arc<dyn PieceStore>>,
    // where the relay keeps the newest chain it has seen per account
    pub dir: Option<PathBuf>,
    state: Mutex<State>,
}

pub fn token(account: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(account)
}

// a key the chain's newest link lists, or its root in force
fn names(a: &Account, key: &NodeKey) -> bool {
    a.member(&key.0).is_some() || a.root() == key.0
}

// whether `shown` is newer than `held` (anything `held` reaches is not)
fn newer(shown: &Account, held: Option<&Account>) -> bool {
    match held {
        Some(h) => !h.extends(shown) && shown.replaces_valid(h),
        None => true,
    }
}

impl RelayGate {
    pub fn new(boxes: Arc<Roster>, members: Option<Arc<RootGate>>) -> Arc<RelayGate> {
        RelayGate::kept(boxes, members, None, None)
    }

    pub fn kept(
        boxes: Arc<Roster>,
        members: Option<Arc<RootGate>>,
        store: Option<Arc<dyn PieceStore>>,
        dir: Option<PathBuf>,
    ) -> Arc<RelayGate> {
        if let Some(d) = &dir {
            let _ = std::fs::create_dir_all(d);
        }
        Arc::new(RelayGate {
            boxes,
            members,
            guests: None,
            store,
            dir,
            state: Mutex::new(State::default()),
        })
    }

    // guests served, held to the ledger's word as well as their passes
    pub fn with_guests(self: Arc<Self>, ledger: Arc<dyn GuestLedger>) -> Arc<RelayGate> {
        let mut g = Arc::try_unwrap(self).unwrap_or_else(|_| panic!("the gate is set up before it is shared"));
        g.guests = Some(ledger);
        Arc::new(g)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    // how keys are closed; kicks asked for before now go at once
    pub fn on_kick(&self, f: Kick) {
        let queued = {
            let mut s = self.state();
            s.kick = Some(f.clone());
            std::mem::take(&mut s.queued)
        };
        for k in &queued {
            f(k);
        }
    }

    // a member at this chain's root, by what the users log said last (no
    // read: the sweep runs every few seconds)
    fn member_now(&self, a: &Account) -> bool {
        self.members
            .as_ref()
            .is_some_and(|g| g.members().contains(&a.owner) && !g.refuses_cached(&a.owner, &a.root()))
    }

    // the same, read again when the table is old (a new device's admission)
    fn member(&self, a: &Account) -> bool {
        let Some(g) = &self.members else {
            return false;
        };
        let t = now();
        g.member(&a.owner, t) && !g.refuses(&a.owner, &a.root(), t)
    }

    fn allowed(&self, s: &State, key: &NodeKey, who: &Who) -> bool {
        match who {
            Who::Box => self.boxes.get(key).is_some(),
            Who::Device(o) => {
                !s.unreadable.contains(o)
                    && s.chains.get(o).is_some_and(|a| names(a, key) && self.member_now(a))
            }
            Who::Nas { owner, device, until } => {
                !s.unreadable.contains(owner)
                    && now() < *until
                    && s.chains.get(owner).is_some_and(|a| names(a, &NodeKey(*device)) && self.member_now(a))
            }
            Who::Net { owner, rec } => {
                !s.unreadable.contains(owner)
                    && now() < rec.until
                    && s.chains.get(owner).is_some_and(|a| a.member(&rec.device).is_some() && self.member_now(a))
                    && s.nets.get(&(*owner, rec.device)).is_none_or(|n| *n <= rec.number)
                    && self.guests.as_ref().is_some_and(|l| l.net_key_stands(owner, rec))
            }
            // the signing device in the inviter's newest chain, the pass
            // not run out, its invite on this key alone, its thing granted
            Who::Guest { inviter, device, link, thing, until } => {
                !s.unreadable.contains(inviter)
                    && now() < *until
                    && s.chains.get(inviter).is_some_and(|a| names(a, &NodeKey(*device)) && self.member_now(a))
                    && s.links.get(link).is_none_or(|(k, _)| k == key)
                    && self.guests.as_ref().is_some_and(|l| l.reaches(&key.0, thing) == Some(true))
            }
        }
    }

    // every live key the state refuses now, closed; how many
    pub fn sweep(&self) -> usize {
        let mut s = self.state();
        let t = now();
        let State { links, live, .. } = &mut *s;
        links.retain(|_, (k, until)| *until > t || live.contains_key(k));
        let refused: Vec<NodeKey> = s
            .live
            .iter()
            .filter(|(k, (who, _))| !self.allowed(&s, k, who))
            .map(|(k, _)| *k)
            .collect();
        let kick = s.kick.clone();
        if kick.is_none() {
            s.queued.extend(refused.iter().copied());
        }
        // closed outside the lock: the relay reports the end back through it
        drop(s);
        if let Some(kick) = kick {
            for k in &refused {
                kick(k);
            }
        }
        refused.len()
    }

    fn kept_file(&self, owner: &Key) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(hex(owner)))
    }

    // what is known of an account besides what was shown: the box's own copy
    // and the relay's kept one; Err when the kept one is there but cannot be
    // read or does not check out
    fn known(&self, owner: &Key) -> Result<Vec<Account>, String> {
        let mut out = vec![];
        if let Some(store) = &self.store {
            if let Ok(b) = Scoped::new(store.clone(), owner).get(ACCOUNT) {
                out.extend(Account::decode(&b).ok());
            }
        }
        if let Some(f) = self.kept_file(owner) {
            match std::fs::read(&f) {
                Ok(b) => out.push(
                    Account::decode(&b)
                        .ok()
                        .filter(|a| a.owner == *owner && a.valid())
                        .ok_or_else(|| format!("{}: not a chain of this account", f.display()))?,
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", f.display())),
            }
        }
        out.retain(|a| a.owner == *owner && a.valid());
        Ok(out)
    }

    fn keep(&self, a: &Account) {
        let (Some(dir), Some(f)) = (&self.dir, self.kept_file(&a.owner)) else {
            return;
        };
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let tmp = f.with_extension("new");
            let mut w = std::fs::File::create(&tmp)?;
            w.write_all(&a.encode())?;
            w.sync_all()?;
            std::fs::rename(&tmp, &f)?;
            std::fs::File::open(dir)?.sync_all()
        };
        if let Err(e) = write() {
            eprintln!("relay: the newest chain of {} not kept: {e}", hex(&a.owner));
        }
    }

    // the account's chains taken in, the newest kept; true when it moved
    fn take_in(&self, owner: &Key, shown: Option<Account>) -> bool {
        let known = self.known(owner);
        let mut s = self.state();
        let mut moved = false;
        match known {
            Ok(k) => {
                s.unreadable.remove(owner);
                for a in k.into_iter().chain(shown) {
                    if newer(&a, s.chains.get(owner)) {
                        self.keep(&a);
                        s.chains.insert(*owner, a);
                        moved = true;
                    }
                }
            }
            Err(e) => {
                eprintln!("relay: {e}: its devices are not served");
                moved = s.unreadable.insert(*owner);
            }
        }
        moved
    }

    // a device let in (and counted live) under the newest chain known for
    // its account
    pub fn admit_device(&self, key: &NodeKey, token: &str) -> bool {
        if token.len() > MOST_ACCOUNT_BYTES * 4 / 3 + 4 {
            return false;
        }
        let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(token) else {
            return false;
        };
        let Ok(shown) = Account::decode(&bytes) else {
            return false;
        };
        if shown.links.is_empty() || !shown.valid() || !self.member(&shown) {
            return false;
        }
        let owner = shown.owner;
        if self.take_in(&owner, Some(shown)) {
            self.sweep();
        }
        let who = Who::Device(owner);
        let mut s = self.state();
        let ok = self.allowed(&s, key, &who);
        if ok {
            s.live.entry(*key).or_insert((who, 0)).1 += 1;
        }
        ok
    }

    // a guest let in (and counted live) by its pass, under the newest chain
    // known for its inviter's account
    pub fn admit_guest(&self, key: &NodeKey, token: &str) -> bool {
        if token.len() > MOST_ACCOUNT_BYTES * 4 / 3 + 1024 {
            return false;
        }
        let Some(pass) = GuestPass::parse(token) else {
            return false;
        };
        let t = now();
        if pass.until <= t || pass.until > t + MOST_PASS || !pass.signed_for(&key.0) {
            return false;
        }
        let Ok(shown) = Account::decode(&pass.inviter) else {
            return false;
        };
        if shown.links.is_empty() || !shown.valid() || !self.member(&shown) {
            return false;
        }
        let inviter = shown.owner;
        if self.take_in(&inviter, Some(shown)) {
            self.sweep();
        }
        let who = Who::Guest { inviter, device: pass.device, link: pass.link, thing: pass.thing.as_str().into(), until: pass.until };
        let mut s = self.state();
        let ok = self.allowed(&s, key, &who);
        if ok {
            let l = s.links.entry(pass.link).or_insert((*key, pass.until));
            l.1 = l.1.max(pass.until);
            s.live.entry(*key).or_insert((who, 0)).1 += 1;
        }
        ok
    }

    // a NAS let in (and counted live) by its pass, under the newest chain
    // known for its owner
    pub fn admit_nas(&self, key: &NodeKey, token: &str) -> bool {
        let Some(pass) = commonty_nas::pass::Pass::parse(token) else {
            return false;
        };
        let (Some(shown), Some(device)) = (pass.checked(&key.0), pass.word.by()) else {
            return false;
        };
        if !self.member(&shown) {
            return false;
        }
        self.serve_nas(key, shown.owner, Some(shown), device, pass.word.until)
    }

    // a NAS that waits to be let in, by one device's word: its owner's chain
    // is not shown but known here, from that device's own use of this relay
    // or from the box
    pub fn admit_joining(&self, key: &NodeKey, token: &str) -> bool {
        let Some(t) = commonty_nas::pass::Ticket::parse(token) else {
            return false;
        };
        let Some(device) = t.by(&key.0) else {
            return false;
        };
        self.serve_nas(key, t.owner, None, device, t.word.until)
    }

    fn serve_nas(&self, key: &NodeKey, owner: Key, shown: Option<Account>, device: Key, until: u64) -> bool {
        if self.take_in(&owner, shown) {
            self.sweep();
        }
        let held = self.state().chains.get(&owner).cloned();
        if !held.is_some_and(|a| self.member(&a)) {
            return false;
        }
        let who = Who::Nas { owner, device, until };
        let mut s = self.state();
        let ok = self.allowed(&s, key, &who);
        if ok {
            // the word shown last is what holds it: one that ran out was
            // replaced by the next
            let l = s.live.entry(*key).or_insert((who.clone(), 0));
            *l = (who, l.1 + 1);
        }
        ok
    }

    // a device let in (and counted live) by its network key, under the newest
    // chain known for its account
    pub fn admit_net(&self, key: &NodeKey, token: &str) -> bool {
        if token.len() > MOST_ACCOUNT_BYTES * 4 / 3 + 4096 {
            return false;
        }
        let Some((chain, rec)) = netkey::from_token(token, now()) else {
            return false;
        };
        let Ok(shown) = Account::decode(&chain) else {
            return false;
        };
        if rec.key != Some(*key) || shown.links.is_empty() || !shown.valid() || !self.member(&shown) {
            return false;
        }
        let owner = shown.owner;
        let mut moved = self.take_in(&owner, Some(shown));
        let (of, number) = ((owner, rec.device), rec.number);
        let who = Who::Net { owner, rec };
        let ok = {
            let mut s = self.state();
            let ok = self.allowed(&s, key, &who);
            if ok {
                // this device's older keys are refused from here on
                moved |= s.nets.insert(of, number).is_some_and(|n| n < number);
                let l = s.live.entry(*key).or_insert((who.clone(), 0));
                *l = (who, l.1 + 1);
            }
            ok
        };
        if moved {
            self.sweep();
        }
        ok
    }

    // The users log and every live account's chains read again, then a
    // sweep: after each refresh of the boxes list, and every few minutes
    pub fn recheck(&self) -> usize {
        if let Some(g) = &self.members {
            g.refresh(now());
        }
        let mut owners: Vec<Key> = self
            .state()
            .live
            .values()
            .filter_map(|(w, _)| match w {
                Who::Device(o) => Some(*o),
                Who::Guest { inviter, .. } => Some(*inviter),
                Who::Nas { owner, .. } | Who::Net { owner, .. } => Some(*owner),
                Who::Box => None,
            })
            .collect();
        owners.sort();
        owners.dedup();
        for o in &owners {
            self.take_in(o, None);
        }
        self.sweep()
    }
}

impl Admit for RelayGate {
    fn admit<'a>(&'a self, key: &'a NodeKey, token: Option<String>) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            {
                let mut s = self.state();
                if self.allowed(&s, key, &Who::Box) {
                    s.live.entry(*key).or_insert((Who::Box, 0)).1 += 1;
                    return true;
                }
            }
            let Some(token) = token else {
                return false;
            };
            // the users log and the disk may be read: not on a thread the
            // runtime needs
            tokio::task::block_in_place(|| {
                if token.starts_with(GUEST_PREFIX) {
                    self.admit_guest(key, &token)
                } else if token.starts_with(commonty_nas::pass::PREFIX) {
                    self.admit_nas(key, &token)
                } else if token.starts_with(commonty_nas::pass::Ticket::PREFIX) {
                    self.admit_joining(key, &token)
                } else if netkey::is_token(&token) {
                    self.admit_net(key, &token)
                } else {
                    self.admit_device(key, &token)
                }
            })
        })
    }

    // one connection of the key ended (the relay says so once for each it
    // let in); it stays live while it has others
    fn left(&self, key: &NodeKey) {
        let mut s = self.state();
        if let Some((_, n)) = s.live.get_mut(key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                s.live.remove(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // an invite's binding to its key goes once its passes ran out and the
    // key left, and not before
    #[test]
    fn spent_links_are_dropped() {
        let gate = RelayGate::new(Roster::new(), None);
        let (live, gone, fresh) = (NodeKey([1; 32]), NodeKey([2; 32]), NodeKey([3; 32]));
        let t = now();
        {
            let mut s = gate.state();
            s.live.insert(live, (Who::Guest { inviter: [9; 32], device: [8; 32], link: [1; 32], thing: "game:x".into(), until: t - 1 }, 1));
            s.links.insert([1; 32], (live, t - 1));
            s.links.insert([2; 32], (gone, t - 1));
            s.links.insert([3; 32], (fresh, t + 3600));
        }
        gate.sweep();
        let s = gate.state();
        assert!(s.links.contains_key(&[1; 32]) && s.links.contains_key(&[3; 32]));
        assert!(!s.links.contains_key(&[2; 32]));
    }
}
