//! Box ownership for moderation (docs/design/accounts.md, Ownership and
//! moderation). The owner's device signs a record naming the box and the
//! account, and seals one copy to each current admin's encryption key. The
//! backend keeps only the sealed copies beside the box: it never stores
//! which account owns a box. An admin opens a copy locally and checks the
//! device signature against the names log; a record that does not check out
//! gets its box removed. When the admins change, an admin re-seals every
//! record to the new set.

use crate::users::Speaker;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::service::State;
use crypto_box::{PublicKey, SecretKey};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

const RECORD_DOMAIN: &[u8] = b"commonty box ownership record v1\0";
const ADMIN_KEY_DOMAIN: &[u8] = b"commonty admin moderation key v1\0";
/// Every record is padded to this many bytes before sealing, so every
/// sealed copy is one length (PADDED + the sealed box's 48).
pub const PADDED: usize = 640;
pub const SEALED_MAX: usize = PADDED + 48;

/// Who owns a box, as the owner's device signed it. `names_count` is the
/// length of the names log the device had checked when it signed: the
/// record is judged against the log at that point, so a device's later
/// removal neither voids an honest record nor lets the removed key sign one
/// that passes (it never spoke for the account at a later count).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub fleet: String,
    pub box_key: String,
    pub account: String,
    pub device: String,
    pub names_count: u64,
    pub signature: String,
}

fn key(text: &str) -> Result<Key, String> {
    let mut k = [0; 32];
    hex::decode_to_slice(text, &mut k).map_err(|_| "invalid key encoding")?;
    if hex::encode(k) != text { return Err("noncanonical key encoding".into()); }
    Ok(k)
}

fn record_bytes(fleet: &Key, box_key: &Key, account: &Key, device: &Key, names_count: u64) -> Vec<u8> {
    let mut b = RECORD_DOMAIN.to_vec();
    for k in [fleet, box_key, account, device] { b.extend_from_slice(k); }
    b.extend_from_slice(&names_count.to_be_bytes());
    b
}

fn verify(device: &Key, bytes: &[u8], sig: &str) -> Result<(), String> {
    let raw = hex::decode(sig).map_err(|_| "invalid signature encoding")?;
    let sig = Signature::from_slice(&raw).map_err(|_| "invalid signature size")?;
    VerifyingKey::from_bytes(device).map_err(|_| "invalid device key")?
        .verify_strict(bytes, &sig).map_err(|_| "invalid signature".into())
}

/// The names log replayed to `count` entries, checked in full.
pub fn state_at(fleet: Key, admins: &[String], records: &[commonty_accounts_worker::wire::Record], count: u64) -> Result<State, String> {
    let count = usize::try_from(count).map_err(|_| "names count")?;
    if count == 0 || count > records.len() { return Err("ownership record is from a log position not yet seen".into()); }
    commonty_accounts_worker::service::check_log(fleet, admins, &records[..count]).map_err(|e| e.message())
}

// `device` is one of `account`'s device ways in `state` (not its recovery
// root or another kind of way), and speaks for it there
fn device_of(state: &State, account: &Key, device: &Key) -> bool {
    use commonty_accounts_core::signin::{self, DEVICE};
    signin::speaker_ok(&state.signin, &state.names, account, device)
        && signin::find(&state.signin, account)
            .is_some_and(|i| state.signin.accounts[i].ways.iter().any(|w| &w.key == device && w.kind == DEVICE))
}

impl Record {
    pub fn sign(fleet: &Key, box_key: &Key, account: &Key, by: &dyn Speaker, names_count: u64) -> Record {
        let device = by.public();
        let signature = hex::encode(by.sign(&record_bytes(fleet, box_key, account, &device, names_count)));
        Record {
            fleet: hex::encode(fleet), box_key: hex::encode(box_key), account: hex::encode(account),
            device: hex::encode(device), names_count, signature,
        }
    }

    /// The account this record names, once its signature checks and its
    /// device was one of the account's devices in `signed` (the names log
    /// replayed to `names_count`: `state_at`), and the account is still a
    /// member in `now` (the current log).
    pub fn check(&self, signed: &State, now: &State, fleet: &Key, box_key: &Key) -> Result<Key, String> {
        let (f, b, account, device) = (key(&self.fleet)?, key(&self.box_key)?, key(&self.account)?, key(&self.device)?);
        if f != *fleet || b != *box_key { return Err("ownership record is about another box".into()); }
        verify(&device, &record_bytes(&f, &b, &account, &device, self.names_count), &self.signature)?;
        if !device_of(signed, &account, &device) {
            return Err("ownership record was not signed by one of the account's devices".into());
        }
        if !commonty_accounts_core::log::is_member(&now.names, &account) {
            return Err("ownership record names no member".into());
        }
        Ok(account)
    }

