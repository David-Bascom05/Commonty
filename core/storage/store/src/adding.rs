//! Adding a device with a number to compare on both screens
//! (docs/design/accounts.md, Adding a device).
//!
//! A signed-in device (the approver) and a new one share a one-time code: the
//! approver's short one, shown as a QR code, or the new device's long one.
//! Everything they post to the join mailbox is named by the code's secret and
//! MACed with it, as the join itself is (client.rs). On top of that:
//!
//! 1. the new device posts its request and a commitment to a random number;
//! 2. the approver takes that request, the one it will approve or nothing,
//!    and only then posts a random number of its own;
//! 3. the new device posts the number it committed to;
//! 4. both show six digits made of the two numbers, the request and the
//!    account.
//!
//! Someone who saw the code and put themselves between the two has to commit
//! to each side before learning the other's number, so their digits differ
//! but for one chance in a million, whatever computing they have.
use crate::boxes::PieceStore;
use crate::client::{join_code, join_key, join_name, parse_join_code, request_join_under, JoinRequest, JOIN_TAG};
use crate::codec::{Reader, Writer};
use crate::crypto::random_bytes;
use crate::keys::{base32, grouped, DeviceKey, Key};
use crate::Error;
use std::path::Path;

pub mod tv;

/// The bytes of a short code's secret: 72 bits, too many to search in the few
/// minutes a code is good for
pub(crate) const SHORT: usize = 9;

const WIDEN: &str = "commonty storage 2026-12 join short code";
const OFFER_TAG: &str = "commonty storage 2026-12 join offer tag";
const COMMIT_TAG: &str = "commonty storage 2026-12 join commit tag";
const CHALLENGE_TAG: &str = "commonty storage 2026-12 join challenge tag";
const REVEAL_TAG: &str = "commonty storage 2026-12 join reveal tag";
const OFFER_MAC: &str = "commonty storage 2026-12 join offer mac";
const COMMIT_MAC: &str = "commonty storage 2026-12 join commit mac";
const CHALLENGE_MAC: &str = "commonty storage 2026-12 join challenge mac";
const COMMIT: &str = "commonty storage 2026-12 join commitment";
const CHECK: &str = "commonty storage 2026-12 join check number";

/// Another device posted under this code first
pub const TAKEN: &str = "another device has already used this code";

pub(crate) fn widen(short: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&blake3::derive_key(WIDEN, short)[..16]);
    out
}

/// A new one-time code for a signed-in device to show: 16 letters and digits
pub fn new_short_code() -> Result<String, Error> {
    let mut b = random_bytes::<SHORT>()?.to_vec();
    b.push(blake3::hash(&b).as_bytes()[0]);
    Ok(grouped(&base32(&b)))
}

/// Whether this is a signed-in device's short code (and typed right)
pub fn is_short_code(code: &str) -> bool {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).count() == 16 && parse_join_code(code).is_ok()
}

/// What a device asking to join is, to tell the person
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Unknown,
    Phone,
    Linux,
    Windows,
    Mac,
    /// Never a device: it is let in by `tv` alone
    Tv,
}

impl Kind {
    fn from_byte(b: u8) -> Kind {
        match b {
            1 => Kind::Phone,
            2 => Kind::Linux,
            3 => Kind::Windows,
            4 => Kind::Mac,
            5 => Kind::Tv,
            _ => Kind::Unknown,
        }
    }

    fn byte(self) -> u8 {
        self as u8
    }

    pub fn words(self) -> &'static str {
        match self {
            Kind::Unknown => "device",
            Kind::Phone => "phone",
            Kind::Linux => "Linux computer",
            Kind::Windows => "Windows computer",
            Kind::Mac => "Mac",
            Kind::Tv => "TV",
        }
    }
}

/// Whose account the code is for, told to the new device by the approver
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    /// the account's storage owner, which the new device checks against the
    /// users log's for that name and against the approval
    pub owner: Key,
}

fn slot(secret: &[u8; 16], tag: &str) -> String {
    join_name(&join_key(secret, tag))
}

fn mac(secret: &[u8; 16], context: &str, parts: &[u8]) -> [u8; 32] {
    *blake3::keyed_hash(&join_key(secret, context), parts).as_bytes()
}

