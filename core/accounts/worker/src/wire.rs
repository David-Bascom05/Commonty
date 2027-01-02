// What clients send and sign, and what the log records. Requests are JSON;
// the signature covers fixed bytes (`signed_bytes`), never the JSON, so any
// client can rebuild them exactly. A record is either a names-log entry
// (accounts-core's log) or a sign-in step (accounts-core's signin). Each is
// signed by `by`: the account's key itself, its root, or one of its ways in.
// The fleet's key (the Worker's FLEET_OWNER) is no one's: the fleet's admin
// keys (fleet.json, SSH keys) sign for it, with an SSH signature (`ssh`), and
// only invites. The rules let it invite only before the first account.

use crate::closing;
use crate::recovery_contacts as contacts;
use crate::sshsig;
use commonty_accounts_core::policy;
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::{Change, Step, Way};
use commonty_accounts_core::username::Name;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SIGN_DOMAIN: &[u8] = b"commonty-accounts/v1\0";
pub const CHAIN_DOMAIN: &[u8] = b"commonty-accounts-log/v1\0";
pub const HOLD_DOMAIN: &[u8] = b"commonty-accounts-hold/v1\0";
// what a key signs to become one of an account's ways in, or its root
pub const WAY_DOMAIN: &[u8] = b"commonty-accounts-way/v1\0";
pub const ROOT_DOMAIN: &[u8] = b"commonty-accounts-root/v1\0";
// what the admin's ssh-keygen -Y sign is told
pub const SSH_NAMESPACE: &str = "commonty-users";

pub type Hash = [u8; 32];
pub type Signature = [u8; 64];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ban,
    ExtendExport,
    Purge,
    Claim,
    Rename,
    Invite,
    RequestInvite,
    ProposeAdmin,
    ApproveAdmin,
    DeclineRequest,
    Heartbeat,
    Register,
    AddWay,
    RemoveWay,
    CancelInvite,
    Demote,
    RemoveMember,
    RotateRoot,
    Contest,
    CancelRemoval,
    DisputeRemoval,
    // a lost recovery key's replacement asked by a device, and called off
    AskRoot,
    CancelRoot,
    RootByDevice,
    // an organisation's name (docs/design/accounts.md, Organisations)
    Found,
    // a member's invite of a guest, and a guest closing its account (games.md, Guests)
    InviteGuest,
    Close,
    // an account closed by its recovery key, restored within the 90 days,
    // and expired after them (closing.rs)
    CloseAccount,
    RestoreAccount,
    ExpireAccount,
    // recovery contacts (recovery_contacts.rs)
    NameContact,
    AcceptContact,
    EndContact,
    AskContact,
    RefuseContact,
    OpenContact,
    TakeContact,
    CloseContact,
    // the fleet's signed accounts.json (declared.rs)
    Declare,
}

pub const KINDS: &[Kind] = &[
    Kind::Ban, Kind::ExtendExport, Kind::Purge,
    Kind::Claim,
    Kind::Rename,
    Kind::Invite,
    Kind::RequestInvite,
    Kind::ProposeAdmin,
    Kind::ApproveAdmin,
    Kind::DeclineRequest,
    Kind::Heartbeat,
    Kind::Register,
    Kind::AddWay,
    Kind::RemoveWay,
    Kind::CancelInvite,
    Kind::Demote,
    Kind::RemoveMember,
    Kind::RotateRoot,
    Kind::Contest,
    Kind::CancelRemoval,
    Kind::DisputeRemoval,
    Kind::AskRoot,
    Kind::CancelRoot,
    Kind::RootByDevice,
    Kind::Found,
    Kind::InviteGuest,
    Kind::Close,
    Kind::CloseAccount,
    Kind::RestoreAccount,
    Kind::ExpireAccount,
    Kind::NameContact,
    Kind::AcceptContact,
    Kind::EndContact,
    Kind::AskContact,
    Kind::RefuseContact,
    Kind::OpenContact,
    Kind::TakeContact,
    Kind::CloseContact,
    Kind::Declare,
];

impl Kind {
    pub fn from_path(p: &str) -> Option<Kind> {
        KINDS.iter().copied().find(|k| k.path() == p)
    }

