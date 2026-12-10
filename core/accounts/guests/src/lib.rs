//! Guests (docs/design/games.md, Guests; accounts.md, Access): an account kind
//! for people who only join things. A member invites a guest by link to one
//! thing they manage (a game server first); the link's holder takes a guest's
//! username in the names log (`commonty-accounts-core`'s log, the members'
//! namespace) and a display name, or adds the thing to the guest account they
//! have. A guest creates nothing, invites nobody and chips in nothing. The
//! inviter, or whoever manages the thing, takes a guest off it, and from that
//! step the guest reaches it no more. A guest account stays, reaching nothing,
//! until the guest closes it or an admin removes it. The same rules
//! run in the users Worker, which orders the steps, and on every device and
//! box that checks them; `proofs/model/Accounts/Guests.lean` models them.
//!
//! The link carries a secret; the invite record keeps only the public half
//! of a key made from it (`lock`). Accepting is a signature by that key over
//! the accepting guest's own key and the lock, so the record alone grants
//! nothing, and an Accept seen by someone else cannot be replayed under
//! another key. Links work once and expire.
//!
//! Step signatures are checked outside: a `Step` here is a fact "signed by
//! `signer`". Who is a member or a guest, and who manages a thing, come from
//! the names log and the access records (`Facts`), never from a guest's word.

pub type Key = [u8; 32];

/// Seconds an invite link stays open.
pub const INVITE_LIFE: u64 = 7 * 24 * 60 * 60;
/// Invite links one member may have open at once.
pub const MAX_OPEN_INVITES: usize = 20;
pub const MAX_THING: usize = 128;