// compared as BLAKE3 outputs: Hash's == is constant-time
fn same(a: [u8; 32], b: [u8; 32]) -> bool {
    blake3::Hash::from(a) == blake3::Hash::from(b)
}

// the offer and the challenge are an owner's device's to write and anyone's
// with the name to read, as an approval's boxes are
fn owners(secret: &[u8; 16], tag: &str) -> String {
    format!("{}.boxes", slot(secret, tag))
}

fn about(req: &JoinRequest, kind: Kind) -> Vec<u8> {
    let mut w = Writer::default();
    w.u64(req.device);
    w.str(&req.name);
    w.raw(&req.public);
    w.raw(&req.sign);
    w.u8(kind.byte());
    w.buf
}

fn commitment(number: &[u8; 16], about: &[u8]) -> [u8; 32] {
    let mut all = number.to_vec();
    all.extend_from_slice(about);
    blake3::derive_key(COMMIT, &all)
}

fn check_number(theirs: &[u8; 16], new: &[u8; 16], about: &[u8], owner: &Key) -> String {
    let mut all = theirs.to_vec();
    all.extend_from_slice(new);
    all.extend_from_slice(owner);
    all.extend_from_slice(about);
    let mut n = [0u8; 8];
    n.copy_from_slice(&blake3::derive_key(CHECK, &all)[..8]);
    let n = u64::from_le_bytes(n) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

// what a name holds: nothing there is None, and a mailbox out of reach is an
// error, never "nothing"
fn fetch(mailbox: &dyn PieceStore, name: &str) -> Result<Option<Vec<u8>>, Error> {
    match mailbox.get(name) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

// written once: a slot already holding something else is someone else's
fn post(mailbox: &dyn PieceStore, name: &str, bytes: &[u8]) -> Result<(), Error> {
    let other = |m: &dyn PieceStore| m.get(name).map(|b| b != bytes);
    if other(mailbox).is_ok_and(|taken| taken) {
        return Err(Error::Refused(TAKEN.into()));
    }
    let Err(e) = mailbox.put(name, bytes) else { return Ok(()) };
    match other(mailbox) {
        Ok(true) => Err(Error::Refused(TAKEN.into())),
        Ok(false) => Ok(()),
        Err(_) => Err(e.into()),
    }
}

/// The approver tells whoever holds the code whose account it is
pub fn post_offer(code: &str, offer: &Offer, mailbox: &dyn PieceStore) -> Result<(), Error> {
    let secret = parse_join_code(code)?;
    let mut w = Writer::default();
    w.str(&offer.name);
    w.raw(&offer.owner);
    let tag = mac(&secret, OFFER_MAC, &w.buf);
    w.raw(&tag);
    post(mailbox, &owners(&secret, OFFER_TAG), &w.buf)
}

/// The offer for a code, if a device is showing it: nothing yet is None
pub fn read_offer(code: &str, mailbox: &dyn PieceStore) -> Result<Option<Offer>, Error> {
    let secret = parse_join_code(code)?;
    let Some(bytes) = fetch(mailbox, &owners(&secret, OFFER_TAG))? else {
        return Ok(None);
    };
    let changed = || Error::Tampered("the code's account was changed on its way: refused");
    let (body, tag) = bytes.split_at_checked(bytes.len().saturating_sub(32)).ok_or_else(changed)?;
    let tag: [u8; 32] = tag.try_into().map_err(|_| changed())?;
    if !same(mac(&secret, OFFER_MAC, body), tag) {
        return Err(changed());
    }
    let mut r = Reader::new(body);
    Ok(Some(Offer {
        name: r.string()?,
        owner: r.hash()?,
    }))
}

/// What the new device keeps while it waits: its request and its number
#[derive(Clone)]
pub struct Ask {
    code: String,
    about: Vec<u8>,
    request: Vec<u8>,
    number: [u8; 16],
}

/// The new device's first step, under a code it was given (the approver's) or
/// one of its own (`code` None: the long one, which an older approver reads).
/// Returns what to keep and the code to show
pub fn ask(
    dir: &Path,
    code: Option<&str>,
    name: &str,
    kind: Kind,
    key: &dyn DeviceKey,
    mailbox: &dyn PieceStore,
) -> Result<(Ask, String), Error> {
    let secret = match code {
        Some(c) => parse_join_code(c)?,
        None => random_bytes()?,
    };
    let code = code.map(str::to_string).unwrap_or_else(|| join_code(&secret));
    let request_name = slot(&secret, JOIN_TAG);
    if let Some(held) = fetch(mailbox, &request_name)? {
        // our own, from a try the network cut off, is taken away and asked
        // again; anyone else's means the code is used
        let ours = JoinRequest::decode(&held).is_ok_and(|r| r.sign == key.public() && r.mac_ok(&secret));
        if !ours {
            return Err(Error::Refused(TAKEN.into()));
        }
        for n in [format!("{request_name}.way"), slot(&secret, COMMIT_TAG), slot(&secret, REVEAL_TAG), request_name.clone()] {
            mailbox.delete(&n).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })?;
        }
    }
    let req = request_join_under(dir, name, &secret, key, mailbox).map_err(|e| match fetch(mailbox, &request_name) {
        Ok(Some(_)) => Error::Refused(TAKEN.into()),
        _ => e,
    })?;
    let about = about(&req, kind);
    let number: [u8; 16] = random_bytes()?;
    let mut w = Writer::default();
    w.u8(kind.byte());
    w.raw(&commitment(&number, &about));
    let tag = mac(&secret, COMMIT_MAC, &[w.buf.as_slice(), &about].concat());
    w.raw(&tag);
    post(mailbox, &slot(&secret, COMMIT_TAG), &w.buf)?;
    Ok((
        Ask {
            code: code.clone(),
            about,
            request: mailbox.get(&request_name)?,
            number,
        },
        code,
    ))
}