    pub fn path(self) -> &'static str {
        match self {
            Kind::Ban => "ban",
            Kind::ExtendExport => "extend-export",
            Kind::Purge => "purge",
            Kind::Claim => "claim",
            Kind::Rename => "rename",
            Kind::Invite => "invite",
            Kind::RequestInvite => "request-invite",
            Kind::ProposeAdmin => "propose-admin",
            Kind::ApproveAdmin => "approve-admin",
            Kind::DeclineRequest => "decline-request",
            Kind::Heartbeat => "heartbeat",
            Kind::Register => "register",
            Kind::AddWay => "add-way",
            Kind::RemoveWay => "remove-way",
            Kind::CancelInvite => "cancel-invite",
            Kind::Demote => "demote",
            Kind::RemoveMember => "remove-member",
            Kind::RotateRoot => "rotate-root",
            Kind::Contest => "contest",
            Kind::CancelRemoval => "cancel-removal",
            Kind::DisputeRemoval => "dispute-removal",
            Kind::AskRoot => "ask-root",
            Kind::CancelRoot => "cancel-root",
            Kind::RootByDevice => "rotate-root-by-device",
            Kind::Found => "found",
            Kind::InviteGuest => "invite-guest",
            Kind::Close => "close",
            Kind::CloseAccount => "close-account",
            Kind::RestoreAccount => "restore-account",
            Kind::ExpireAccount => "expire-account",
            Kind::NameContact => "name-contact",
            Kind::AcceptContact => "accept-contact",
            Kind::EndContact => "end-contact",
            Kind::AskContact => "ask-contact",
            Kind::RefuseContact => "refuse-contact",
            Kind::OpenContact => "open-contact",
            Kind::TakeContact => "take-contact",
            Kind::CloseContact => "close-contact",
            Kind::Declare => "declare",
        }
    }

    fn tag(self) -> u8 {
        match self {
            Kind::Ban => 40,
            Kind::ExtendExport => 41,
            Kind::Purge => 42,
            Kind::Claim => 1,
            Kind::Rename => 2,
            Kind::Invite => 3,
            Kind::RequestInvite => 4,
            Kind::ProposeAdmin => 5,
            Kind::ApproveAdmin => 6,
            Kind::DeclineRequest => 7,
            Kind::Heartbeat => 8,
            Kind::Register => 9,
            Kind::AddWay => 10,
            Kind::RemoveWay => 11,
            Kind::CancelInvite => 12,
            Kind::Demote => 13,
            Kind::RemoveMember => 14,
            Kind::RotateRoot => 15,
            Kind::Contest => 16,
            Kind::CancelRemoval => 17,
            Kind::DisputeRemoval => 18,
            Kind::AskRoot => 19,
            Kind::CancelRoot => 20,
            Kind::RootByDevice => 21,
            // kept clear of the sign-in kinds that come after 14
            Kind::Found => 32,
            Kind::InviteGuest => 33,
            Kind::Close => 34,
            Kind::CloseAccount => 43,
            Kind::RestoreAccount => 44,
            Kind::ExpireAccount => 45,
            Kind::Declare => 50,
            Kind::NameContact => 51,
            Kind::AcceptContact => 52,
            Kind::EndContact => 53,
            Kind::AskContact => 54,
            Kind::RefuseContact => 55,
            Kind::OpenContact => 56,
            Kind::TakeContact => 57,
            Kind::CloseContact => 58,
        }
    }

    pub fn of(a: &Act) -> Kind {
        match a {
            Act::Policy(e) => match e.change {
                policy::Change::Ban { .. } => Kind::Ban,
                policy::Change::Extend { .. } => Kind::ExtendExport,
                policy::Change::Purge { .. } => Kind::Purge,
            },
            Act::Closing(e) => match e.change {
                closing::Change::Close => Kind::CloseAccount,
                closing::Change::Restore => Kind::RestoreAccount,
                closing::Change::Expire => Kind::ExpireAccount,
            },
            Act::Contact(e) => match e.change {
                contacts::Change::Name { .. } => Kind::NameContact,
                contacts::Change::Accept { .. } => Kind::AcceptContact,
                contacts::Change::End => Kind::EndContact,
                contacts::Change::Ask => Kind::AskContact,
                contacts::Change::No => Kind::RefuseContact,
                contacts::Change::Open => Kind::OpenContact,
                contacts::Change::Take => Kind::TakeContact,
                contacts::Change::Close => Kind::CloseContact,
            },
            Act::Declare(_) => Kind::Declare,
            Act::Names(e) => match &e.action {
                Action::Claim(_) => Kind::Claim,
                Action::Rename(_) => Kind::Rename,
                Action::Invite(_) => Kind::Invite,
                Action::RequestInvite(_) => Kind::RequestInvite,
                Action::ProposeAdmin(_) => Kind::ProposeAdmin,
                Action::ApproveAdmin(_) => Kind::ApproveAdmin,
                Action::DeclineRequest(_) => Kind::DeclineRequest,
                Action::Heartbeat => Kind::Heartbeat,
                Action::CancelInvite(_) => Kind::CancelInvite,
                Action::Demote(_) => Kind::Demote,
                Action::Remove(_) => Kind::RemoveMember,
                Action::Found(..) => Kind::Found,
                Action::InviteGuest(_) => Kind::InviteGuest,
                Action::Close => Kind::Close,
            },
            Act::SignIn(s) => match s.change {
                Change::Register(..) => Kind::Register,
                Change::Add(_) => Kind::AddWay,
                Change::Remove(_) => Kind::RemoveWay,
                Change::Root(..) => Kind::RotateRoot,
                Change::Contest => Kind::Contest,
                Change::Cancel(_) => Kind::CancelRemoval,
                Change::Dispute(_) => Kind::DisputeRemoval,
                Change::AskRoot(_) => Kind::AskRoot,
                Change::CancelRoot => Kind::CancelRoot,
                Change::RootByDevice(_) => Kind::RootByDevice,
            },
        }
    }
}

// one record's content: a names-log entry or a sign-in step
#[derive(Clone, Debug)]
pub enum Act {
    Policy(policy::Entry),
    Closing(closing::Entry),
    Contact(contacts::Entry),
    Names(Entry),
    SignIn(Step),
    Declare(Declaration),
}

// fleet/accounts.json as committed: its text, which the release key's SSH
// signature covers, and what it says. `signer` is the fleet's key, `serial`
// the file's own
#[derive(Clone, Debug)]
pub struct Declaration {
    pub signer: Key,
    pub text: String,
    pub file: crate::declared::File,
}

impl Act {
    // the names-log key the record is about
    pub fn signer(&self) -> Key {
        match self {
            Act::Policy(e) => e.signer,
            Act::Closing(e) => e.account,
            Act::Contact(e) => e.account,
            Act::Names(e) => e.signer,
            Act::SignIn(s) => s.account,
            Act::Declare(d) => d.signer,
        }
    }

