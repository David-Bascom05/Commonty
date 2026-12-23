//! Ordered shared-content receipts. Boxes hold opaque ciphertext; the names
//! Worker orders the small head after checking the live way and access record.
//! Head storage is lazy and bounded, independently of the number of files.


use crate::{orgs, state::Failure, wire::{hex32, Malformed}};
use commonty_accounts_core::{access::{self, Rung, Service, Where}, content::{Head, Operation}, log::Key, signin};
use commonty_accounts_core::policy::Purpose;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const STORED: &str = "~c:";
pub const INDEX: &str = "~ci:";
pub const READERS: &str = "~cr:";
// an album's references into one member's personal space
pub const REFS: &str = "~cf:";
// the most objects one member's references in one album name
pub const MOST_REFS: usize = 65_536;
// how long a write ticket lets a box take blobs into its namespace
pub const TICKET_FOR: u64 = 600;
// tickets and reader namings one account may ask for an hour
pub const ASKS_AN_HOUR: u32 = 1200;
pub const INDEX_PAGE: u64 = 128;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Namespace {
    pub record: String,
    pub service: String,
    pub thing: String,
}
impl Namespace {
    pub fn parsed(&self) -> Result<(Key, Service, Key), Failure> {
        if [&self.record, &self.thing].iter().any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
            return Err(bad());
        }
        let service = match self.service.as_str() {
            "files" => Service::Files, "git" => Service::Git, "photos" => Service::Photos, "movies" => Service::Movies,
            _ => return Err(bad()),
        };
        Ok((hex32(&self.record).map_err(Failure::Malformed)?, service, hex32(&self.thing).map_err(Failure::Malformed)?))
    }
    pub fn storage_key(&self) -> Result<String, Failure> {
        let (record, _, thing) = self.parsed()?;
        Ok(format!("{STORED}{}:{}:{}", hex::encode(record), self.service, hex::encode(thing)))
    }
    pub fn reader_key(&self) -> Result<String, Failure> {
        let (record, _, thing) = self.parsed()?;
        Ok(format!("{READERS}{}:{}:{}", hex::encode(record), self.service, hex::encode(thing)))
    }
    /// Where the namespace's references into the personal space named
    /// `storage` are kept.
    pub fn refs_key(&self, storage: &Key) -> Result<String, Failure> {
        let (record, _, thing) = self.parsed()?;
        Ok(format!("{REFS}{}:{}:{}:{}", hex::encode(record), self.service, hex::encode(thing), hex::encode(storage)))
    }
}

