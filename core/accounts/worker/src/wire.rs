// What clients send and sign, and what the log records. Requests are JSON;
// the signature covers fixed bytes (`signed_bytes`), never the JSON, so any
// client can rebuild them exactly.

use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::username::Name;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SIGN_DOMAIN: &[u8] = b"commonty-accounts/v1\0";
pub const CHAIN_DOMAIN: &[u8] = b"commonty-accounts-log/v1\0";

pub type Hash = [u8; 32];
pub type Signature = [u8; 64];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Claim,
    Rename,
    Invite,
    RequestInvite,
    ProposeAdmin,
    ApproveAdmin,
    DeclineRequest,
    Heartbeat,
}

impl Kind {
    pub fn from_path(p: &str) -> Option<Kind> {
        Some(match p {
            "claim" => Kind::Claim,
            "rename" => Kind::Rename,
            "invite" => Kind::Invite,
            "request-invite" => Kind::RequestInvite,
            "propose-admin" => Kind::ProposeAdmin,
            "approve-admin" => Kind::ApproveAdmin,
            "decline-request" => Kind::DeclineRequest,
            "heartbeat" => Kind::Heartbeat,
            _ => return None,
        })
    }

    pub fn path(self) -> &'static str {
        match self {
            Kind::Claim => "claim",
            Kind::Rename => "rename",
            Kind::Invite => "invite",
            Kind::RequestInvite => "request-invite",
            Kind::ProposeAdmin => "propose-admin",
            Kind::ApproveAdmin => "approve-admin",
            Kind::DeclineRequest => "decline-request",
            Kind::Heartbeat => "heartbeat",
        }
    }

    fn tag(self) -> u8 {
        match self {
            Kind::Claim => 1,
            Kind::Rename => 2,
            Kind::Invite => 3,
            Kind::RequestInvite => 4,
            Kind::ProposeAdmin => 5,
            Kind::ApproveAdmin => 6,
            Kind::DeclineRequest => 7,
            Kind::Heartbeat => 8,
        }
    }

    pub fn of(a: &Action) -> Kind {
        match a {
            Action::Claim(_) => Kind::Claim,
            Action::Rename(_) => Kind::Rename,
            Action::Invite(_) => Kind::Invite,
            Action::RequestInvite(_) => Kind::RequestInvite,
            Action::ProposeAdmin(_) => Kind::ProposeAdmin,
            Action::ApproveAdmin(_) => Kind::ApproveAdmin,
            Action::DeclineRequest(_) => Kind::DeclineRequest,
            Action::Heartbeat => Kind::Heartbeat,
        }
    }

    fn takes_name(self) -> bool {
        matches!(self, Kind::Claim | Kind::Rename)
    }
}

// a request body, and a log record (with `index` and `hash` filled in)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Signed {
    pub action: String,
    pub signer: String,
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub signature: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Malformed {
    Json,
    Action,
    Key,
    Signature,
    Name,
}

fn hex32(s: &str) -> Result<[u8; 32], Malformed> {
    let mut out = [0u8; 32];
    hex::decode_to_slice(s, &mut out).map_err(|_| Malformed::Key)?;
    Ok(out)
}

pub struct Parsed {
    pub entry: Entry,
    pub signature: Signature,
}

// a request body; `at` is the log time the Worker stamps on it
pub fn parse(kind: Kind, body: &[u8], at: u64) -> Result<(Signed, Parsed), Malformed> {
    let s: Signed = serde_json::from_slice(body).map_err(|_| Malformed::Json)?;
    let p = to_entry(kind, &s, at)?;
    Ok((s, p))
}

pub fn to_entry(kind: Kind, s: &Signed, at: u64) -> Result<Parsed, Malformed> {
    if Kind::from_path(&s.action) != Some(kind) {
        return Err(Malformed::Action);
    }
    let signer = hex32(&s.signer)?;
    let mut signature = [0u8; 64];
    hex::decode_to_slice(&s.signature, &mut signature).map_err(|_| Malformed::Signature)?;
    let action = if kind == Kind::Heartbeat {
        if s.name.is_some() || s.key.is_some() {
            return Err(Malformed::Action);
        }
        Action::Heartbeat
    } else if kind.takes_name() {
        if s.key.is_some() {
            return Err(Malformed::Action);
        }
        let raw = s.name.as_deref().ok_or(Malformed::Name)?;
        // the one place a name enters: checked before anything else sees it
        let n = Name::new(raw.as_bytes()).ok_or(Malformed::Name)?;
        match kind {
            Kind::Claim => Action::Claim(n),
            _ => Action::Rename(n),
        }
    } else {
        if s.name.is_some() {
            return Err(Malformed::Action);
        }
        let k = hex32(s.key.as_deref().ok_or(Malformed::Key)?)?;
        match kind {
            Kind::Invite => Action::Invite(k),
            Kind::RequestInvite => Action::RequestInvite(k),
            Kind::ProposeAdmin => Action::ProposeAdmin(k),
            Kind::ApproveAdmin => Action::ApproveAdmin(k),
            _ => Action::DeclineRequest(k),
        }
    };
    Ok(Parsed {
        entry: Entry {
            signer,
            seq: s.seq,
            action,
            at,
        },
        signature,
    })
}

// the bytes a key signs: bound to this fleet (its owner key), the signer, the
// sequence number and the action
pub fn signed_bytes(owner: &Key, e: &Entry) -> Vec<u8> {
    let mut b = Vec::with_capacity(SIGN_DOMAIN.len() + 32 + 32 + 8 + 1 + 1 + 39);
    b.extend_from_slice(SIGN_DOMAIN);
    b.extend_from_slice(owner);
    b.extend_from_slice(&e.signer);
    b.extend_from_slice(&e.seq.to_be_bytes());
    b.push(Kind::of(&e.action).tag());
    match &e.action {
        Action::Claim(n) | Action::Rename(n) => {
            b.push(n.bytes().len() as u8);
            b.extend_from_slice(n.bytes());
        }
        Action::Invite(k)
        | Action::RequestInvite(k)
        | Action::ProposeAdmin(k)
        | Action::ApproveAdmin(k)
        | Action::DeclineRequest(k) => b.extend_from_slice(k),
        Action::Heartbeat => {}
    }
    b
}

// each record's hash covers the one before it, so a client that holds a
// head can tell whether a later log extends it; it covers the Worker's time
// stamp too, which the signature cannot
pub fn chain(prev: &Hash, index: u64, at: u64, signed: &[u8], signature: &Signature) -> Hash {
    let mut h = Sha256::new();
    h.update(CHAIN_DOMAIN);
    h.update(prev);
    h.update(index.to_be_bytes());
    h.update(at.to_be_bytes());
    h.update(signed);
    h.update(signature);
    h.finalize().into()
}

pub fn request(e: &Entry, signature: &Signature) -> Signed {
    let (name, key) = match &e.action {
        Action::Claim(n) | Action::Rename(n) => {
            (Some(String::from_utf8_lossy(n.bytes()).into_owned()), None)
        }
        Action::Invite(k)
        | Action::RequestInvite(k)
        | Action::ProposeAdmin(k)
        | Action::ApproveAdmin(k)
        | Action::DeclineRequest(k) => (None, Some(hex::encode(k))),
        Action::Heartbeat => (None, None),
    };
    Signed {
        action: Kind::of(&e.action).path().to_string(),
        signer: hex::encode(e.signer),
        seq: e.seq,
        name,
        key,
        signature: hex::encode(signature),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    pub index: u64,
    // log time, stamped by the Worker
    pub at: u64,
    #[serde(flatten)]
    pub signed: Signed,
    pub hash: String,
}