    pub fn seq(&self) -> u64 {
        match self {
            Act::Policy(e) => e.seq,
            Act::Closing(e) => e.seq,
            Act::Contact(e) => e.seq,
            Act::Names(e) => e.seq,
            Act::SignIn(s) => s.seq,
            Act::Declare(d) => d.file.serial,
        }
    }
}

// a request body, and a log record (with `index` and `hash` filled in)
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Signed {
    // Signed policy timestamp/deadline; never the Worker-stamped log time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_time: Option<u64>,
    pub action: String,
    pub signer: String,
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    // the storage owner key, for register; the new root, for rotate-root
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    // the kind of way in, for register and add-way
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<u8>,
    // who signed, when not the signer itself
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    // an admin's SSH signature (armoured), in place of `signature`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<String>,
    // the added way's own signature of way_bytes: it is that key's holder's
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    // the root's signature of root_bytes, when the root is not the account's key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_proof: Option<String>,
    // fleet/accounts.json's text, for declare
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declaration: Option<String>,
    // a recovery contact's: the hash of their account (name), or the key
    // their part is sealed to (accept), and the wait in days (name)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u16>,
    #[serde(default)]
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

pub fn hex32(s: &str) -> Result<[u8; 32], Malformed> {
    let mut out = [0u8; 32];
    hex::decode_to_slice(s, &mut out).map_err(|_| Malformed::Key)?;
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sig {
    Ed(Signature),
    // an armoured SSH signature by one of the fleet's admin keys
    Ssh(String),
}

impl Sig {
    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Sig::Ed(s) => s.to_vec(),
            Sig::Ssh(s) => s.as_bytes().to_vec(),
        }
    }
}

pub struct Parsed {
    pub act: Act,
    // the co-signatures of the keys the record adds, by key and signed bytes
    pub proofs: Vec<(Key, Vec<u8>, Signature)>,
    // the key that signed; for an SSH signature, the fleet's key it speaks for
    pub by: Key,
    pub sig: Sig,
}

pub fn parse(owner: &Key, body: &[u8], at: u64) -> Result<(Signed, Parsed), Malformed> {
    let s: Signed = serde_json::from_slice(body).map_err(|_| Malformed::Json)?;
    let kind = Kind::from_path(&s.action).ok_or(Malformed::Action)?;
    let p = to_entry(owner, kind, &s, at)?;
    Ok((s, p))
}

fn none(o: &Option<impl Sized>) -> Result<(), Malformed> {
    if o.is_some() {
        return Err(Malformed::Action);
    }
    Ok(())
}

