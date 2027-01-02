//! The boxes' part of a space's key, cut into one share a box: a majority of
//! the boxes gives it back, fewer learn nothing of it. The cutting and the
//! joining are `frost-core`'s `split` and `reconstruct` (Zcash Foundation),
//! whose signatures are never used here. Nothing outside this file names the
//! library.
//!
//! Each cut has a `check`, which says nothing of the secret and shows of a
//! share whether it belongs to it: a box that gives a wrong one is left out.
use crate::Key;
use frost_ed25519::keys::{self, IdentifierList, KeyPackage, SecretShare, SigningShare, VerifiableSecretSharingCommitment};
use frost_ed25519::{Identifier, SigningKey};
use rand_core::OsRng;
use std::collections::BTreeMap;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// More boxes than one person's things ever lie on.
pub const MOST_BOXES: u16 = 256;

/// One box's share: `at` is its number, from 1.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct Share {
    pub at: u16,
    pub secret: Key,
}

impl std::fmt::Debug for Share {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Share({})", self.at)
    }
}

pub struct Cut {
    pub whole: Zeroizing<Key>,
    pub shares: Vec<Share>,
    pub check: Vec<u8>,
}

/// How many of `boxes` give it back: more than half.
pub fn majority(boxes: u16) -> u16 {
    boxes / 2 + 1
}

/// How many of `boxes` must have taken a new share before the old ones are
/// too few to give the old part back.
pub fn enough_took(boxes: u16) -> u16 {
    boxes - majority(boxes) + 1
}

fn key(bytes: Vec<u8>) -> Result<Key, String> {
    let bytes = Zeroizing::new(bytes);
    bytes.as_slice().try_into().map_err(|_| "a part that is not 32 bytes".to_string())
}

/// A new part for `boxes` boxes. One box holds it whole.
pub fn cut(boxes: u16) -> Result<Cut, String> {
    if boxes == 0 || boxes > MOST_BOXES {
        return Err(format!("{boxes} boxes"));
    }
    let secret = SigningKey::new(&mut OsRng);
    let whole = Zeroizing::new(key(secret.serialize())?);
    if boxes == 1 {
        return Ok(Cut { shares: vec![Share { at: 1, secret: *whole }], whole, check: Vec::new() });
    }
    let (made, _) = keys::split(&secret, boxes, majority(boxes), IdentifierList::Default, &mut OsRng).map_err(|e| e.to_string())?;
    let mut shares = Vec::with_capacity(boxes as usize);
    let mut check = Vec::new();
    for at in 1..=boxes {
        let id = Identifier::try_from(at).map_err(|e| e.to_string())?;
        let s = made.get(&id).ok_or("a box without a share")?;
        shares.push(Share { at, secret: key(s.signing_share().serialize())? });
        if check.is_empty() {
            check = s.commitment().serialize_whole().map_err(|e| e.to_string())?;
        }
    }
    Ok(Cut { whole, shares, check })
}

fn checked(s: &Share, check: &VerifiableSecretSharingCommitment) -> Option<KeyPackage> {
    let id = Identifier::try_from(s.at).ok()?;
    let secret = SigningShare::deserialize(&s.secret).ok()?;
    KeyPackage::try_from(SecretShare::new(id, secret, check.clone())).ok()
}

/// The part again, from what the boxes gave. A share that is not of this cut
/// counts for nothing, and the same box counts once.
pub fn join(boxes: u16, check: &[u8], shares: &[Share]) -> Result<Zeroizing<Key>, String> {
    if boxes == 0 || boxes > MOST_BOXES {
        return Err(format!("{boxes} boxes"));
    }
    if boxes == 1 {
        return shares.iter().find(|s| s.at == 1).map(|s| Zeroizing::new(s.secret)).ok_or_else(|| "the box gave nothing".into());
    }
    let need = majority(boxes) as usize;
    if check.len() != need * 32 {
        return Err("a check of another number of boxes".into());
    }
    let check = VerifiableSecretSharingCommitment::deserialize_whole(check).map_err(|e| e.to_string())?;
    let mut good: BTreeMap<u16, KeyPackage> = BTreeMap::new();
    for s in shares.iter().filter(|s| (1..=boxes).contains(&s.at)) {
        if good.len() == need {
            break;
        }
        if let Some(p) = checked(s, &check) {
            good.insert(s.at, p);
        }
    }
    if good.len() < need {
        return Err(format!("{} of the {need} boxes needed gave their share", good.len()));
    }
    let good: Vec<KeyPackage> = good.into_values().collect();
    Ok(Zeroizing::new(key(keys::reconstruct(&good).map_err(|e| e.to_string())?.serialize())?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_majority_gives_it_back_and_fewer_give_nothing() {
        for boxes in [1, 2, 3, 4, 5, 30] {
            let c = cut(boxes).unwrap();
            assert_eq!(c.shares.len(), boxes as usize);
            let need = majority(boxes) as usize;
            // any of them, not the first ones only
            let last: Vec<Share> = c.shares.iter().rev().take(need).cloned().collect();
            assert_eq!(*join(boxes, &c.check, &last).unwrap(), *c.whole);
            assert!(join(boxes, &c.check, &last[1..]).is_err(), "{boxes}");
        }
        assert!(cut(0).is_err() && cut(MOST_BOXES + 1).is_err());
    }

    #[test]
    fn a_wrong_share_is_left_out_and_one_box_counts_once() {
        let c = cut(5).unwrap();
        let other = cut(5).unwrap();
        let mut bad = c.shares[0].clone();
        bad.secret = other.shares[0].secret;
        // two good ones, a wrong one and the same box again: too few
        let few = [bad.clone(), c.shares[1].clone(), c.shares[1].clone(), c.shares[2].clone()];
        assert!(join(5, &c.check, &few).is_err());
        // a third good one after them: enough
        let mut enough = few.to_vec();
        enough.push(c.shares[4].clone());
        assert_eq!(*join(5, &c.check, &enough).unwrap(), *c.whole);
        // old shares don't mix with new ones
        assert!(join(5, &other.check, &c.shares).is_err());
    }

    #[test]
    fn once_enough_took_the_new_ones_the_old_are_too_few() {
        for boxes in 1..=MOST_BOXES {
            assert!(boxes - enough_took(boxes) < majority(boxes), "{boxes}");
            assert!(boxes - (enough_took(boxes) - 1) >= majority(boxes), "{boxes}: not more than needed");
        }
    }
}
