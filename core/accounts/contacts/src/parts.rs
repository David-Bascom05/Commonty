//! The three parts that make a space's key: the contact's, the users Worker's
//! and the boxes'. All three are needed, and all are new at every change of
//! key. Neither the personal space's key nor the recovery key has a part here.
use crate::split::{self, Share};
use crate::Key;
use crypto_box::{PublicKey, SecretKey};
use zeroize::Zeroizing;

const SPACE_KEY: &str = "commonty 2027-01-01 recovery contact space key v1";

/// A new key with its parts, on the person's device.
pub struct Made {
    pub key: Zeroizing<Key>,
    /// the contact's part, sealed to them: kept beside the door
    pub sealed: Vec<u8>,
    /// the users Worker's part
    pub worker: Zeroizing<Key>,
    /// the boxes' part, one share for each
    pub shares: Vec<Share>,
    pub check: Vec<u8>,
}

fn made_of(contact: &Key, worker: &Key, boxes: &Key) -> Zeroizing<Key> {
    let mut all = Zeroizing::new([0u8; 96]);
    all[..32].copy_from_slice(contact);
    all[32..64].copy_from_slice(worker);
    all[64..].copy_from_slice(boxes);
    Zeroizing::new(blake3::derive_key(SPACE_KEY, all.as_slice()))
}

fn random() -> Result<Zeroizing<Key>, String> {
    commonty_storage::crypto::random_bytes::<32>().map(Zeroizing::new).map_err(|e| e.to_string())
}

/// A new key for `boxes` boxes and the contact whose sealing key the log's
/// accept holds.
pub fn make(contact: &Key, boxes: u16) -> Result<Made, String> {
    let (c, worker) = (random()?, random()?);
    let cut = split::cut(boxes)?;
    let sealed = PublicKey::from(*contact).seal(&mut crypto_box::aead::OsRng, c.as_slice()).map_err(|_| "sealing to the contact failed")?;
    Ok(Made { key: made_of(&c, &worker, &cut.whole), sealed, worker, shares: cut.shares, check: cut.check })
}

/// The key again, on the contact's device.
pub fn open(contact: &SecretKey, sealed: &[u8], worker: &Key, boxes: u16, check: &[u8], shares: &[Share]) -> Result<Zeroizing<Key>, String> {
    let c = Zeroizing::new(contact.unseal(sealed).map_err(|_| "this was sealed to somebody else")?);
    let c: Zeroizing<Key> = Zeroizing::new(c.as_slice().try_into().map_err(|_| "a part that is not 32 bytes")?);
    let b = split::join(boxes, check, shares)?;
    Ok(made_of(&c, worker, &b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contact(i: u8) -> SecretKey {
        SecretKey::from_bytes([i; 32])
    }

    #[test]
    fn all_three_parts_open_it_and_no_two_do() {
        let m = make(contact(1).public_key().as_bytes(), 3).unwrap();
        let open = |who: &SecretKey, sealed: &[u8], w: &Key, s: &[Share]| open(who, sealed, w, 3, &m.check, s);
        assert_eq!(*open(&contact(1), &m.sealed, &m.worker, &m.shares).unwrap(), *m.key);
        // the contact's part is nobody else's
        assert!(open(&contact(2), &m.sealed, &m.worker, &m.shares).is_err());
        // without the Worker's
        assert_ne!(*open(&contact(1), &m.sealed, &[0; 32], &m.shares).unwrap(), *m.key);
        // without a majority of the boxes
        assert!(open(&contact(1), &m.sealed, &m.worker, &m.shares[..1]).is_err());
    }

    #[test]
    fn a_change_of_key_changes_every_part() {
        let c = contact(1);
        let (a, b) = (make(c.public_key().as_bytes(), 3).unwrap(), make(c.public_key().as_bytes(), 3).unwrap());
        assert_ne!(*a.key, *b.key);
        // any one part left from before gives neither key
        for (sealed, w, cut) in [(&a, &b, &b), (&b, &a, &b), (&b, &b, &a)] {
            let k = open(&c, &sealed.sealed, &w.worker, 3, &cut.check, &cut.shares).unwrap();
            assert!(*k != *a.key && *k != *b.key);
        }
    }
}