pub fn to_entry(owner: &Key, kind: Kind, s: &Signed, at: u64) -> Result<Parsed, Malformed> {
    if Kind::from_path(&s.action) != Some(kind) {
        return Err(Malformed::Action);
    }
    let signer = hex32(&s.signer)?;
    let expiry = kind == Kind::ExpireAccount;
    let sig = match &s.ssh {
        // an expiry is nobody's: the rules take it by the log's time alone
        _ if expiry => {
            if !s.signature.is_empty() || s.by.is_some() || s.ssh.is_some() {
                return Err(Malformed::Signature);
            }
            Sig::Ed([0; 64])
        }
        Some(armour) => {
            if !s.signature.is_empty() || s.by.is_some() {
                return Err(Malformed::Signature);
            }
            Sig::Ssh(armour.clone())
        }
        None => {
            let mut signature = [0u8; 64];
            hex::decode_to_slice(&s.signature, &mut signature).map_err(|_| Malformed::Signature)?;
            Sig::Ed(signature)
        }
    };
    let by = match &s.by {
        Some(b) => hex32(b)?,
        None => signer,
    };
    let key = |o: &Option<String>| -> Result<Key, Malformed> {
        hex32(o.as_deref().ok_or(Malformed::Key)?)
    };
    let way_kind = || s.way.ok_or(Malformed::Action);
    let sig64 = |o: &Option<String>| -> Result<Option<Signature>, Malformed> {
        match o {
            None => Ok(None),
            Some(h) => {
                let mut out = [0u8; 64];
                hex::decode_to_slice(h, &mut out).map_err(|_| Malformed::Signature)?;
                Ok(Some(out))
            }
        }
    };
    let way_proof = sig64(&s.proof)?;
    let root_proof = sig64(&s.root_proof)?;
    let mut proofs = Vec::new();
    let mut proven = true;
    if !matches!(kind, Kind::Ban | Kind::ExtendExport | Kind::Purge) { none(&s.policy_time)?; }
    if kind != Kind::Declare { none(&s.declaration)?; }
    if !matches!(kind, Kind::NameContact | Kind::AcceptContact) { none(&s.contact)?; }
    if kind != Kind::NameContact { none(&s.days)?; }
    let act = match kind {
        Kind::NameContact => {
            none(&s.name)?;
            let change = contacts::Change::Name { key: key(&s.key)?, who: key(&s.contact)?, days: s.days.ok_or(Malformed::Action)? };
            Act::Contact(contacts::Entry { account: signer, by, seq: s.seq, change, at })
        }
        Kind::AcceptContact => {
            none(&s.name)?;
            let (own, seal) = (key(&s.key)?, key(&s.contact)?);
            // the contact's own key signs too: bound to this account and step
            let p = way_proof.ok_or(Malformed::Signature)?;
            proofs.push((own, accept_contact_bytes(owner, &signer, &by, &own, &seal, s.seq), p));
            let change = contacts::Change::Accept { key: own, seal };
            Act::Contact(contacts::Entry { account: signer, by, seq: s.seq, change, at })
        }
        Kind::EndContact | Kind::AskContact | Kind::RefuseContact | Kind::OpenContact | Kind::TakeContact | Kind::CloseContact => {
            none(&s.name)?;
            none(&s.key)?;
            let change = match kind {
                Kind::EndContact => contacts::Change::End,
                Kind::AskContact => contacts::Change::Ask,
                Kind::RefuseContact => contacts::Change::No,
                Kind::OpenContact => contacts::Change::Open,
                Kind::TakeContact => contacts::Change::Take,
                _ => contacts::Change::Close,
            };
            Act::Contact(contacts::Entry { account: signer, by, seq: s.seq, change, at })
        }
        Kind::Declare => {
            none(&s.name)?;
            none(&s.key)?;
            if s.ssh.is_none() {
                return Err(Malformed::Signature);
            }
            let text = s.declaration.clone().ok_or(Malformed::Action)?;
            let file = crate::declared::File::parse(&text).map_err(|_| Malformed::Action)?;
            if signer != *owner || file.fleet != *owner || file.serial != s.seq {
                return Err(Malformed::Action);
            }
            Act::Declare(Declaration { signer, text, file })
        }
        Kind::Ban | Kind::ExtendExport | Kind::Purge => {
            none(&s.name)?;
            let time = s.policy_time.ok_or(Malformed::Action)?;
            let change = match kind {
                Kind::Ban => policy::Change::Ban { at: time },
                Kind::ExtendExport => policy::Change::Extend { deadline: time },
                _ => policy::Change::Purge { at: time },
            };
            Act::Policy(policy::Entry { signer, target: key(&s.key)?, seq: s.seq, change })
        }
        Kind::CloseAccount | Kind::RestoreAccount | Kind::ExpireAccount => {
            none(&s.name)?;
            none(&s.key)?;
            let change = match kind {
                Kind::CloseAccount => closing::Change::Close,
                Kind::RestoreAccount => closing::Change::Restore,
                _ => closing::Change::Expire,
            };
            Act::Closing(closing::Entry { account: signer, by, seq: s.seq, change, at })
        }
        Kind::Heartbeat | Kind::Close => {
            none(&s.name)?;
            none(&s.key)?;
            Act::Names(Entry {
                signer,
                seq: s.seq,
                action: if kind == Kind::Close { Action::Close } else { Action::Heartbeat },
                at,
            })
        }
        Kind::Found => {
            let raw = s.name.as_deref().ok_or(Malformed::Name)?;
            let n = Name::stored(raw.as_bytes()).ok_or(Malformed::Name)?;
            // the organisation's key is made from the founding, never chosen:
            // nobody holds a secret for it or can aim it at a key in use
            let k = org_key(owner, &signer, s.seq, n.bytes());
            if let Some(sent) = &s.key {
                if key(&Some(sent.clone()))? != k {
                    return Err(Malformed::Key);
                }
            }
            Act::Names(Entry {
                signer,
                seq: s.seq,
                action: Action::Found(n, k),
                at,
            })
        }
        Kind::Claim | Kind::Rename => {
            none(&s.key)?;
            let raw = s.name.as_deref().ok_or(Malformed::Name)?;
            // the one place a name enters: checked before anything else sees it.
            // Read back from the log it need only stand; a new one is held to
            // today's rule by log::admit
            let n = Name::stored(raw.as_bytes()).ok_or(Malformed::Name)?;
            let action = if kind == Kind::Claim {
                Action::Claim(n)
            } else {
                Action::Rename(n)
            };
            Act::Names(Entry {
                signer,
                seq: s.seq,
                action,
                at,
            })
        }
        Kind::Register => {
            none(&s.name)?;
            let root = key(&s.root)?;
            let w = Way {
                key: key(&s.key)?,
                kind: way_kind()?,
            };
            match way_proof {
                Some(p) => proofs.push((w.key, way_bytes(owner, &signer, &w), p)),
                None => proven = false,
            }
            if root != signer {
                match root_proof {
                    Some(p) => proofs.push((root, root_bytes(owner, &signer, &root), p)),
                    None => proven = false,
                }
            } else {
                none(&root_proof)?;
            }
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::Register(root, w),
                proven,
                at,
            })
        }
        Kind::AddWay => {
            none(&s.name)?;
            none(&s.root)?;
            none(&root_proof)?;
            let w = Way {
                key: key(&s.key)?,
                kind: way_kind()?,
            };
            match way_proof {
                Some(p) => proofs.push((w.key, way_bytes(owner, &signer, &w), p)),
                None => proven = false,
            }
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::Add(w),
                proven,
                at,
            })
        }
        Kind::RotateRoot => {
            none(&s.name)?;
            // the new root and the witnessing way both sign rotate_bytes: bound
            // to this rotation, its old root and its sequence number
            let root = key(&s.root)?;
            let witness = key(&s.key)?;
            let msg = rotate_bytes(owner, &signer, &by, &root, &witness, s.seq);
            match root_proof {
                Some(p) => proofs.push((root, msg.clone(), p)),
                None => proven = false,
            }
            match way_proof {
                Some(p) => proofs.push((witness, msg, p)),
                None => proven = false,
            }
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::Root(root, witness),
                proven,
                at,
            })
        }
        Kind::AskRoot => {
            none(&s.name)?;
            none(&s.key)?;
            // the new key signs ask_root_bytes: bound to this ask and its number
            let root = key(&s.root)?;
            match root_proof {
                Some(p) => proofs.push((root, ask_root_bytes(owner, &signer, &by, &root, s.seq), p)),
                None => proven = false,
            }
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::AskRoot(root),
                proven,
                at,
            })
        }
        Kind::RootByDevice => {
            none(&s.name)?;
            none(&s.key)?;
            // the new key signs rotate_bytes with the device as signer and
            // witness: bound to this account, the device and the step's number
            let root = key(&s.root)?;
            match root_proof {
                Some(p) => proofs.push((root, rotate_bytes(owner, &signer, &by, &root, &by, s.seq), p)),
                None => proven = false,
            }
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::RootByDevice(root),
                proven,
                at,
            })
        }
        Kind::CancelRoot => {
            none(&s.name)?;
            none(&s.key)?;
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::CancelRoot,
                proven: true,
                at,
            })
        }
        Kind::Contest => {
            none(&s.name)?;
            none(&s.key)?;
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::Contest,
                proven: true,
                at,
            })
        }
        Kind::RemoveWay => {
            none(&s.name)?;
            none(&s.root)?;
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::Remove(key(&s.key)?),
                proven: true,
                at,
            })
        }
        Kind::CancelRemoval => {
            none(&s.name)?;
            none(&s.root)?;
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::Cancel(key(&s.key)?),
                proven: true,
                at,
            })
        }
        Kind::DisputeRemoval => {
            none(&s.name)?;
            none(&s.root)?;
            Act::SignIn(Step {
                account: signer,
                by,
                seq: s.seq,
                change: Change::Dispute(key(&s.key)?),
                proven: true,
                at,
            })
        }
        _ => {
            none(&s.name)?;
            let k = key(&s.key)?;
            let action = match kind {
                Kind::Invite => Action::Invite(k),
                Kind::RequestInvite => Action::RequestInvite(k),
                Kind::ProposeAdmin => Action::ProposeAdmin(k),
                Kind::ApproveAdmin => Action::ApproveAdmin(k),
                Kind::CancelInvite => Action::CancelInvite(k),
                Kind::Demote => Action::Demote(k),
                Kind::RemoveMember => Action::Remove(k),
                Kind::InviteGuest => Action::InviteGuest(k),
                _ => Action::DeclineRequest(k),
            };
            Act::Names(Entry {
                signer,
                seq: s.seq,
                action,
                at,
            })
        }
    };
    if !matches!(kind, Kind::Register | Kind::AddWay) {
        none(&s.way)?;
    }
    if !matches!(kind, Kind::Register | Kind::RotateRoot | Kind::AskRoot | Kind::RootByDevice) {
        none(&s.root)?;
        none(&s.root_proof)?;
    }
    if !matches!(kind, Kind::Register | Kind::AddWay | Kind::RotateRoot | Kind::AcceptContact) {
        none(&s.proof)?;
    }
    Ok(Parsed {
        act,
        proofs,
        by,
        sig,
    })
}

