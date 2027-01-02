//! The add key's rule (docs/design/add-key.md): what a locked phone may put
//! down at a box. A grant, signed by one of the account's devices, lets a much
//! weaker key add sealed parts under `drops/<that key>/` and do nothing else.
//! Everything here is a function of what it is given, with no clock, disk or
//! network of its own; proved in proofs/model/Storage/Adder.lean.
use crate::account::Account;
use crate::codec::{Reader, Writer};
use crate::keys::{verify, Key, KeySigner};
use crate::Error;

/// Where a box keeps the grants, each under its add key
pub const ADDERS: &str = "adders";
/// Where the sealed parts lie: `drops/<add key>/<item>/<part>`
pub const DROPS: &str = "drops";
/// The last part of an item, without which it is not finished
pub const HEADER: &str = "header";

/// A grant is good for 30 days; a box takes none that says more, but for a
/// day's difference between two clocks
pub const GOOD_FOR: u64 = 30 * 86_400;
const CLOCKS: u64 = 86_400;
/// The most one add key's drop may hold, whatever its grant says
pub const MOST_BYTES: u64 = 20 << 30;
pub const MOST_PARTS: u64 = 20_000;
/// The most one part may be: 4 MiB of a file, padded and sealed, or a header
/// that names every part of a long video
pub const PART_MOST: u64 = 8 << 20;

const MAGIC: &[u8; 8] = b"CTYADDR1";
const DOMAIN: &[u8] = b"commonty storage add key v1";

/// What one of the account's devices signed for its own add key
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// the account's storage name
    pub owner: Key,
    /// the device that signed it
    pub device: Key,
    /// the add key's public half
    pub adder: Key,
    /// the account's generation when it was signed
    pub gen: u64,
    /// one more than the device's last: the highest counts, whatever a clock says
    pub number: u64,
    /// when it ends, in seconds
    pub ends: u64,
    /// the most this key's drop may hold at once
    pub bytes: u64,
    pub parts: u64,
    /// half of what the account had free: the most all its drops may hold together
    pub half: u64,
}

impl Grant {
    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        for k in [&self.owner, &self.device, &self.adder] {
            w.raw(k);
        }
        for n in [self.gen, self.number, self.ends, self.bytes, self.parts, self.half] {
            w.u64(n);
        }
        w.buf
    }

    fn message(&self) -> Vec<u8> {
        let mut m = DOMAIN.to_vec();
        m.extend(self.body());
        m
    }

    /// The grant as a box keeps it, signed by the device it names
    pub fn sign(&self, device: &dyn KeySigner) -> Result<Vec<u8>, Error> {
        if device.public() != self.device {
            return Err(Error::Refused("an add key is granted by the device it names".into()));
        }
        let mut out = self.body();
        out.extend(device.sign(&self.message()));
        Ok(out)
    }

    /// A kept grant, only with its device's own signature on it
    pub fn open(b: &[u8]) -> Result<Grant, Error> {
        let mut r = Reader::new(b);
        if r.raw(8)? != MAGIC {
            return Err(Error::Corrupt("add key grant"));
        }
        let g = Grant {
            owner: r.hash()?,
            device: r.hash()?,
            adder: r.hash()?,
            gen: r.u64()?,
            number: r.u64()?,
            ends: r.u64()?,
            bytes: r.u64()?,
            parts: r.u64()?,
            half: r.u64()?,
        };
        let sig: [u8; 64] = r.raw(64)?.try_into().map_err(|_| Error::Corrupt("add key grant"))?;
        if !r.done() || !verify(&g.device, &g.message(), &sig) {
            return Err(Error::Corrupt("add key grant"));
        }
        Ok(g)
    }
}

/// Why a grant does not count
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Void {
    /// another account's, or another key's
    NotIts,
    /// the account is closed, or no member's any more
    NoMember,
    /// its device is not in the account's newest link
    DeviceGone,
    /// the account has a newer generation
    OldGeneration,
    /// the device signed a later one
    Replaced,
    /// past its end, or an end further off than any grant's
    Ended,
}

