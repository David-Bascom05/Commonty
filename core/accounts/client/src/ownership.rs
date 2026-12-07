//! Box ownership records, client side: signing with a device, sealing to
//! the admins and opening as an admin. The record and its checks are the
//! users Worker crate's (worker/src/ownership.rs), so the control Worker
//! checks them with the same code.

pub use commonty_accounts_worker::ownership::*;
use crate::users::Speaker;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use commonty_accounts_core::log::Key;
use crypto_box::{PublicKey, SecretKey};

pub fn sign_record(fleet: &Key, box_key: &Key, account: &Key, by: &dyn Speaker, names_count: u64) -> Record {
    let device = by.public();
    let signature = by.sign(&Record::bytes(fleet, box_key, account, &device, names_count));
    Record::from_signature(fleet, box_key, account, device, names_count, signature)
}

pub fn sign_admin_key(fleet: &Key, account: &Key, by: &dyn Speaker, public: &Key, at: u64) -> AdminKey {
    let device = by.public();
    let signature = by.sign(&AdminKey::bytes(fleet, account, &device, public, at));
    AdminKey::from_signature(fleet, account, device, public, at, signature)
}

/// The admin keys to seal ownership records to, from the controller's
/// answer: the signed keys it sent, each checked against the names log here,
/// and the list it says it holds. Refused unless the two agree exactly: a
/// controller naming a key no current admin signed would read every record
/// sealed to it, so nothing is sealed then.
pub fn seal_targets(published: &[AdminKey], listed: &[String], state: &commonty_accounts_worker::service::State, fleet: &Key) -> Result<Vec<Key>, String> {
    let verified = current_admin_keys(published, state, fleet);
    let mut ours: Vec<String> = verified.iter().map(hex::encode).collect();
    let mut theirs = listed.to_vec();
    ours.sort();
    theirs.sort();
    if verified.is_empty() || ours != theirs {
        return Err("the control service names admin keys the names log does not back: nothing was sealed".into());
    }
    Ok(verified)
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