// The bytes a key signs: bound to this fleet (its owner key), the record's
// account, who signs, the sequence number and the action.
pub fn signed_bytes(owner: &Key, act: &Act, by: &Key) -> Vec<u8> {
    let mut b = Vec::with_capacity(SIGN_DOMAIN.len() + 32 * 4 + 8 + 2 + 39);
    b.extend_from_slice(SIGN_DOMAIN);
    b.extend_from_slice(owner);
    b.extend_from_slice(&act.signer());
    b.extend_from_slice(by);
    b.extend_from_slice(&act.seq().to_be_bytes());
    b.push(Kind::of(act).tag());
    match act {
        Act::Declare(d) => b.extend_from_slice(&Sha256::digest(d.text.as_bytes())),
        Act::Policy(e) => {
            b.extend_from_slice(&e.target);
            let time = match e.change { policy::Change::Ban { at } | policy::Change::Purge { at } => at, policy::Change::Extend { deadline } => deadline };
            b.extend_from_slice(&time.to_be_bytes());
        }
        // the header says it all: the account, who signs, the number, the kind
        Act::Closing(_) => {}
        Act::Contact(e) => match &e.change {
            contacts::Change::Name { key, who, days } => {
                b.extend_from_slice(key);
                b.extend_from_slice(who);
                b.extend_from_slice(&days.to_be_bytes());
            }
            contacts::Change::Accept { key, seal } => {
                b.extend_from_slice(key);
                b.extend_from_slice(seal);
            }
            _ => {}
        },
        Act::Names(e) => match &e.action {
            Action::Claim(n) | Action::Rename(n) => {
                b.push(n.bytes().len() as u8);
                b.extend_from_slice(n.bytes());
            }
            Action::Invite(k)
            | Action::RequestInvite(k)
            | Action::ProposeAdmin(k)
            | Action::ApproveAdmin(k)
            | Action::DeclineRequest(k)
            | Action::CancelInvite(k)
            | Action::Demote(k)
            | Action::Remove(k)
            | Action::InviteGuest(k) => b.extend_from_slice(k),
            Action::Heartbeat | Action::Close => {}
            Action::Found(n, k) => {
                b.push(n.bytes().len() as u8);
                b.extend_from_slice(n.bytes());
                b.extend_from_slice(k);
            }
        },
        Act::SignIn(s) => match &s.change {
            Change::Register(root, w) => {
                b.extend_from_slice(root);
                b.push(w.kind);
                b.extend_from_slice(&w.key);
            }
            Change::Add(w) => {
                b.push(w.kind);
                b.extend_from_slice(&w.key);
            }
            Change::Remove(k) => b.extend_from_slice(k),
            Change::Root(k, w) => {
                b.extend_from_slice(k);
                b.extend_from_slice(w);
            }
            Change::Contest | Change::CancelRoot => {}
            Change::Cancel(k) | Change::Dispute(k) | Change::AskRoot(k) | Change::RootByDevice(k) => b.extend_from_slice(k),
        },
    }
    b
}