/// Whether `key` is an adder of this account's space now. `highest` is the
/// highest number of a grant of this device that the box has seen. Asked again
/// for every request: nothing about an earlier answer is kept.
pub fn stands(g: &Grant, key: &Key, account: &Account, member: bool, highest: u64, now: u64) -> Result<(), Void> {
    if g.owner != account.owner || g.adder != *key {
        return Err(Void::NotIts);
    }
    if !member {
        return Err(Void::NoMember);
    }
    if account.member(&g.device).is_none() {
        return Err(Void::DeviceGone);
    }
    if g.gen != account.gen() {
        return Err(Void::OldGeneration);
    }
    if g.number < highest {
        return Err(Void::Replaced);
    }
    if now >= g.ends || g.ends - now > GOOD_FOR + CLOCKS {
        return Err(Void::Ended);
    }
    Ok(())
}

/// Whether a box takes a device's new grant beside the one it holds of that
/// device: only a higher number, so an old one shown again changes nothing.
/// The very same grant is held already, and is not a refusal (`Put::Held`).
pub fn takes(held: Option<&Grant>, new: &Grant) -> Put {
    match held {
        None => Put::Take,
        Some(h) if h == new => Put::Held,
        Some(h) if new.number > h.number => Put::Take,
        Some(_) => Put::Refuse,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    Take,
    /// there already, with the same bytes: said, and nothing is written
    Held,
    Refuse,
}

/// The add key, item and part a name under `drops/` says, or none when it is
/// not written the one way it can be: lowercase hex, and a part as a plain
/// number or `header`
pub fn drop_parts(inner: &str) -> Option<(Key, &str, &str)> {
    let mut s = inner.split('/');
    let (dir, key, item, part) = (s.next()?, s.next()?, s.next()?, s.next()?);
    if s.next().is_some() || dir != DROPS || key.len() != 64 || item.len() != 32 {
        return None;
    }
    let hex = |t: &str| t.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !hex(key) || !hex(item) {
        return None;
    }
    let numbered = part.parse::<u64>().is_ok_and(|n| n < MOST_PARTS && n.to_string() == part);
    if part != HEADER && !numbered {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(key.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some((k, item, part))
}

/// The name of one part, as `drop_parts` reads it
pub fn drop_name(adder: &Key, item: &[u8; 16], part: Option<u64>) -> String {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let part = part.map_or(HEADER.to_string(), |n| n.to_string());
    format!("{DROPS}/{}/{}/{part}", hex(adder), hex(item))
}

/// Whether the name is this adder's to put, or to ask about. There is nothing
/// else an adder may do, so this is asked before anything is looked up.
pub fn its_own(inner: &str, key: &Key) -> bool {
    drop_parts(inner).is_some_and(|(k, _, _)| k == *key)
}

/// What the space and the box hold when a part comes
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// under this key's own drop
    pub mine: u64,
    pub mine_parts: u64,
    /// under every drop of the space, whoever put it there
    pub drops: u64,
    /// the smallest `half` of the space's grants that still stand
    pub half: u64,
    /// the disk's
    pub used: u64,
    pub total: u64,
}

/// Whether a new part of `len` bytes still fits: in the grant, in the half
/// that all the account's drops share, and below nine tenths of the disk
pub fn fits(g: &Grant, r: &Room, len: u64) -> bool {
    let up_to = |held: u64, most: u64| held.checked_add(len).is_some_and(|n| n <= most);
    len <= PART_MOST
        && r.mine_parts < g.parts.min(MOST_PARTS)
        && up_to(r.mine, g.bytes.min(MOST_BYTES))
        && up_to(r.drops, r.half.min(g.half))
        && below_nine_tenths(r.used, r.total, len)
}

/// Whether a disk takes `len` bytes more from an adder
pub fn below_nine_tenths(used: u64, total: u64, len: u64) -> bool {
    used.checked_add(len).is_some_and(|n| n <= total / 10 * 9)
}

/// One part, against what lies under its name: a part is never changed
pub fn put(held_is_same: Option<bool>, fits: bool) -> Put {
    match held_is_same {
        Some(true) => Put::Held,
        Some(false) => Put::Refuse,
        None if fits => Put::Take,
        None => Put::Refuse,
    }
}
