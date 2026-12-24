// MLS messages for the access records' key sets (docs/design/accounts.md,
// Keys follow grants): each key set is one MLS group, and the Worker only
// keeps and orders its messages. It links no MLS code: it checks a bundle's
// shape (its parts are MLS messages of this group, of the right kinds) and
// nothing of what they say. A bundle is appended by a way of an account that
// holds the set in the newest record it keeps, at the position its sender
// expects, so two commits for one epoch never both land. Devices check every
// commit themselves (commonty-accounts-keys); the Worker can refuse or delay,
// never forge.
//
// Bounded per way and per account, so one holder's junk never blocks
// another's commit, nor a revoked device its own account's removal: each
// way's bytes kept in a group, and an account's bytes in every group
// (counted for the account that posted, until the entry leaves the window,
// whatever becomes of its way), and posts an hour per way and per account.
// A small bundle without a Welcome (what a commit that removes a leaf is) has
// budgets of its own, per way and per account, and nothing else refuses it:
// not the object's memory, which others' junk could fill, so a removal by
// any way within its own small budget always lands. The object's memory is
// still bounded: other bundles stop short of ALL_BYTES by a reserve, and
// small ones are at most `small_account` per account of the fleet. A group keeps its newest GROUP_KEEP bundles; older ones go. A device
// that far behind, or a joiner whose Welcome went, says so (`behind`) and is
// removed and added again by the next holder who commits.
//
// Beside the logs, each way's KeyPackages: published by the way itself,
// taken one at a time by a holder of a set adding that way to it (the way's
// account must hold the set too), a bounded number an hour. A way's
// last-resort package is never taken away, so a device is always addable.


use commonty_accounts_core::access::{svc_index, Where};
use commonty_accounts_core::log::Key;
use sha2::{Digest, Sha256};

pub const MLS_DOMAIN: &[u8] = b"commonty mls v1\n";
pub const GROUP_DOMAIN: &[u8] = b"commonty mls group v1\n";
pub const TAKE_MAX: usize = 64;
pub const AT_SLACK: u64 = 300;

// a key set's place, as bytes: its service, and its thing for a thing's own
pub fn place_bytes(at: &Where) -> Vec<u8> {
    match at {
        Where::Everything => vec![0],
        Where::Service(s) => vec![1, svc_index(*s)],
        Where::Thing(s, t) => {
            let mut b = vec![2, svc_index(*s)];
            b.extend_from_slice(t);
            b
        }
    }
}

pub fn place_from(b: &[u8]) -> Option<Where> {
    let svc = |i: u8| match i {
        0 => Some(commonty_accounts_core::access::Service::Files),
        1 => Some(commonty_accounts_core::access::Service::Git),
        2 => Some(commonty_accounts_core::access::Service::Photos),
        3 => Some(commonty_accounts_core::access::Service::Movies),
        _ => None,
    };
    match b {
        [0] => Some(Where::Everything),
        [1, s] => Some(Where::Service(svc(*s)?)),
        [2, s, rest @ ..] if rest.len() == 32 => {
            let mut t = [0u8; 32];
            t.copy_from_slice(rest);
            Some(Where::Thing(svc(*s)?, t))
        }
        _ => None,
    }
}

// a set's group: named by its record and place, so the Worker can tell who
// holds it without reading anything MLS
pub fn group_id(record: &Key, at: &Where) -> Key {
    let mut h = Sha256::new();
    h.update(GROUP_DOMAIN);
    h.update(record);
    h.update(place_bytes(at));
    h.finalize().into()
}

// what a way signs for one request: its verb, who, when, and what it carries
pub fn request_bytes(owner: &Key, verb: &str, account: &Key, by: &Key, at: u64, payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(MLS_DOMAIN.len() + 32 * 4 + 8 + 16);
    b.extend_from_slice(MLS_DOMAIN);
    b.extend_from_slice(owner);
    b.extend_from_slice(verb.as_bytes());
    b.push(0);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b.extend_from_slice(&Sha256::digest(payload));
    b
}

pub fn publish_payload(kps: &[Vec<u8>], last: Option<&[u8]>) -> Vec<u8> {
    let mut b = Vec::new();
    for k in kps {
        b.extend_from_slice(&Sha256::digest(k));
    }
    b.push(last.is_some() as u8);
    if let Some(l) = last {
        b.extend_from_slice(&Sha256::digest(l));
    }
    b
}

pub fn take_payload(record: &Key, place: &[u8], ways: &[Key]) -> Vec<u8> {
    let mut b = record.to_vec();
    b.push(place.len() as u8);
    b.extend_from_slice(place);
    b.extend_from_slice(&ways.concat());
    b
}

pub fn behind_payload(record: &Key, place: &[u8]) -> Vec<u8> {
    let mut b = record.to_vec();
    b.push(place.len() as u8);
    b.extend_from_slice(place);
    b
}

pub fn post_payload(record: &Key, place: &[u8], after: u64, bundle: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(32 + place.len() + 8 + 32 + 1);
    b.extend_from_slice(record);
    b.push(place.len() as u8);
    b.extend_from_slice(place);
    b.extend_from_slice(&after.to_be_bytes());
    b.extend_from_slice(&Sha256::digest(bundle));
    b
}

// an MLS variable-length integer (RFC 9420, 2.1.2): (its value, its length)
#[doc(hidden)]
pub fn varint(b: &[u8]) -> Option<(usize, usize)> {
    let first = *b.first()?;
    let len = match first >> 6 {
        0 => 1,
        1 => 2,
        2 => 4,
        _ => return None,
    };
    let mut v = (first & 0x3f) as usize;
    for i in 1..len {
        v = (v << 8) | *b.get(i)? as usize;
    }
    Some((v, len))
}

// what an MLS PrivateMessage says in the clear (RFC 9420, 6.3): its epoch
// and its authenticated data, where commonty-accounts-keys puts the commit's
// tag (keys::wire::Tag): the record's length first, the log position it was
// posted at in bytes 32 to 40. Not authenticated until a member opens it.
pub fn private_head(b: &[u8]) -> Option<(u64, &[u8])> {
    let (n, l) = varint(b.get(4..)?)?;
    let at = 4 + l + n;
    let epoch = u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?);
    let (m, l2) = varint(b.get(at + 9..)?)?;
    let aad = b.get(at + 9 + l2..at + 9 + l2 + m)?;
    Some((epoch, aad))
}