// What a key signs to be listed as a way in of `account` in this fleet: its
// co-signature on the step. Not bound to the step's sequence number, so it
// can be made before; a key is listed at most once ever, so it is good once.
pub fn way_bytes(owner: &Key, account: &Key, w: &Way) -> Vec<u8> {
    let mut b = WAY_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.push(w.kind);
    b.extend_from_slice(&w.key);
    b
}

pub fn root_bytes(owner: &Key, account: &Key, root: &Key) -> Vec<u8> {
    let mut b = ROOT_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(root);
    b
}

pub const ROTATE_DOMAIN: &[u8] = b"commonty-accounts-rotate-root/v1\0";

// what the new root and the witnessing way sign to hand the root over: this
// account, its root now, the new root, the witness and the step's number
pub fn rotate_bytes(owner: &Key, account: &Key, by: &Key, root: &Key, witness: &Key, seq: u64) -> Vec<u8> {
    let mut b = ROTATE_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(root);
    b.extend_from_slice(witness);
    b.extend_from_slice(&seq.to_be_bytes());
    b
}

pub const ASK_ROOT_DOMAIN: &[u8] = b"commonty-accounts-ask-root/v1\0";

// what the new key signs when a device asks for it to replace a lost
// recovery key: this account, the device that asks, the key and the step's number
pub fn ask_root_bytes(owner: &Key, account: &Key, by: &Key, root: &Key, seq: u64) -> Vec<u8> {
    let mut b = ASK_ROOT_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(root);
    b.extend_from_slice(&seq.to_be_bytes());
    b
}

pub const ACCEPT_CONTACT_DOMAIN: &[u8] = b"commonty-accounts-accept-contact/v1\0";

// what a recovery contact's own key signs when it accepts with the one-off
// key `by`: this account, the key its part is sealed to and the step's number
pub fn accept_contact_bytes(owner: &Key, account: &Key, by: &Key, key: &Key, seal: &Key, seq: u64) -> Vec<u8> {
    let mut b = ACCEPT_CONTACT_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(key);
    b.extend_from_slice(seal);
    b.extend_from_slice(&seq.to_be_bytes());
    b
}

pub const REGISTER_DOMAIN: &[u8] = b"commonty-accounts-password-register/v1\0";

// what a way signs to register a password for its account: bound to the
// OPAQUE request itself (its SHA-256)
pub fn register_bytes(owner: &Key, account: &Key, by: &Key, seq: u64, request: &[u8]) -> Vec<u8> {
    let mut b = REGISTER_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&seq.to_be_bytes());
    b.extend_from_slice(&Sha256::digest(request));
    b
}

pub const EMAIL_DOMAIN: &[u8] = b"commonty-accounts-email/v1\0";
pub const INVITES_DOMAIN: &[u8] = b"commonty-accounts-invites/v1\0";
pub const TMDB_DOMAIN: &[u8] = b"commonty-accounts-tmdb/v1\0";

// what a way signs to change its account's outside address
pub fn email_bytes(owner: &Key, account: &Key, by: &Key, seq: u64, email: &str) -> Vec<u8> {
    let mut b = EMAIL_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&seq.to_be_bytes());
    b.extend_from_slice(email.as_bytes());
    b
}

// what an admin's way signs to read the open invites, at a time near now
pub fn invites_bytes(owner: &Key, account: &Key, by: &Key, at: u64) -> Vec<u8> {
    let mut b = INVITES_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b
}

// what a way signs to be given the fleet's TMDB read token, at a time near now
pub fn tmdb_bytes(owner: &Key, account: &Key, by: &Key, at: u64) -> Vec<u8> {
    let mut b = TMDB_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b
}

// what an invite's key signs to hold a name for 30 minutes
pub fn hold_bytes(owner: &Key, invite: &Key, name: &[u8]) -> Vec<u8> {
    let mut b = HOLD_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(invite);
    b.push(name.len() as u8);
    b.extend_from_slice(name);
    b
}

// Each record's hash covers the one before it, so a client that holds a
// head can tell whether a later log extends it; it covers the Worker's time
// stamp too, which the signature cannot.
pub fn chain(prev: &Hash, index: u64, at: u64, signed: &[u8], signature: &[u8]) -> Hash {
    let mut h = Sha256::new();
    h.update(CHAIN_DOMAIN);
    h.update(prev);
    h.update(index.to_be_bytes());
    h.update(at.to_be_bytes());
    h.update(signed);
    h.update(signature);
    h.finalize().into()
}

