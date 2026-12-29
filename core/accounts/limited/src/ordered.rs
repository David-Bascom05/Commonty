//! The users Worker's word on a member's list: a key list's head, or a public
//! bucket's. A device of the member orders each next one; a checker asks with
//! a fresh nonce and the Worker signs the answer with the names key, so an old
//! answer cannot be shown again.
//!
//! A list is known to the Worker only by 32 random bytes its member chose, a
//! number and a digest. Whoever knows the bytes may ask; only the member's
//! devices may order.

use ed25519_dalek::{Signature, VerifyingKey};

type Bytes32 = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    /// One more with every change.
    pub number: u64,
    pub digest: Bytes32,
    /// A bucket: whether it is public. A key list: false.
    pub public: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Behind;

/// Whether `next` may follow `current`: one more, or the same again (a retry).
pub fn follows(current: Option<&Order>, next: &Order) -> Result<(), Behind> {
    match current {
        None => Ok(()),
        Some(c) if c == next => Ok(()),
        Some(c) if c.number.checked_add(1) == Some(next.number) => Ok(()),
        Some(_) => Err(Behind),
    }
}

fn place(domain: &[u8], fleet: &Bytes32, account: &Bytes32, id: &Bytes32) -> Vec<u8> {
    [domain, fleet, account, id].concat()
}

fn push(out: &mut Vec<u8>, order: &Order) {
    out.extend(order.number.to_be_bytes());
    out.extend(order.digest);
    out.push(order.public.into());
}

/// What a device signs to order `order`.
pub fn order_bytes(fleet: &Bytes32, account: &Bytes32, id: &Bytes32, order: &Order, time: u64) -> Vec<u8> {
    let mut out = place(b"commonty ordered list v1\0", fleet, account, id);
    push(&mut out, order);
    out.extend(time.to_be_bytes());
    out
}

/// What the names key signs in answer to `nonce`, `at` the Worker's time.
pub fn view_bytes(fleet: &Bytes32, account: &Bytes32, id: &Bytes32, order: Option<&Order>, nonce: &Bytes32, at: u64) -> Vec<u8> {
    let mut out = place(b"commonty ordered view v1\0", fleet, account, id);
    out.push(order.is_some().into());
    if let Some(o) = order {
        push(&mut out, o);
    }
    out.extend(nonce);
    out.extend(at.to_be_bytes());
    out
}

/// One list as asked for: its account, its id, and what is there.
pub type View = (Bytes32, Bytes32, Option<Order>);

/// What the names key signs in answer to one question about many lists.
pub fn views_bytes(fleet: &Bytes32, views: &[View], nonce: &Bytes32, at: u64) -> Vec<u8> {
    let mut out = [b"commonty ordered views v1\0".as_slice(), fleet].concat();
    out.extend((views.len() as u64).to_be_bytes());
    for (account, id, order) in views {
        out.extend(account);
        out.extend(id);
        out.push(order.is_some().into());
        if let Some(o) = order {
            push(&mut out, o);
        }
    }
    out.extend(nonce);
    out.extend(at.to_be_bytes());
    out
}

/// Whether the names key answered just this.
pub fn viewed(names: &Bytes32, bytes: &[u8], signature: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(names).is_ok_and(|k| k.verify_strict(bytes, &Signature::from_bytes(signature)).is_ok())
}