/// What the rules ask of the rest of the system.
pub trait Facts {
    /// a member's account (a person, not removed)
    fn is_member(&self, k: &Key) -> bool;
    /// a guest's account in the names log (a guest's username, not closed or removed)
    fn is_guest(&self, k: &Key) -> bool;
    /// whether `k` has Manage over `thing` (its owner, an organisation's admin, a grant)
    fn manages(&self, k: &Key, thing: &str) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guest {
    pub key: Key,
    pub name: String,
    pub joined: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub guest: Key,
    pub thing: String,
    pub by: Key,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    // the public key made from the link's secret: the Worker never sees the secret
    pub token: Key,
    pub thing: String,
    pub by: Key,
    pub expires: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guests {
    pub guests: Vec<Guest>,
    pub grants: Vec<Grant>,
    pub invites: Vec<Invite>,
    pub now: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// a member opens an invite link to a thing they manage
    Invite { thing: String, token: Key },
    /// the link's holder takes it: the invite's lock, a name, and the link
    /// key's signature over their own key and the lock (`accept_message`)
    Accept { token: Key, name: String, proof: [u8; 64] },
    /// the inviter or a manager takes a guest off a thing
    Revoke { guest: Key, thing: String },
    /// a member takes back an open link of theirs
    CancelInvite { token: Key },
    /// a guest leaves a thing, or every thing
    Leave { thing: Option<String> },
    /// steps only members take: named here so a guest's is refused by name
    Create { thing: String },
    ChipIn { thing: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub signer: Key,
    pub action: Action,
    // the Worker's time, never going back
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Stale,
    NotMember,
    NotManager,
    /// a guest asked for what only members do
    NotForGuests,
    /// a member's key cannot become a guest
    IsMember,
    /// the key holds no guest's username in the names log
    NoName,
    NoInvite,
    Expired,
    BadName,
    BadThing,
    TooManyInvites,
    TokenInUse,
    NotInvited,
    /// the proof was not made with the link's secret for this signer
    BadProof,
}

/// The key a link's secret makes: its public half is the invite's `token`.
pub fn link_key(secret: &[u8; 32]) -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(secret)
}

/// What the link key signs to accept: bound to the guest's own key and the invite.
pub fn accept_message(guest: &Key, token: &Key) -> Vec<u8> {
    let mut m = b"commonty guest accept v1\0".to_vec();
    m.extend_from_slice(guest);
    m.extend_from_slice(token);
    m
}

/// The proof the holder of a link's secret makes for their key.
pub fn prove(secret: &[u8; 32], guest: &Key) -> [u8; 64] {
    use ed25519_dalek::Signer;
    let k = link_key(secret);
    k.sign(&accept_message(guest, &k.verifying_key().to_bytes())).to_bytes()
}

fn proof_holds(token: &Key, guest: &Key, proof: &[u8; 64]) -> bool {
    let Ok(vk) = ed25519_dalek::VerifyingKey::from_bytes(token) else { return false };
    vk.verify_strict(&accept_message(guest, token), &ed25519_dalek::Signature::from_bytes(proof)).is_ok()
}

pub fn is_guest(s: &Guests, k: &Key) -> bool {
    s.guests.iter().any(|g| &g.key == k)
}

/// Whether the guest reaches the thing: only through a grant.
pub fn reach(s: &Guests, guest: &Key, thing: &str) -> bool {
    s.grants.iter().any(|g| &g.guest == guest && g.thing == thing)
}

/// Every guest that reaches a thing: what the network and the game's own
/// whitelist let in, beside the members.
pub fn reaching(s: &Guests, thing: &str) -> Vec<Key> {
    let mut out: Vec<Key> = s.grants.iter().filter(|g| g.thing == thing).map(|g| g.guest).collect();
    out.sort();
    out.dedup();
    out
}

pub fn things_of(s: &Guests, guest: &Key) -> Vec<String> {
    s.grants.iter().filter(|g| &g.guest == guest).map(|g| g.thing.clone()).collect()
}

/// A display name: 1 to 40 characters, no control characters, not blank.
pub fn valid_name(n: &str) -> bool {
    let c = n.chars().count();
    (1..=40).contains(&c) && !n.trim().is_empty() && !n.chars().any(char::is_control) && n.trim() == n
}

/// A thing: `<service>:<id>`, lower-case letters, digits and `-._:`.
pub fn valid_thing(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= MAX_THING
        && t.contains(':')
        && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._:".contains(&b))
}

/// A game server's thing: `game:<owner>:<name>`, the owner's account (or
/// organisation) key in hex, so who owns a server is in its name and no one
/// has to be asked (the users Worker's invites, the boxes' networks).
pub fn game_thing(owner: &Key, name: &str) -> String {
    let mut s = String::from("game:");
    for b in owner {
        s.push_str(&format!("{b:02x}"));
    }
    s.push(':');
    s.push_str(name);
    s
}

/// The owner a game server's thing names, if it is one.
pub fn thing_owner(thing: &str) -> Option<Key> {
    let rest = thing.strip_prefix("game:")?;
    let (hex, name) = rest.split_once(':')?;
    if hex.len() != 64 || name.is_empty() || !valid_thing(thing) {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(k)
}

/// Check one step against the state and the facts, then take it.
pub fn apply(s: &mut Guests, f: &dyn Facts, e: &Step) -> Result<(), Refused> {
    if e.at < s.now {
        return Err(Refused::Stale);
    }
    let guest = is_guest(s, &e.signer);
    match &e.action {
        Action::Create { .. } | Action::ChipIn { .. } | Action::Invite { .. } | Action::CancelInvite { .. } if guest => {
            return Err(Refused::NotForGuests)
        }
        Action::Create { .. } | Action::ChipIn { .. } => {
            // not this ledger's steps: a member's are taken by their own service
            return if f.is_member(&e.signer) { Ok(()) } else { Err(Refused::NotMember) };
        }
        Action::Invite { thing, token } => {
            if !valid_thing(thing) {
                return Err(Refused::BadThing);
            }
            if !f.is_member(&e.signer) {
                return Err(Refused::NotMember);
            }
            if !f.manages(&e.signer, thing) {
                return Err(Refused::NotManager);
            }
            if s.invites.iter().any(|i| &i.token == token) {
                return Err(Refused::TokenInUse);
            }
            let open = s.invites.iter().filter(|i| i.by == e.signer && i.expires > e.at).count();
            if open >= MAX_OPEN_INVITES {
                return Err(Refused::TooManyInvites);
            }
            s.invites.push(Invite { token: *token, thing: thing.clone(), by: e.signer, expires: e.at + INVITE_LIFE });
        }
        Action::Accept { token, name, proof } => {
            if f.is_member(&e.signer) {
                return Err(Refused::IsMember);
            }
            if !f.is_guest(&e.signer) {
                return Err(Refused::NoName);
            }
            let i = s.invites.iter().position(|i| &i.token == token).ok_or(Refused::NoInvite)?;
            if !proof_holds(token, &e.signer, proof) {
                return Err(Refused::BadProof);
            }
            if s.invites[i].expires <= e.at {
                return Err(Refused::Expired);
            }
            // the inviter must still be a member who manages the thing
            let inv = s.invites[i].clone();
            if !f.is_member(&inv.by) || !f.manages(&inv.by, &inv.thing) {
                return Err(Refused::NoInvite);
            }
            if !guest && !valid_name(name) {
                return Err(Refused::BadName);
            }
            // a link works once
            s.invites.remove(i);
            if !guest {
                s.guests.push(Guest { key: e.signer, name: name.clone(), joined: e.at });
            }
            if !reach(s, &e.signer, &inv.thing) {
                s.grants.push(Grant { guest: e.signer, thing: inv.thing, by: inv.by, at: e.at });
            }
        }
        Action::Revoke { guest: g, thing } => {
            let inviter = s.grants.iter().any(|x| &x.guest == g && &x.thing == thing && x.by == e.signer);
            if !f.is_member(&e.signer) {
                return Err(Refused::NotMember);
            }
            if !inviter && !f.manages(&e.signer, thing) {
                return Err(Refused::NotManager);
            }
            if !reach(s, g, thing) {
                return Err(Refused::NotInvited);
            }
            s.grants.retain(|x| !(&x.guest == g && &x.thing == thing));
        }
        Action::CancelInvite { token } => {
            let i = s.invites.iter().position(|i| &i.token == token).ok_or(Refused::NoInvite)?;
            if s.invites[i].by != e.signer && !f.manages(&e.signer, &s.invites[i].thing) {
                return Err(Refused::NotManager);
            }
            s.invites.remove(i);
        }
        Action::Leave { thing } => {
            if !guest {
                return Err(Refused::NotInvited);
            }
            let k = e.signer;
            s.grants.retain(|x| !(x.guest == k && thing.as_ref().is_none_or(|t| &x.thing == t)));
        }
    }
    s.now = e.at;
    Ok(())
}

/// Grants whose inviter is no longer a member, or no longer manages the
/// thing, go; open invites likewise. A guest whose account was closed or
/// removed in the names log goes with its grants. A guest account that
/// reaches nothing stays: nothing closes it but its guest or an admin. Run
/// whenever the facts change (a member or guest removed, a grant narrowed)
/// and on a timer.
pub fn tidy(s: &mut Guests, f: &dyn Facts, now: u64) {
    s.grants.retain(|g| f.is_member(&g.by) && f.manages(&g.by, &g.thing) && f.is_guest(&g.guest));
    s.invites.retain(|i| i.expires > now && f.is_member(&i.by) && f.manages(&i.by, &i.thing));
    s.guests.retain(|g| f.is_guest(&g.key));
}

#[cfg(test)]
mod tests;