pub fn request(act: &Act, by: &Key, sig: &Sig) -> Signed {
    let mut s = Signed {
        action: Kind::of(act).path().to_string(),
        signer: hex::encode(act.signer()),
        seq: act.seq(),
        ..Signed::default()
    };
    match act {
        Act::Declare(d) => s.declaration = Some(d.text.clone()),
        Act::Policy(e) => {
            s.key = Some(hex::encode(e.target));
            s.policy_time = Some(match e.change { policy::Change::Ban { at } | policy::Change::Purge { at } => at, policy::Change::Extend { deadline } => deadline });
        }
        Act::Closing(_) => {}
        Act::Contact(e) => match &e.change {
            contacts::Change::Name { key, who, days } => {
                s.key = Some(hex::encode(key));
                s.contact = Some(hex::encode(who));
                s.days = Some(*days);
            }
            contacts::Change::Accept { key, seal } => {
                s.key = Some(hex::encode(key));
                s.contact = Some(hex::encode(seal));
            }
            _ => {}
        },
        Act::Names(e) => match &e.action {
            Action::Claim(n) | Action::Rename(n) => {
                s.name = Some(String::from_utf8_lossy(n.bytes()).into_owned())
            }
            Action::Invite(k)
            | Action::RequestInvite(k)
            | Action::ProposeAdmin(k)
            | Action::ApproveAdmin(k)
            | Action::DeclineRequest(k)
            | Action::CancelInvite(k)
            | Action::Demote(k)
            | Action::Remove(k)
            | Action::InviteGuest(k) => s.key = Some(hex::encode(k)),
            Action::Heartbeat | Action::Close => {}
            Action::Found(n, k) => {
                s.name = Some(String::from_utf8_lossy(n.bytes()).into_owned());
                s.key = Some(hex::encode(k));
            }
        },
        Act::SignIn(st) => match &st.change {
            Change::Register(root, w) => {
                s.root = Some(hex::encode(root));
                s.key = Some(hex::encode(w.key));
                s.way = Some(w.kind);
            }
            Change::Add(w) => {
                s.key = Some(hex::encode(w.key));
                s.way = Some(w.kind);
            }
            Change::Remove(k) => s.key = Some(hex::encode(k)),
            Change::Root(k, w) => {
                s.root = Some(hex::encode(k));
                s.key = Some(hex::encode(w));
            }
            Change::Contest | Change::CancelRoot => {}
            Change::Cancel(k) | Change::Dispute(k) => s.key = Some(hex::encode(k)),
            Change::AskRoot(k) | Change::RootByDevice(k) => s.root = Some(hex::encode(k)),
        },
    }
    match sig {
        // an expiry is signed by nobody
        Sig::Ed(_) if matches!(act, Act::Closing(e) if e.change == closing::Change::Expire) => {}
        Sig::Ed(sig) => {
            s.signature = hex::encode(sig);
            if *by != act.signer() {
                s.by = Some(hex::encode(by));
            }
        }
        Sig::Ssh(armour) => s.ssh = Some(armour.clone()),
    }
    s
}

// Whether `sig` is good: an Ed25519 signature by `by`, or an SSH signature
// by one of `admins` (fleet.json's adminKeys lines) for the fleet's key.
// A point encoded the one way: y below the field's prime (2^255 - 19), as
// the storage core and the Workers check, so none disagrees on a signature
fn canonical(b: &[u8; 32]) -> bool {
    let mut y = *b;
    y[31] &= 0x7f;
    let mut i = 31;
    loop {
        let p = if i == 0 { 0xed } else if i == 31 { 0x7f } else { 0xff };
        if y[i] != p {
            return y[i] < p;
        }
        if i == 0 {
            return false;
        }
        i -= 1;
    }
}

// strict Ed25519, the key and R canonical
pub fn ed_ok(key: &Key, msg: &[u8], sig: &Signature) -> bool {
    let mut r = [0u8; 32];
    r.copy_from_slice(&sig[..32]);
    if !canonical(key) || !canonical(&r) {
        return false;
    }
    match ed25519_dalek::VerifyingKey::from_bytes(key) {
        Ok(k) => k
            .verify_strict(msg, &ed25519_dalek::Signature::from_bytes(sig))
            .is_ok(),
        Err(_) => false,
    }
}

pub fn verify(owner: &Key, admins: &[String], p: &Parsed) -> bool {
    if !fleet_key_ok(owner, p) {
        return false;
    }
    for (k, msg, sig) in &p.proofs {
        if !ed_ok(k, msg, sig) {
            return false;
        }
    }
    // an expiry carries no signature and gives nobody anything: the rules
    // take it only once the log's time is past the account's deadline
    if let Act::Closing(e) = &p.act {
        if e.change == closing::Change::Expire {
            return p.by == e.account && p.proofs.is_empty() && p.sig == Sig::Ed([0; 64]);
        }
    }
    // a declaration is the committed file and its signature by a release
    // key: the fleet's SSH keys, under a namespace of its own
    if let Act::Declare(d) = &p.act {
        return match &p.sig {
            Sig::Ssh(armour) => sshsig::verify(admins, crate::declared::NAMESPACE, d.text.as_bytes(), armour),
            Sig::Ed(_) => false,
        };
    }
    let msg = signed_bytes(owner, &p.act, &p.by);
    match &p.sig {
        Sig::Ed(signature) => ed_ok(&p.by, &msg, signature),
        Sig::Ssh(armour) => sshsig::verify(admins, SSH_NAMESPACE, &msg, armour),
    }
}