/// The new device's second step: once the approver has posted its number,
/// ours is posted and the digits both screens show are returned
pub fn answer(ask: &Ask, offer: &Offer, mailbox: &dyn PieceStore) -> Result<Option<String>, Error> {
    let secret = parse_join_code(&ask.code)?;
    // a request put in our place: someone else holds the code
    if mailbox.get(&slot(&secret, JOIN_TAG)).is_ok_and(|b| b != ask.request) {
        return Err(Error::Refused(TAKEN.into()));
    }
    let Some(bytes) = fetch(mailbox, &owners(&secret, CHALLENGE_TAG))? else {
        return Ok(None);
    };
    let changed = || Error::Tampered("the other device's number was changed on its way: refused");
    if bytes.len() != 48 {
        return Err(changed());
    }
    let theirs: [u8; 16] = bytes[..16].try_into().map_err(|_| changed())?;
    let tag: [u8; 32] = bytes[16..].try_into().map_err(|_| changed())?;
    let bound = [theirs.as_slice(), &ask.about, &commitment(&ask.number, &ask.about)].concat();
    if !same(mac(&secret, CHALLENGE_MAC, &bound), tag) {
        return Err(changed());
    }
    post(mailbox, &slot(&secret, REVEAL_TAG), &ask.number)?;
    Ok(Some(check_number(&theirs, &ask.number, &ask.about, &offer.owner)))
}

/// A device asking to join, as the approver read it: what it says it is, the
/// key an approval is bound to, and what its number is committed to
#[derive(Clone)]
pub struct Asking {
    pub name: String,
    pub kind: Kind,
    pub sign: Key,
    /// what an answer is sealed to
    pub(crate) seal: Key,
    about: Vec<u8>,
    commit: Option<[u8; 32]>,
    number: [u8; 16],
}

impl Asking {
    /// An older app asked (no commitment): there are no digits to compare
    pub fn older(&self) -> bool {
        self.commit.is_none()
    }
}

// a name as shown: nothing that moves or hides text, not too long
fn shown(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .take(40)
        .collect()
}

/// The request under a code, checked against the code's secret. An older
/// app's request (no commitment beside it) is returned as such
pub fn look(code: &str, mailbox: &dyn PieceStore) -> Result<Option<Asking>, Error> {
    look_for(code, mailbox, false)
}

