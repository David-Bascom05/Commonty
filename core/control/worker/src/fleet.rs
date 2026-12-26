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
/// Codes waiting at once from one network source (an IPv4 address or an IPv6
/// /64), and from one network (an IPv4 /24 or an IPv6 /48). Past either, or
/// with the table full, a request is refused until codes expire; nobody's
/// code is ever taken away. Someone can fill the table for a while; a box
/// then simply asks again later (control-plane.md, Joining codes).
pub const CODES_PER_HOME: usize = 4;
pub const CODES_PER_NETWORK: usize = 16;
/// Boxes one account may have joined (active or paused) at once.
pub const BOXES_PER_ACCOUNT: usize = 16;
pub const BOXES_MAX: usize = 4096;
pub const SEALED_MAX: usize = 64;
/// How often every failing account is checked against every box again,
/// and how many accounts each names-log advance takes of that sweep.
pub const SWEEP_SECONDS: u64 = 24 * 60 * 60;
pub const SWEEP_STEP: usize = 8;
pub const GUESSES_PER_HOUR: u32 = 10;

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
    /// when the box was retired or removed; a month later it is forgotten
    #[serde(default)]
    pub left_at: u64,
    /// the owner's copy sealed to the box (boxowner.rs): handed back to the
    /// box, never opened here
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_box: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Code {
    pub box_key: String,
    pub expires: u64,
    /// the network sources it was asked from (glue.rs observed_source):
    /// counted in memory only, never saved, so the controller's state holds
    /// no address-derived value (docs/design/addresses.md)
    #[serde(skip)]
    pub home: String,
    #[serde(skip)]
    pub network: String,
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
    /// accounts already found unable to take part, by the first 8 bytes of
    /// their key: a names-log advance hashes only for accounts not in here.
    /// Two accounts sharing a prefix only delay the second to the sweep.
    #[serde(default)]
    pub failing: std::collections::BTreeSet<String>,
    /// the sweep goes through failing accounts a few per advance, starting
    /// again from the first once a day
    #[serde(default)]
    pub swept: u64,
    #[serde(default)]
    pub sweep_cursor: usize,
    /// wrong codes asked about per account in the current hour (lookup)
    #[serde(default)]
    pub guesses: BTreeMap<String, (u64, u32)>,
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
    /// the owner's copy sealed to the box (boxowner.rs)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_box: Option<String>,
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
    pub fn code_for(&mut self, box_key: &str, home: &str, network: &str, now: u64, entropy: &[u8]) -> Result<(String, u64), String> {
        key(box_key)?;
        if self.boxes.contains_key(box_key) { return Err("box already joined".into()); }
        if home.is_empty() || network.is_empty() { return Err("no network source seen".into()); }
        // expired codes go, and this box's own earlier code; nobody else's
        self.codes.retain(|_, c| c.expires > now && c.box_key != box_key);
        // a code read back from saved state has no source (never saved): it
        // counts against every source until it expires
        if self.codes.values().filter(|c| c.home == home || c.home.is_empty()).count() >= CODES_PER_HOME
            || self.codes.values().filter(|c| c.network == network || c.network.is_empty()).count() >= CODES_PER_NETWORK
            || self.codes.len() >= CODES_MAX
        {
            return Err("too many boxes waiting to join; try again later".into());
        }
        // eight digits from the controller's own signature over the request
        let mut n = 0u64;
        for b in entropy.iter().take(8) { n = (n << 8) | u64::from(*b); }
        let mut code = format!("{:08}", n % 100_000_000);
        while self.codes.contains_key(&code) { code = format!("{:08}", (code.parse::<u64>().unwrap_or(0) + 1) % 100_000_000); }
        let c = Code { box_key: box_key.into(), expires: now.saturating_add(CODE_SECONDS), home: home.into(), network: network.into() };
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
        let member = key(&claim.record.device)? == *device
            && state.access(&account, Purpose::FleetParticipation, now)
            && claim.record.check_current(state, count, fleet, &box_key).is_ok()
            && crate::authority::current(state, &account, device).is_ok();
        if !commonty_control_core::pair_claim_allowed(code_matches, unexpired, unclaimed, member) {
            return Err("this code does not add that box".into());
        }
        self.take(&claim.box_key, &claim.owner_key, &claim.record, &claim.sealed, claim.to_box.as_deref(), state, count, fleet, now, tag)?;
        self.codes.remove(&claim.code);
        Ok(())
    }

    /// A box becomes its owner's: the record (already checked by the caller
    /// against the names log) sealed to every current admin, the owner's tag
    /// and per-box key kept, the account itself not.
    #[allow(clippy::too_many_arguments)]
    pub fn take(&mut self, box_key: &str, owner_key: &str, record: &Record, sealed: &[Sealed], to_box: Option<&str>, state: &State, count: u64, fleet: &Key, now: u64, tag: &Tagger) -> Result<(), String> {
        key(owner_key)?;
        if to_box.is_some_and(|t| t.is_empty() || t.len() > crate::boxowner::MOST) {
            return Err("the owner's copy for the box bounds".into());
        }
        let account = key(&record.account)?;
        let current = self.current_admins(state, fleet);
        let sealed_for = sorted_keys(sealed)?;
        if current.is_empty() || sealed_for != current || sealed.len() > SEALED_MAX {
            return Err("the ownership record must be sealed to every current admin".into());
        }
        if sealed.iter().any(|s| s.ciphertext.len() > 2 * commonty_accounts_worker::ownership::SEALED_MAX) {
            return Err("sealed ownership record bounds".into());
        }
        if self.boxes.contains_key(box_key) { return Err("that box already has an owner".into()); }
        if self.boxes.len() >= BOXES_MAX { return Err("fleet box capacity".into()); }
        // boxes it has, and boxes it added in the last day whatever became of
        // them: joining and retiring in a loop cannot fill the fleet
        let theirs = self.boxes.iter()
            .filter(|(_, j)| matches!(j.lifecycle, Lifecycle::Active | Lifecycle::Paused) || j.joined_at.saturating_add(86400) > now)
            .filter(|(b, j)| tag.tag(b, &account) == j.owner_tag)
            .count();
        if theirs >= BOXES_PER_ACCOUNT { return Err("this account has as many boxes as one may".into()); }
        self.boxes.insert(box_key.to_string(), Joined {
            owner_key: owner_key.to_string(),
            record_digest: record_digest(record)?,
            owner_tag: tag.tag(box_key, &account),
            sealed: sealed.to_vec(),
            sealed_for,
            lifecycle: Lifecycle::Active,
            joined_at: now,
            names_count: count,
            left_at: 0,
            to_box: to_box.map(str::to_string),
        });
        Ok(())
    }

    /// The copy for a box that joined without one, from its owner's per-box
    /// key: only for the record it joined under, and only once
    pub fn seal_to_box(&mut self, seal: &crate::boxowner::Backfill, owner_key: &str) -> Result<(), String> {
        let j = self.boxes.get_mut(&seal.box_key).filter(|j| j.owner_key == owner_key).ok_or("no such box of yours")?;
        if seal.record.box_key != seal.box_key || record_digest(&seal.record)? != j.record_digest {
            return Err("not the record this box joined under".into());
        }
        if seal.to_box.is_empty() || seal.to_box.len() > crate::boxowner::MOST {
            return Err("the owner's copy for the box bounds".into());
        }
        match &j.to_box {
            Some(t) if *t == seal.to_box => Ok(()),
            Some(_) => Err("this box has its copy already".into()),
            None => {
                j.to_box = Some(seal.to_box.clone());
                Ok(())
            }
        }
    }

    /// The boxes `account` has, and those it added in the last day whatever
    /// became of them (what BOXES_PER_ACCOUNT counts)
    pub fn boxes_of(&self, account: &Key, now: u64, tag: &Tagger) -> usize {
        self.boxes.iter()
            .filter(|(_, j)| matches!(j.lifecycle, Lifecycle::Active | Lifecycle::Paused) || j.joined_at.saturating_add(86400) > now)
            .filter(|(b, j)| tag.tag(b, account) == j.owner_tag)
            .count()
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
        crate::authority::current(state, &key(&k.account)?, &key(&k.device)?)?;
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
        self.admin_keys.retain(|_, k| k.check(state, fleet).is_ok());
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
                    if sealed.iter().any(|c| c.ciphertext.len() > 2 * commonty_accounts_worker::ownership::SEALED_MAX) {
                        return Err("sealed ownership record bounds".into());
                    }
                    joined.sealed = sealed.clone();
                    joined.sealed_for = sealed_for;
                }
            }
            _ => return Err("unknown admin order".into()),
        }
        Ok(serde_json::json!({
            "admins": current,
            // the signed keys behind `admins`: an admin's app checks them
            // against the names log before sealing anything to them
            "admin_keys": self.admin_keys.values().collect::<Vec<_>>(),
            "boxes": self.boxes.iter().map(|(k, j)| serde_json::json!({
                "box": k, "lifecycle": j.lifecycle, "sealed": j.sealed, "names_count": j.names_count,
                "record_digest": j.record_digest,
                "reseal": j.sealed_for != current,
            })).collect::<Vec<_>>(),
        }))
    }

    /// Boxes of accounts that may no longer take part (banned, purged or
    /// removed from the names log), marked removed at once; returns them.
    /// Each names-log advance hashes only for accounts newly found failing;
    /// once a day every failing account is checked against every box again,
    /// so nothing is missed. An account that may not take part cannot add a
    /// box (`claim`).
    pub fn drop_banned(&mut self, state: &State, now: u64, tag: &Tagger) -> Vec<String> {
        let failing: Vec<Key> = state.names.accounts.iter().map(|a| a.key)
            .filter(|a| !state.access(a, Purpose::FleetParticipation, now))
            .collect();
        let prefix = |a: &Key| hex::encode(&a[..8]);
        let mut look: Vec<Key> = failing.iter().filter(|a| !self.failing.contains(&prefix(a))).copied().collect();
        // the sweep: SWEEP_STEP accounts per advance, from the start once a day
        if now >= self.swept.saturating_add(SWEEP_SECONDS) {
            self.swept = now;
            self.sweep_cursor = 0;
        }
        if self.sweep_cursor < failing.len() {
            let end = (self.sweep_cursor + SWEEP_STEP).min(failing.len());
            look.extend_from_slice(&failing[self.sweep_cursor..end]);
            self.sweep_cursor = end;
        }
        // standing can come back (a reinstated member): keep only those failing now
        self.failing = failing.iter().map(prefix).collect();
        let mut dropped = Vec::new();
        if look.is_empty() { return dropped; }
        for (b, j) in self.boxes.iter_mut() {
            if !matches!(j.lifecycle, Lifecycle::Active | Lifecycle::Paused) { continue; }
            if look.iter().any(|a| tag.tag(b, a) == j.owner_tag) {
                j.lifecycle = Lifecycle::Removed;
                dropped.push(b.clone());
            }
        }
        dropped
    }

    /// A member's app turns the code it was shown into the box's key. Wrong
    /// codes count against the account: ten an hour.
    pub fn lookup(&mut self, code: &str, account: &str, now: u64) -> Result<String, String> {
        let hour = now / 3600;
        let entry = self.guesses.entry(account.into()).or_insert((hour, 0));
        if entry.0 != hour { *entry = (hour, 0); }
        if entry.1 >= GUESSES_PER_HOUR { return Err("too many wrong codes; try again in an hour".into()); }
        match self.codes.get(code).filter(|c| c.expires > now) {
            Some(c) => Ok(c.box_key.clone()),
            None => {
                entry.1 += 1;
                Err("no box is showing that code".into())
            }
        }
    }

    /// Boxes retired or removed are forgotten a month after they left.
    pub fn forget(&mut self, now: u64) {
        for j in self.boxes.values_mut() {
            if matches!(j.lifecycle, Lifecycle::Retired | Lifecycle::Removed) && j.left_at == 0 {
                j.left_at = now;
            }
        }
        self.boxes.retain(|_, j| j.left_at == 0 || j.left_at.saturating_add(30 * 86400) > now);
        let hour = now / 3600;
        self.guesses.retain(|_, (h, _)| *h == hour);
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