// The fleet's key never becomes an account, a way in or a root, and is never
// invited: it signs invites and the fleet's declared accounts, by an admin
// key, and nothing else.
fn fleet_key_ok(owner: &Key, p: &Parsed) -> bool {
    let named: Vec<Key> = match &p.act {
        Act::Declare(d) => d.file.accounts.iter().map(|a| a.key).collect(),
        Act::Policy(e) => vec![e.target],
        Act::Closing(_) => vec![],
        Act::Contact(e) => match &e.change {
            contacts::Change::Name { key, .. } => vec![*key],
            contacts::Change::Accept { key, .. } => vec![*key],
            _ => vec![],
        },
        Act::Names(e) => match &e.action {
            Action::Invite(k)
            | Action::RequestInvite(k)
            | Action::ProposeAdmin(k)
            | Action::ApproveAdmin(k)
            | Action::DeclineRequest(k)
            | Action::CancelInvite(k)
            | Action::Demote(k)
            | Action::Remove(k)
            | Action::InviteGuest(k) => vec![*k],
            Action::Found(_, k) => vec![*k],
            _ => vec![],
        },
        Act::SignIn(st) => match &st.change {
            Change::Register(root, w) => vec![*root, w.key],
            Change::Add(w) => vec![w.key],
            Change::Remove(k) => vec![*k],
            Change::Root(k, w) => vec![*k, *w],
            Change::Contest | Change::CancelRoot => vec![],
            Change::Cancel(k) | Change::Dispute(k) | Change::AskRoot(k) | Change::RootByDevice(k) => vec![*k],
        },
    };
    if named
        .iter()
        .chain(p.proofs.iter().map(|(k, _, _)| k))
        .any(|k| k == owner)
    {
        return false;
    }
    let invite = matches!(&p.act, Act::Names(e) if matches!(e.action, Action::Invite(_))) || matches!(p.act, Act::Declare(_));
    match p.sig {
        Sig::Ssh(_) => invite && p.by == *owner && p.act.signer() == *owner,
        Sig::Ed(_) => p.by != *owner && p.act.signer() != *owner,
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

// An invite's code, exactly as `commonty account first-invite` and admins' devices make it
// (commonty-accounts' codes::invite_code): 128 random bits and a check byte
// in Crockford base32, upper case, in groups of five; and the invite key it
// gives. Anything else is refused, so an invite email carries nothing else.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub const ORG_KEY_DOMAIN: &[u8] = b"commonty-org-key/v1\0";

// an organisation's key: a hash of the fleet, its founder, the founding's
// sequence number and its first name
pub fn org_key(owner: &Key, founder: &Key, seq: u64, name: &[u8]) -> Key {
    let mut h = Sha256::new();
    h.update(ORG_KEY_DOMAIN);
    h.update(owner);
    h.update(founder);
    h.update(seq.to_be_bytes());
    h.update([name.len() as u8]);
    h.update(name);
    h.finalize().into()
}

pub const INVITE_KEY_DOMAIN: &[u8] = b"commonty-invite-key/v1\0";

pub fn invite_code_key(code: &str) -> Option<Key> {
    let groups: Vec<&str> = code.split('-').collect();
    let lens: Vec<usize> = groups.iter().map(|g| g.len()).collect();
    if lens != [5, 5, 5, 5, 5, 3] {
        return None;
    }
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut bytes = Vec::with_capacity(17);
    for c in groups.concat().bytes() {
        let v = CROCKFORD.iter().position(|&a| a == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if bytes.len() != 17 || Sha256::digest(&bytes[..16])[0] != bytes[16] {
        return None;
    }
    let mut h = Sha256::new();
    h.update(INVITE_KEY_DOMAIN);
    h.update(&bytes[..16]);
    let seed: [u8; 32] = h.finalize().into();
    Some(
        ed25519_dalek::SigningKey::from_bytes(&seed)
            .verifying_key()
            .to_bytes(),
    )
}

// The Worker's word on the whole names log at one point (docs/design/
// accounts.md, Names: copies): its names key (fleet.json usersNamesKey)
// signs how many records, the chain's hash after the last and that record's
// time. A copy of the log, wherever it comes from (the Worker, a box, another
// device), counts only up to a head the Worker signed, so nobody but the
// Worker orders records or stamps their time; two signed heads that do not
// chain are the Worker's own two histories (`HeadsPart`).
pub const HEAD_DOMAIN: &[u8] = b"commonty users log head v1\n";

pub fn head_bytes(owner: &Key, count: u64, hash: &Key, at: u64) -> Vec<u8> {
    let mut b = HEAD_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(&count.to_be_bytes());
    b.extend_from_slice(hash);
    b.extend_from_slice(&at.to_be_bytes());
    b
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SignedHead {
    pub count: u64,
    // hex: the chain's hash after record count - 1 (`Record::hash`)
    pub hash: String,
    // the last record's time (0 for an empty log)
    pub at: u64,
    // hex: the names key's signature over `head_bytes`
    pub sig: String,
}

impl SignedHead {
    pub fn sign(owner: &Key, names: &ed25519_dalek::SigningKey, count: u64, hash: &Key, at: u64) -> SignedHead {
        use ed25519_dalek::Signer;
        SignedHead {
            count,
            hash: hex::encode(hash),
            at,
            sig: hex::encode(names.sign(&head_bytes(owner, count, hash, at)).to_bytes()),
        }
    }

    pub fn hash(&self) -> Option<Key> {
        hex32(&self.hash).ok()
    }

    // signed by `names` for this fleet
    pub fn valid(&self, owner: &Key, names: &Key) -> bool {
        let (Some(hash), Ok(sig)) = (self.hash(), hex::decode(&self.sig)) else {
            return false;
        };
        let Ok(sig) = <[u8; 64]>::try_from(sig.as_slice()) else {
            return false;
        };
        ed_ok(names, &head_bytes(owner, self.count, &hash, self.at), &sig)
    }

    // whether `records` (the log from 0, checked) reach this head and pass
    // through it: the record at count - 1 has its hash and time
    pub fn on(&self, records: &[Record]) -> bool {
        match self.count.checked_sub(1) {
            None => self.hash == hex::encode([0u8; 32]) && self.at == 0,
            Some(i) => records.get(i as usize).is_some_and(|r| r.hash == self.hash && r.at == self.at),
        }
    }

    // whether `records` (the log from 0, checked) part from this head: they
    // go past its point with another record there
    pub fn parts(&self, records: &[Record]) -> bool {
        (records.len() as u64) >= self.count && !self.on(records)
    }
}

// Two signed heads that cannot both be of one log: one count, two hashes.
// Heads at two counts are checked against the records between them
// (`SignedHead::parts`), by whoever holds those.
pub fn heads_part(a: &SignedHead, b: &SignedHead) -> bool {
    a.count == b.count && (a.hash != b.hash || a.at != b.at)
}