/// A writer's references from a namespace (an album) into the writer's own
/// personal space: the objects (bundles) its entries point at, which the
/// namespace's reader key may then read at a box, and nothing else of that
/// space (shared-content.md, Who reads and writes, rule 8). Each post
/// replaces the writer's whole set.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RefsPost {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub account: String,
    pub by: String,
    pub at: u64,
    pub objects: Vec<String>,
    pub signature: String,
}
impl RefsPost {
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut r = self.clone();
        r.signature.clear();
        let mut b = b"commonty shared content refs v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&r).expect("refs serialization"));
        b
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub sequence: u64,
    pub ciphertext: String,
    pub blob_root: String,
    pub blob_bytes: u64,
    pub blob_count: u64,
    pub logical: String,
    pub protected: String,
    pub keyset: String,
    pub epoch: u64,
    pub generation: u64,
    pub names: u64,
    pub access: u64,
    pub deleted: bool,
}
impl Version {
    pub fn blobs(&self) -> crate::blobs::Root { crate::blobs::Root { hash: self.blob_root.clone(), bytes: self.blob_bytes, count: self.blob_count } }
    pub fn parsed(&self) -> Result<Head, Failure> {
        let place = hex::decode(&self.keyset).map_err(|_| bad())?;
        Ok(Head { sequence: self.sequence,
            ciphertext: hex32(&self.ciphertext).map_err(Failure::Malformed)?,
            blob_root: hex32(&self.blob_root).map_err(Failure::Malformed)?, blob_bytes: self.blob_bytes, blob_count: self.blob_count,
            logical: hex32(&self.logical).map_err(Failure::Malformed)?,
            protected: hex32(&self.protected).map_err(Failure::Malformed)?,
            keyset: crate::mls::place_from(&place).ok_or_else(bad)?,
            epoch: self.epoch, generation: self.generation, names: self.names,
            access: self.access, deleted: self.deleted })
    }
    pub fn from_head(h: &Head) -> Self {
        Self { sequence: h.sequence, ciphertext: hex::encode(h.ciphertext),
            blob_root: hex::encode(h.blob_root), blob_bytes: h.blob_bytes, blob_count: h.blob_count,
            logical: hex::encode(h.logical), protected: hex::encode(h.protected), keyset: hex::encode(crate::mls::place_bytes(&h.keyset)),
            epoch: h.epoch, generation: h.generation, names: h.names,
            access: h.access, deleted: h.deleted }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub account: String,
    pub by: String,
    pub at: u64,
    pub previous: String,
    pub operation: String,
    pub version: Version,
    pub signature: String,
}
impl Request {
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut r = self.clone();
        r.signature.clear();
        let mut b = b"commonty shared content commit v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&r).expect("request serialization"));
        b
    }
    pub fn operation(&self) -> Result<Operation, Failure> {
        match self.operation.as_str() {
            "edit" => Ok(Operation::Edit), "reseal" => Ok(Operation::Reseal), "delete" => Ok(Operation::Delete),
            _ => Err(bad()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub request: Request,
    // The last settings change carries its own accepted authorization. A
    // subsequent writer cannot turn a content signature into Manage power.
    pub settings: Option<SettingsReceipt>,
    pub signature: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SettingsReceipt {
    pub request: Request,
    pub signature: String,
}
impl SettingsReceipt {
    #[doc(hidden)]
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut b = b"commonty shared protected settings v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&self.request).expect("request serialization"));
        b
    }
}
impl Receipt {
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut b = b"commonty shared content receipt v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&(&self.request, &self.settings)).expect("receipt serialization"));
        b
    }
    pub fn verify(&self, owner: &Key, names: &Key) -> Result<(), Failure> {
        verify(names, &self.bytes(owner), &self.signature)?;
        let by = hex32(&self.request.by).map_err(Failure::Malformed)?;
        verify(&by, &self.request.bytes(owner), &self.request.signature)?;
        self.request.namespace.parsed()?;
        self.request.version.parsed()?;
        self.request.operation()?;
        match &self.settings {
            Some(settings) => {
                if settings.request.namespace != self.request.namespace || settings.request.version.protected != self.request.version.protected {
                    return Err(bad());
                }
                verify(names, &settings.bytes(owner), &settings.signature)?;
                verify(&hex32(&settings.request.by).map_err(Failure::Malformed)?, &settings.request.bytes(owner), &settings.request.signature)?;
            }
            None if self.request.version.parsed()?.protected != [0; 32] => return Err(bad()),
            None => {}
        }
        Ok(())
    }

    /// Verify the actual signed policy at acceptance, not an assertion of
    /// permission from the transport or ordering authority. Names/access
    /// prefixes are checked independently of today's changes and removals.
    pub fn verify_policy(&self, owner: &Key, names_key: &Key, admins: &[String], names: &[crate::wire::Record], changes: &[orgs::Stored]) -> Result<(), Failure> {
        self.verify(owner, names_key)?;
        let rung = match self.request.operation()? {
            Operation::Edit | Operation::Reseal => Rung::Write,
            Operation::Delete => Rung::Owner,
        };
        policy_at(&self.request, owner, names_key, admins, names, changes, rung)?;
        if let Some(settings) = &self.settings {
            let initial = settings.request.version.sequence == 0 && settings.request.previous == hex::encode([0; 32]);
            policy_at(&settings.request, owner, names_key, admins, names, changes, if initial { Rung::Write } else { Rung::Manage })?;
        }
        Ok(())
    }
}

/// An entry's signature alone, for an author whose rights were checked.
pub fn entry_signature(by: &Key, bytes: &[u8], signature: &str) -> Result<(), Failure> { verify(by, bytes, signature) }

/// A file entry inside a sealed manifest (storage.md, Key hierarchy): signed
/// by `by`, a way of `account`, over `bytes`, and that way had Write at the
/// thing at the positions and key set epoch of `head`, the head its writer
/// sealed it under. A device takes no entry this refuses, whoever committed
/// the manifest it sits in.
#[allow(clippy::too_many_arguments)]
pub fn entry_policy(owner: &Key, names_key: &Key, admins: &[String], names: &[crate::wire::Record], changes: &[orgs::Stored],
    namespace: &Namespace, account: &Key, by: &Key, at: u64, head: &Head, bytes: &[u8], signature: &str) -> Result<(), Failure> {
    verify(by, bytes, signature)?;
    let request = Request { namespace: namespace.clone(), account: hex::encode(account), by: hex::encode(by), at,
        previous: hex::encode([0u8; 32]), operation: "edit".into(), version: Version::from_head(head), signature: String::new() };
    policy_at(&request, owner, names_key, admins, names, changes, Rung::Write)
}

#[allow(clippy::too_many_arguments)]
fn policy_at(r: &Request, owner: &Key, names_key: &Key, admins: &[String], names: &[crate::wire::Record], changes: &[orgs::Stored], rung: Rung) -> Result<(), Failure> {
    let h = r.version.parsed()?;
    let names = names.get(..usize::try_from(h.names).map_err(|_| bad())?).ok_or_else(bad)?;
    let changes = changes.get(..usize::try_from(h.access).map_err(|_| bad())?).ok_or_else(bad)?;
    let state = crate::state::check_log(*owner, admins, names)?;
    let (record, service, thing) = r.namespace.parsed()?;
    let account = hex32(&r.account).map_err(Failure::Malformed)?;
    let by = hex32(&r.by).map_err(Failure::Malformed)?;
    let i = signin::find(&state.signin, &account).ok_or_else(bad)?;
    if !signin::speaker_ok(&state.signin, &state.names, &account, &by) || !signin::listed(&state.signin.accounts[i].ways, &by) {
        return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
    }
    let purpose = if r.operation()? == Operation::Delete { Purpose::ManageContent } else { Purpose::ContentWrite };
    if !state.access(&account, purpose, r.at) { return Err(Failure::Access("ContentPolicy".into())); }
    let mut checker = orgs::Checker::new(owner, Some(admins), &record).attested_by(Some(*names_key));
    for change in changes { checker.feed(names, change, r.at)?; }
    let access = checker.access().ok_or_else(bad)?;
    let keyset = access::keyset_of(access, service, &thing);
    if !access::allows(access, &account, &Where::Thing(service, thing), rung)
        || !access::same_where(&keyset.at, &h.keyset) || keyset.epoch != h.epoch {
        return Err(Failure::Access("ContentPermission".into()));
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub account: String,
    pub by: String,
    pub at: u64,
    // A fresh random challenge binds both absence and presence responses.
    pub nonce: String,
    pub signature: String,
}
impl Read {
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut r = self.clone();
        r.signature.clear();
        let mut b = b"commonty shared content read v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&r).expect("read serialization"));
        b
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub read: Read,
    pub page: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    pub things: Vec<String>,
    pub page: u64,
    pub more: bool,
    pub names: u64,
    pub access: u64,
    pub nonce: String,
    pub at: u64,
    pub signature: String,
}
impl Listing {
    pub fn bytes(&self, owner: &Key, query: &List) -> Vec<u8> {
        let mut listing = self.clone();
        listing.signature.clear();
        let mut b = b"commonty shared namespace list v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&(query, listing)).expect("listing serialization"));
        b
    }
    pub fn verify(&self, owner: &Key, names: &Key, query: &List) -> Result<(), Failure> {
        if self.page != query.page || self.nonce != query.read.nonce || self.at.abs_diff(query.read.at) > orgs::AT_SLACK
            || self.things.len() > INDEX_PAGE as usize { return Err(bad()); }
        for thing in &self.things { hex32(thing).map_err(Failure::Malformed)?; }
        verify(names, &self.bytes(owner, query), &self.signature)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub names: u64,
    pub access: u64,
    pub receipt: Option<Receipt>,
    pub at: u64,
    pub nonce: String,
    pub signature: String,
}
impl View {
    pub fn bytes(&self, owner: &Key, read: &Read) -> Vec<u8> {
        let mut v = self.clone();
        v.signature.clear();
        let mut b = b"commonty shared content view v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(read.bytes(owner));
        b.extend(serde_json::to_vec(&v).expect("view serialization"));
        b
    }
    pub fn verify(&self, owner: &Key, names: &Key, read: &Read) -> Result<(), Failure> {
        if self.nonce != read.nonce || self.at.abs_diff(read.at) > orgs::AT_SLACK {
            return Err(Failure::Access("StaleContentView".into()));
        }
        verify(names, &self.bytes(owner, read), &self.signature)?;
        if let Some(r) = &self.receipt {
            if r.request.namespace != read.namespace { return Err(bad()); }
            r.verify(owner, names)?;
        }
        Ok(())
    }
}

// Boxes do not learn who (shared-content.md, Who reads and writes). A box
// reads with the namespace's reader key, an Ed25519 key derived from the
// current content key: everyone holding that key signs as the same reader,
// and nobody who lost the key can. A device names the reader's public half
// here; the Worker keeps one per namespace, for the current key set epoch.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReaderPost {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub account: String,
    pub by: String,
    pub at: u64,
    pub keyset: String,
    pub epoch: u64,
    pub generation: u64,
    pub reader: String,
    // the ways in the poster's MLS group for the key set at this generation:
    // everyone who holds the key the reader key is made from
    pub members: Vec<String>,
    // the reader key's own signature (`proof_bytes`): whoever names it holds it
    pub proof: String,
    pub signature: String,
}
impl ReaderPost {
    pub fn proof_bytes(&self, owner: &Key) -> Vec<u8> {
        let mut b = b"commonty shared content reader proof v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&(&self.namespace, &self.keyset, self.epoch, self.generation, &self.account, self.at, &self.members))
            .expect("reader proof serialization"));
        b
    }
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut r = self.clone();
        r.signature.clear();
        let mut b = b"commonty shared content reader v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&r).expect("reader serialization"));
        b
    }
}

/// What a box asks the Worker about a namespace: nothing about who asks.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GateQuery {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub challenge: String,
    // an object of a personal space the namespace references, asked as
    // "<storage>/<object>" (hex): is it granted now?
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
}
/// The Worker's answer to a box: the current reader key (none until a
/// holder of the current key names it), the key set's epoch that write
/// tickets must carry, and whether the namespace was deleted. No account,
/// way or writer.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub reader: Option<String>,
    pub generation: u64,
    pub keyset: String,
    pub epoch: u64,
    // a keyed digest of who may write and who may delete now (`holders`):
    // any change to either, a rung, a way or account policy, changes it
    pub writers: String,
    pub deleted: bool,
    pub at: u64,
    pub nonce: String,
    // the object asked about, and whether the namespace references it now
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub granted: bool,
    pub signature: String,
}
impl Gate {
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut g = self.clone();
        g.signature.clear();
        let mut b = b"commonty shared content gate v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&g).expect("gate serialization"));
        b
    }
    pub fn verify(&self, owner: &Key, names: &Key, query: &GateQuery, now: u64) -> Result<(), Failure> {
        if self.namespace != query.namespace || self.nonce != query.challenge || self.object != query.object
            || self.at.abs_diff(now) > orgs::AT_SLACK {
            return Err(Failure::Access("StaleContentGate".into()));
        }
        if let Some(r) = &self.reader { hex32(r).map_err(Failure::Malformed)?; }
        verify(names, &self.bytes(owner), &self.signature)
    }
    pub fn reader(&self) -> Option<Key> { self.reader.as_deref().and_then(|r| hex32(r).ok()) }
}