fn look_for(code: &str, mailbox: &dyn PieceStore, tvs: bool) -> Result<Option<Asking>, Error> {
    let secret = parse_join_code(code)?;
    let tag = join_key(&secret, JOIN_TAG);
    let Some(bytes) = fetch(mailbox, &join_name(&tag))? else {
        return Ok(None);
    };
    let changed = || Error::Tampered("the request was changed on its way: approve nothing, show a new code");
    let req = JoinRequest::decode(&bytes)?;
    if req.tag != tag[..16] || !req.mac_ok(&secret) {
        return Err(changed());
    }
    let (kind, commit) = match fetch(mailbox, &slot(&secret, COMMIT_TAG))? {
        Some(c) => {
            if c.len() != 65 {
                return Err(changed());
            }
            let kind = Kind::from_byte(c[0]);
            let tag: [u8; 32] = c[33..].try_into().map_err(|_| changed())?;
            if !same(mac(&secret, COMMIT_MAC, &[&c[..33], &about(&req, kind)].concat()), tag) {
                return Err(changed());
            }
            (kind, Some(<[u8; 32]>::try_from(&c[1..33]).map_err(|_| changed())?))
        }
        None => (Kind::Unknown, None),
    };
    // a TV asks under its own codes and is never made a device
    if kind == Kind::Tv && !tvs {
        return Err(Error::Refused("that is a TV: let it in as a TV, not as a device".into()));
    }
    Ok(Some(Asking {
        name: shown(&req.name),
        kind,
        sign: req.sign,
        seal: req.public,
        about: about(&req, kind),
        commit,
        number: random_bytes()?,
    }))
}

/// The approver's number, posted only once it holds the request it will
/// approve or nothing
pub fn challenge(code: &str, asking: &Asking, mailbox: &dyn PieceStore) -> Result<(), Error> {
    let secret = parse_join_code(code)?;
    let Some(commit) = asking.commit else {
        return Ok(());
    };
    let bound = [asking.number.as_slice(), &asking.about, &commit].concat();
    let mut bytes = asking.number.to_vec();
    bytes.extend_from_slice(&mac(&secret, CHALLENGE_MAC, &bound));
    post(mailbox, &owners(&secret, CHALLENGE_TAG), &bytes)
}

/// The digits to show beside the request, once the new device's number is
/// there and is the one it committed to
pub fn check(code: &str, asking: &Asking, offer: &Offer, mailbox: &dyn PieceStore) -> Result<Option<String>, Error> {
    let secret = parse_join_code(code)?;
    let Some(commit) = asking.commit else {
        return Ok(None);
    };
    let Some(bytes) = fetch(mailbox, &slot(&secret, REVEAL_TAG))? else {
        return Ok(None);
    };
    let changed = || Error::Tampered("the device's number is not the one it promised: approve nothing");
    let new: [u8; 16] = bytes.as_slice().try_into().map_err(|_| changed())?;
    if !same(commitment(&new, &asking.about), commit) {
        return Err(changed());
    }
    Ok(Some(check_number(&asking.number, &new, &asking.about, &offer.owner)))
}

pub(crate) fn clear(secret: &[u8; 16], mailbox: &dyn PieceStore) {
    for name in [
        owners(secret, OFFER_TAG),
        owners(secret, CHALLENGE_TAG),
        slot(secret, COMMIT_TAG),
        slot(secret, REVEAL_TAG),
    ] {
        let _ = mailbox.delete(&name);
    }
}

/// A new device no longer asks under a code it was given: its request is
/// taken back, so nobody lets in a device that is not waiting
pub fn take_back(code: &str, mailbox: &dyn PieceStore) {
    let Ok(secret) = parse_join_code(code) else { return };
    let request = slot(&secret, JOIN_TAG);
    for n in [format!("{request}.way"), slot(&secret, COMMIT_TAG), slot(&secret, REVEAL_TAG), request] {
        let _ = mailbox.delete(&n);
    }
}

/// A code given up (cancelled, expired or refused): all it posted is taken
/// away, so nothing is left to approve and the new device learns it is over
pub fn withdraw(code: &str, mailbox: &dyn PieceStore) {
    let Ok(secret) = parse_join_code(code) else { return };
    let request = slot(&secret, JOIN_TAG);
    let _ = mailbox.delete(&request);
    let _ = mailbox.delete(&format!("{request}.way"));
    clear(&secret, mailbox);
}
