//! Letting a TV in (docs/design/tv.md). The same exchange as adding a device,
//! its commitment and its digits, and another ending: nothing is added to the
//! account, and what the TV gets back is one letter sealed to it.
//!
//! A TV's code is not a device's. What both sides post under is made from the
//! code for TVs alone, so whoever takes a TV's code for a new device's, an app
//! from before TVs too, finds no device waiting and can add none.
use super::{look_for, mac, owners, parse_join_code, post, same, widen, Ask, Asking, Kind, Offer};
use crate::boxes::PieceStore;
use crate::client::join_code;
use crate::keys::{seal_to, DeviceKey, Key};
use crate::Error;
use std::path::Path;

const CODE: &str = "commonty storage 2026-12 tv code";
const LETTER_TAG: &str = "commonty storage 2026-12 tv letter tag";
const LETTER_MAC: &str = "commonty storage 2026-12 tv letter mac";
/// What the users Worker's mailbox holds under a name is small
pub const LETTER_MOST: usize = 32 * 1024;

/// A code for a TV to show: 16 letters and digits, as a signed-in device's
pub fn new_code() -> Result<String, Error> {
    super::new_short_code()
}

/// What both sides post under for the TV's code
fn inner(code: &str) -> Result<String, Error> {
    if !super::is_short_code(code) {
        return Err(Error::Refused("That is not a TV's code: type the 16 letters the TV shows.".into()));
    }
    let shown = parse_join_code(code)?;
    Ok(join_code(&widen(&blake3::derive_key(CODE, &shown)[..super::SHORT])))
}

/// The TV asks, under the code it shows
pub fn ask(dir: &Path, code: &str, name: &str, key: &dyn DeviceKey, mailbox: &dyn PieceStore) -> Result<Ask, Error> {
    super::ask(dir, Some(&inner(code)?), name, Kind::Tv, key, mailbox).map(|(ask, _)| ask)
}

/// Whose device read the code, once one has
pub fn read_offer(code: &str, mailbox: &dyn PieceStore) -> Result<Option<Offer>, Error> {
    super::read_offer(&inner(code)?, mailbox)
}

/// The signed-in device says whose it is, under the code it read
pub fn post_offer(code: &str, offer: &Offer, mailbox: &dyn PieceStore) -> Result<(), Error> {
    super::post_offer(&inner(code)?, offer, mailbox)
}

/// The TV waiting under a code. Anything else asking there is refused
pub fn look(code: &str, mailbox: &dyn PieceStore) -> Result<Option<Asking>, Error> {
    let asking = look_for(&inner(code)?, mailbox, true)?;
    if asking.as_ref().is_some_and(|a| a.kind != Kind::Tv || a.older()) {
        return Err(Error::Refused("that is not a TV asking: refused".into()));
    }
    Ok(asking)
}

pub fn challenge(code: &str, asking: &Asking, mailbox: &dyn PieceStore) -> Result<(), Error> {
    super::challenge(&inner(code)?, asking, mailbox)
}

pub fn check(code: &str, asking: &Asking, offer: &Offer, mailbox: &dyn PieceStore) -> Result<Option<String>, Error> {
    super::check(&inner(code)?, asking, offer, mailbox)
}

pub fn withdraw(code: &str, mailbox: &dyn PieceStore) {
    let Ok(code) = inner(code) else { return };
    if let Ok(secret) = parse_join_code(&code) {
        let _ = mailbox.delete(&owners(&secret, LETTER_TAG));
    }
    super::withdraw(&code, mailbox);
}

fn bound(about: &[u8], owner: &Key, sealed: &[u8]) -> Vec<u8> {
    let mut all = (about.len() as u64).to_be_bytes().to_vec();
    all.extend_from_slice(about);
    all.extend_from_slice(owner);
    all.extend_from_slice(sealed);
    all
}

/// The person pressed Approve: the letter, sealed to the TV whose request was
/// shown and bound to that request. It goes out only once that TV's number is
/// there and is the one it promised, so that there were digits to compare
pub fn let_in(code: &str, asking: &Asking, offer: &Offer, letter: &[u8], mailbox: &dyn PieceStore) -> Result<(), Error> {
    if letter.len() > LETTER_MOST {
        return Err(Error::Refused("too much to tell a TV".into()));
    }
    if check(code, asking, offer, mailbox)?.is_none() {
        return Err(Error::Refused("the TV has not answered yet: compare the digits first".into()));
    }
    let secret = parse_join_code(&inner(code)?)?;
    let sealed = seal_to(&asking.seal, letter)?;
    let mut bytes = mac(&secret, LETTER_MAC, &bound(&asking.about, &offer.owner, &sealed)).to_vec();
    bytes.extend_from_slice(&sealed);
    post(mailbox, &owners(&secret, LETTER_TAG), &bytes)
}

/// The TV's letter, once it was let in
pub fn letter(ask: &Ask, offer: &Offer, key: &dyn DeviceKey, mailbox: &dyn PieceStore) -> Result<Option<Vec<u8>>, Error> {
    let secret = parse_join_code(&ask.code)?;
    let Some(bytes) = super::fetch(mailbox, &owners(&secret, LETTER_TAG))? else {
        return Ok(None);
    };
    let changed = || Error::Tampered("the approval was changed on its way: refused");
    let (tag, sealed) = bytes.split_first_chunk::<32>().ok_or_else(changed)?;
    if !same(mac(&secret, LETTER_MAC, &bound(&ask.about, &offer.owner, sealed)), *tag) {
        return Err(changed());
    }
    key.unseal(sealed).map(Some)
}