/// A device asks for a write ticket; the Worker checks its account, way and
/// rung, and answers with a ticket that names none of them.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TicketAsk {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub account: String,
    pub by: String,
    pub at: u64,
    pub delete: bool,
    // the one-off key the device signs its box requests with, and the box:
    // the ticket is good only from that key, at that box
    pub key: String,
    #[serde(rename = "box")]
    pub to: String,
    // random, chosen by the device: the ticket registers once
    pub nonce: String,
    pub signature: String,
}
impl TicketAsk {
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut r = self.clone();
        r.signature.clear();
        let mut b = b"commonty shared content ticket ask v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&r).expect("ticket serialization"));
        b
    }
}
/// The Worker's word that a current writer (or, with `delete`, an owner)
/// may store blobs in this namespace until `until`, under the key set epoch
/// named. Boxes take it in place of an account; it names no one.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    #[serde(flatten)]
    pub namespace: Namespace,
    pub keyset: String,
    pub epoch: u64,
    // the gate's `writers` when the ticket was made: it is good only while
    // they are the same
    pub writers: String,
    pub delete: bool,
    pub key: String,
    #[serde(rename = "box")]
    pub to: String,
    pub until: u64,
    pub nonce: String,
    pub signature: String,
}
impl Ticket {
    pub fn bytes(&self, owner: &Key) -> Vec<u8> {
        let mut t = self.clone();
        t.signature.clear();
        let mut b = b"commonty shared content ticket v1\0".to_vec();
        b.extend_from_slice(owner);
        b.extend(serde_json::to_vec(&t).expect("ticket serialization"));
        b
    }
    pub fn verify(&self, owner: &Key, names: &Key) -> Result<(), Failure> {
        self.namespace.parsed()?;
        hex32(&self.nonce).map_err(Failure::Malformed)?;
        hex32(&self.key).map_err(Failure::Malformed)?;
        hex32(&self.to).map_err(Failure::Malformed)?;
        verify(names, &self.bytes(owner), &self.signature)
    }
}
#[doc(hidden)]
pub fn bad() -> Failure { Failure::Malformed(Malformed::Json) }
#[doc(hidden)]
pub fn verify(by: &Key, bytes: &[u8], signature: &str) -> Result<(), Failure> {
    let mut sig = [0; 64];
    hex::decode_to_slice(signature, &mut sig).map_err(|_| Failure::BadSignature)?;
    VerifyingKey::from_bytes(by).map_err(|_| Failure::BadSignature)?
        .verify_strict(bytes, &Signature::from_bytes(&sig)).map_err(|_| Failure::BadSignature)
}

/// A receipt plus an exact immutable blob witness. The caller still checks
/// current operation policy (including purge/ban position) and binds this
/// namespace to the storage owner it is repairing. This is not new-write
/// authority and does not grant access to another namespace.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Admission { pub receipt: Receipt, pub proof: crate::blobs::Proof }
impl Admission {
    pub fn verify_blob(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.proof.verify(&self.receipt.request.version.blobs(), path, bytes)
    }
}
