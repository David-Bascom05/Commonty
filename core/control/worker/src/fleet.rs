//! Members' boxes (docs/design/os.md, Other people's boxes). A box joins by
//! a code: it asks for one over its own outward connection and shows it on
//! its screen; a member's device claims that code from the app, where the
//! same code is shown. Nothing reaches the box from outside.
//!
//! The registry keeps, per box, its key, the key its owner's app controls it
//! with (made for this box alone) and the ownership record sealed to each
//! current admin. It never keeps which account owns a box: the claim is
//! checked against the names log and dropped. Admins open the sealed
//! records in their own app (core/accounts/worker/src/ownership.rs).
use commonty_accounts_worker::ownership::{AdminKey, Record, Sealed};
use commonty_accounts_core::{admission, log::Key, policy::Purpose};
use commonty_accounts_worker::{fleet::verify_admin, service::State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How long a code shown on a box's screen can be claimed.
pub const CODE_SECONDS: u64 = 10 * 60;
pub const CODES_MAX: usize = 1024;
/// Codes waiting at once from one network source (an IPv4 /24 or an IPv6
/// /56): past that the source is refused until its codes expire.
pub const CODES_PER_HOME: usize = 4;
/// Boxes one account may have joined (active or paused) at once.
pub const BOXES_PER_ACCOUNT: usize = 16;
pub const BOXES_MAX: usize = 4096;
pub const SEALED_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lifecycle {
    Active,
    Paused,
    Retired,
    Removed,
}

impl Lifecycle {
    fn core(self) -> admission::Lifecycle {
        match self {
            Lifecycle::Active => admission::Lifecycle::Active,
            Lifecycle::Paused => admission::Lifecycle::Paused,
            Lifecycle::Retired => admission::Lifecycle::Retired,
            Lifecycle::Removed => admission::Lifecycle::Revoked,
        }
    }
    fn from_core(l: admission::Lifecycle) -> Lifecycle {
        match l {
            admission::Lifecycle::Active => Lifecycle::Active,
            admission::Lifecycle::Paused => Lifecycle::Paused,
            admission::Lifecycle::Retired => Lifecycle::Retired,
            admission::Lifecycle::Revoked => Lifecycle::Removed,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Joined {
    pub owner_key: String,
    /// sha256 of the ownership record as the device signed it: an admin who
    /// opens a sealed copy that is not this record removes the box
    pub record_digest: String,
    /// a tag only this controller can make from (box, account), so it can
    /// find a banned member's boxes without keeping who owns which
    pub owner_tag: String,
    pub sealed: Vec<Sealed>,
    /// the admin keys the copies are sealed to, sorted (a re-seal is due
    /// when the current admins' keys differ)
    pub sealed_for: Vec<String>,
    pub lifecycle: Lifecycle,
    pub joined_at: u64,
    /// the names-log position the record was taken at: admins judge it there
    pub names_count: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Code {
    pub box_key: String,
    pub expires: u64,
    #[serde(default)]
    pub home: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    pub boxes: BTreeMap<String, Joined>,
    /// codes shown on boxes' screens, by code
    pub codes: BTreeMap<String, Code>,
    /// admins' signed moderation keys, by admin account
    pub admin_keys: BTreeMap<String, AdminKey>,
    /// each admin's last accepted command sequence
    pub admin_sequences: BTreeMap<String, u64>,
    /// accounts banned while they had boxes here, with the names-log length
    /// at which their boxes were taken out; they add no box again
    #[serde(default)]
    pub banned_seen: BTreeMap<String, u64>,
    /// names-log length up to which bans were looked at
    #[serde(default)]
    pub bans_checked: u64,
}

/// Makes the tag kept beside a joined box: a hash of (box, account) keyed
/// with a key only the controller holds (from its signing seed). Stored data
/// alone neither names an owner nor groups one owner's boxes.
pub struct Tagger {
    key: [u8; 32],
}
impl Tagger {
    pub fn new(seed: &[u8; 32]) -> Tagger {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"commonty joined box owner tag key v1\0");
        h.update(seed);
        Tagger { key: h.finalize().into() }
    }
    pub fn tag(&self, box_key: &str, account: &Key) -> String {
        use sha2::{Digest, Sha256};
        // fixed-length fields after the secret key: no length extension
        let mut h = Sha256::new();
        h.update(self.key);
        h.update(b"commonty joined box owner tag v1\0");
        h.update((box_key.len() as u64).to_be_bytes());
        h.update(box_key.as_bytes());
        h.update(account);
        h.update(self.key);
        hex::encode(h.finalize())
    }
}

/// What a member's app sends to add a box: the code it was shown, the key
/// it will control the box with, and the ownership record sealed to every
/// current admin.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub code: String,
    pub box_key: String,
    pub owner_key: String,
    pub record: Record,
    pub sealed: Vec<Sealed>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerOrder {
    pub box_key: String,
    pub change: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminOrder {
    pub command: commonty_accounts_worker::fleet::AdminCommand,
    /// "boxes" (list, with sealed records), "remove" or "reseal"
    pub action: String,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default)]
    pub reseal: BTreeMap<String, Vec<Sealed>>,
}

pub fn order_scope(fleet: &Key, action: &str, remove: &[String], reseal: &BTreeMap<String, Vec<Sealed>>) -> Key {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"commonty fleet box admin order v1\0");
    h.update(fleet);
    h.update((action.len() as u64).to_be_bytes());
    h.update(action.as_bytes());
    for k in remove { h.update(k.as_bytes()); h.update([0]); }
    h.update(serde_json::to_vec(reseal).unwrap_or_default());
    h.finalize().into()
}

fn key(text: &str) -> Result<Key, String> { crate::authority::key(text) }

fn sorted_keys(sealed: &[Sealed]) -> Result<Vec<String>, String> {
    let mut keys: Vec<String> = sealed.iter().map(|s| s.admin.clone()).collect();
    keys.sort();
    if keys.windows(2).any(|w| w[0] == w[1]) { return Err("one sealed copy per admin".into()); }
    Ok(keys)
}

impl Registry {
    /// The current admins' keys, checked against the replayed names log.
    pub fn current_admins(&self, state: &State, fleet: &Key) -> Vec<String> {
        let keys: Vec<AdminKey> = self.admin_keys.values().cloned().collect();
        commonty_accounts_worker::ownership::current_admin_keys(&keys, state, fleet).iter().map(hex::encode).collect()
    }

    /// A box asks for a code to show (its request is signed with its key).
    pub fn code_for(&mut self, box_key: &str, home: &str, now: u64, entropy: &[u8]) -> Result<(String, u64), String> {
        key(box_key)?;
        if self.boxes.contains_key(box_key) { return Err("box already joined".into()); }
        if home.is_empty() { return Err("no network source seen".into()); }
        // expired codes go, and this box's own earlier code; nobody else's
        self.codes.retain(|_, c| c.expires > now && c.box_key != box_key);
        let mine = self.codes.values().filter(|c| c.home == home).count();
        if mine >= CODES_PER_HOME {
            return Err("too many boxes waiting to join from this network; try again later".into());
        }
        // a full table gives way only from a source holding more than this one
        if self.codes.len() >= CODES_MAX {
            let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
            for c in self.codes.values() { *counts.entry(c.home.as_str()).or_default() += 1; }
            let (busiest, most) = counts.into_iter().max_by_key(|(_, n)| *n).map(|(h, n)| (h.to_string(), n)).unwrap_or_default();
            if most <= mine { return Err("too many boxes waiting to join; try again later".into()); }
            let oldest = self.codes.iter().filter(|(_, c)| c.home == busiest).min_by_key(|(_, c)| c.expires).map(|(k, _)| k.clone());
            if let Some(k) = oldest { self.codes.remove(&k); }
        }
        // eight digits from the controller's own signature over the request
        let mut n = 0u64;
        for b in entropy.iter().take(8) { n = (n << 8) | u64::from(*b); }
        let mut code = format!("{:08}", n % 100_000_000);
        while self.codes.contains_key(&code) { code = format!("{:08}", (code.parse::<u64>().unwrap_or(0) + 1) % 100_000_000); }
        let c = Code { box_key: box_key.into(), expires: now.saturating_add(CODE_SECONDS), home: home.into() };
        self.codes.insert(code.clone(), c.clone());
        Ok((code, c.expires))
    }

    /// A member's device claims a box's code. `device` signed the request;
    /// the account it names is checked against the replayed log (`state`,
    /// `count` entries) and then forgotten.
    #[allow(clippy::too_many_arguments)]
    pub fn claim(&mut self, claim: &Claim, device: &Key, state: &State, count: u64, fleet: &Key, now: u64, tag: &Tagger) -> Result<(), String> {
        let box_key = key(&claim.box_key)?;
        key(&claim.owner_key)?;
        let code = self.codes.get(&claim.code);
        let code_matches = code.is_some_and(|c| c.box_key == claim.box_key);
        let unexpired = code.is_some_and(|c| c.expires > now);
        let unclaimed = !self.boxes.contains_key(&claim.box_key);
        let account = key(&claim.record.account)?;
        if self.banned_seen.contains_key(&claim.record.account) {
            return Err("this account's boxes were taken out for a ban".into());
        }
        let member = key(&claim.record.device)? == *device
            && state.access(&account, Purpose::FleetParticipation, now)
            && claim.record.check_current(state, count, fleet, &box_key).is_ok();
        if !commonty_control_core::pair_claim_allowed(code_matches, unexpired, unclaimed, member) {
            return Err("this code does not add that box".into());
        }
        let current = self.current_admins(state, fleet);
        let sealed_for = sorted_keys(&claim.sealed)?;
        if current.is_empty() || sealed_for != current || claim.sealed.len() > SEALED_MAX {
            return Err("the ownership record must be sealed to every current admin".into());
        }
        if claim.sealed.iter().any(|s| s.ciphertext.len() > 2 * commonty_accounts_worker::ownership::SEALED_MAX) {
            return Err("sealed ownership record bounds".into());
        }
        if self.boxes.len() >= BOXES_MAX { return Err("fleet box capacity".into()); }
        let theirs = self.boxes.iter()
            .filter(|(b, j)| matches!(j.lifecycle, Lifecycle::Active | Lifecycle::Paused) && tag.tag(b, &account) == j.owner_tag)
            .count();
        if theirs >= BOXES_PER_ACCOUNT { return Err("this account has as many boxes as one may".into()); }
        self.codes.remove(&claim.code);
        self.boxes.insert(claim.box_key.clone(), Joined {
            owner_key: claim.owner_key.clone(),
            record_digest: record_digest(&claim.record)?,
            owner_tag: tag.tag(&claim.box_key, &account),
            sealed: claim.sealed.clone(),
            sealed_for,
            lifecycle: Lifecycle::Active,
            joined_at: now,
            names_count: count,
        });
        Ok(())
    }

    /// The owner's app pauses, resumes or retires its box with the key it
    /// made for that box (`signer`, who signed the request).
    pub fn owner(&mut self, order: &OwnerOrder, signer: &str) -> Result<Lifecycle, String> {
        let joined = self.boxes.get_mut(&order.box_key).ok_or("no such box")?;
        let change = match order.change.as_str() {
            "pause" => admission::Change::Pause,
            "resume" => admission::Change::Resume,
            "retire" => admission::Change::Retire,
            _ => return Err("unknown change".into()),
        };
        let next = admission::transition(joined.lifecycle.core(), change, joined.owner_key == signer)
            .ok_or("that change is not open to this box")?;
        joined.lifecycle = Lifecycle::from_core(next);
        Ok(joined.lifecycle)
    }

    /// An admin's moderation key, signed by the admin's device.
    pub fn publish_admin_key(&mut self, k: &AdminKey, state: &State, fleet: &Key) -> Result<(), String> {
        k.check(state, fleet)?;
        if self.admin_keys.get(&k.account).is_some_and(|old| old.at >= k.at) { return Err("not newer than the admin's key held".into()); }
        if self.admin_keys.len() >= 256 && !self.admin_keys.contains_key(&k.account) { return Err("admin key capacity".into()); }
        self.admin_keys.insert(k.account.clone(), k.clone());
        Ok(())
    }

    /// An admin's order, checked against the replayed log: list the boxes
    /// with their sealed records, remove boxes (a ban, or a record that does
    /// not check out), or replace records re-sealed to the current admins.
    #[allow(clippy::too_many_arguments)]
    pub fn admin(&mut self, order: &AdminOrder, state: &State, count: u64, fleet: &Key, now: u64) -> Result<serde_json::Value, String> {
        let scope = order_scope(fleet, &order.action, &order.remove, &order.reseal);
        let who = hex::encode(order.command.account);
        let last = self.admin_sequences.get(&who).copied().unwrap_or(0);
        verify_admin(state, &order.command, fleet, count, &scope, now, last)?;
        self.admin_sequences.insert(who, order.command.sequence);
        let current = self.current_admins(state, fleet);
        match order.action.as_str() {
            "boxes" => {}
            "remove" => {
                if order.remove.is_empty() || order.remove.len() > BOXES_MAX { return Err("boxes to remove".into()); }
                for b in &order.remove {
                    let joined = self.boxes.get_mut(b).ok_or("no such box")?;
                    joined.lifecycle = Lifecycle::from_core(admission::ban(joined.lifecycle.core(), true));
                }
            }
            "reseal" => {
                for (b, sealed) in &order.reseal {
                    let joined = self.boxes.get_mut(b).ok_or("no such box")?;
                    let sealed_for = sorted_keys(sealed)?;
                    if sealed_for != current || sealed.len() > SEALED_MAX { return Err("re-seal to every current admin".into()); }
                    joined.sealed = sealed.clone();
                    joined.sealed_for = sealed_for;
                }
            }
            _ => return Err("unknown admin order".into()),
        }
        Ok(serde_json::json!({
            "admins": current,
            "boxes": self.boxes.iter().map(|(k, j)| serde_json::json!({
                "box": k, "lifecycle": j.lifecycle, "sealed": j.sealed, "names_count": j.names_count,
                "record_digest": j.record_digest,
                "reseal": j.sealed_for != current,
            })).collect::<Vec<_>>(),
        }))
    }

    /// Boxes of accounts newly unable to take part (banned or removed since
    /// the last look), marked removed at once; returns them. One keyed hash
    /// per box for each newly banned account, so a ban never waits on work
    /// for the ones before it.
    pub fn drop_banned(&mut self, state: &State, count: u64, now: u64, tag: &Tagger) -> Vec<String> {
        // bans at log positions not looked at yet (a ban's position is where
        // the users Worker took it, in the replayed state)
        let gone: Vec<Key> = state.policy_positions.iter()
            .filter(|(_, at)| **at >= self.bans_checked)
            .map(|(a, _)| *a)
            .filter(|a| !state.access(a, Purpose::FleetParticipation, now))
            .collect();
        self.bans_checked = self.bans_checked.max(count);
        let mut dropped = Vec::new();
        for a in &gone {
            let mut had = false;
            for (b, j) in self.boxes.iter_mut() {
                if !matches!(j.lifecycle, Lifecycle::Active | Lifecycle::Paused) { continue; }
                if tag.tag(b, a) == j.owner_tag {
                    j.lifecycle = Lifecycle::Removed;
                    dropped.push(b.clone());
                    had = true;
                }
            }
            if had { self.banned_seen.insert(hex::encode(a), count); }
        }
        dropped
    }

    pub fn participating(&self, box_key: &str) -> bool {
        self.boxes.get(box_key).is_some_and(|j| admission::participating(j.lifecycle.core()))
    }
}

/// What an admin compares an opened sealed copy against.
pub fn record_digest(record: &Record) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(record).map_err(|e| e.to_string())?)))
}