    /// What the controller asks when a device adds a box: the record names
    /// a log position it has reached (`count`), and its device is one of the
    /// account's devices now. Admins later judge it at its own position.
    pub fn check_current(&self, now: &State, count: u64, fleet: &Key, box_key: &Key) -> Result<Key, String> {
        if self.names_count == 0 || self.names_count > count { return Err("ownership record names a log position not reached".into()); }
        self.check(now, now, fleet, box_key)
    }
}

/// One copy of a record, sealed to one admin's encryption key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sealed {
    pub admin: String,
    pub ciphertext: String,
}

/// An admin's encryption key for ownership records, signed by one of the
/// admin's devices. Readers keep only those whose account is a current admin
/// in their own replay of the names log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminKey {
    pub fleet: String,
    pub account: String,
    pub device: String,
    pub key: String,
    pub at: u64,
    pub signature: String,
}

fn admin_key_bytes(fleet: &Key, account: &Key, device: &Key, public: &Key, at: u64) -> Vec<u8> {
    let mut b = ADMIN_KEY_DOMAIN.to_vec();
    for k in [fleet, account, device, public] { b.extend_from_slice(k); }
    b.extend_from_slice(&at.to_be_bytes());
    b
}

impl AdminKey {
    pub fn sign(fleet: &Key, account: &Key, by: &dyn Speaker, public: &Key, at: u64) -> AdminKey {
        let device = by.public();
        let signature = hex::encode(by.sign(&admin_key_bytes(fleet, account, &device, public, at)));
        AdminKey {
            fleet: hex::encode(fleet), account: hex::encode(account), device: hex::encode(device),
            key: hex::encode(public), at, signature,
        }
    }

    /// The key, if a device of a current admin signed it for this fleet.
    pub fn check(&self, state: &State, fleet: &Key) -> Result<Key, String> {
        let (f, account, device, public) = (key(&self.fleet)?, key(&self.account)?, key(&self.device)?, key(&self.key)?);
        if f != *fleet { return Err("admin key is for another fleet".into()); }
        verify(&device, &admin_key_bytes(&f, &account, &device, &public, self.at), &self.signature)?;
        if !state.current_admin(&account) { return Err("admin key's account is not a current admin".into()); }
        if !commonty_accounts_core::signin::speaker_ok(&state.signin, &state.names, &account, &device) {
            return Err("admin key was not signed by a current device of the admin".into());
        }
        Ok(public)
    }
}

/// The current admins' keys, each checked against the replayed log; one
/// per admin account (its newest), sorted so every client seals alike.
pub fn current_admin_keys(keys: &[AdminKey], state: &State, fleet: &Key) -> Vec<Key> {
    let mut newest: std::collections::BTreeMap<String, (u64, Key)> = Default::default();
    for k in keys {
        if let Ok(public) = k.check(state, fleet) {
            if newest.get(&k.account).is_none_or(|(at, _)| *at < k.at) { newest.insert(k.account.clone(), (k.at, public)); }
        }
    }
    let mut out: Vec<Key> = newest.into_values().map(|(_, k)| k).collect();
    out.sort();
    out
}

/// One sealed copy of `record` per admin key.
pub fn seal(record: &Record, admins: &[Key]) -> Result<Vec<Sealed>, String> {
    if admins.is_empty() { return Err("no current admin key to seal ownership to".into()); }
    let mut plain = serde_json::to_vec(record).map_err(|e| e.to_string())?;
    if plain.len() > PADDED { return Err("ownership record too large".into()); }
    // trailing spaces: still the same JSON
    plain.resize(PADDED, b' ');
    admins.iter().map(|admin| {
        let sealed = PublicKey::from(*admin).seal(&mut rand_core::OsRng, &plain).map_err(|_| "sealing failed")?;
        if sealed.len() > SEALED_MAX { return Err("ownership record too large".into()); }
        Ok(Sealed { admin: hex::encode(admin), ciphertext: B64.encode(sealed) })
    }).collect()
}

/// The record in the copy sealed to this admin.
pub fn open(copies: &[Sealed], secret: &SecretKey) -> Result<Record, String> {
    let mine = hex::encode(secret.public_key().as_bytes());
    let copy = copies.iter().find(|c| c.admin == mine).ok_or("no copy sealed to this admin")?;
    let bytes = B64.decode(&copy.ciphertext).map_err(|_| "ownership copy encoding")?;
    if bytes.len() > SEALED_MAX { return Err("ownership copy too large".into()); }
    let plain = secret.unseal(&bytes).map_err(|_| "ownership copy does not open")?;
    serde_json::from_slice(&plain).map_err(|_| "ownership record encoding".into())
}
