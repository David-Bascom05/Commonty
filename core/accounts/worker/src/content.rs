//! Ordered shared-content receipts. Boxes hold opaque ciphertext; the names
//! Worker orders the small head after checking the live way and access record.
//! Head storage is lazy and bounded, independently of the number of files.
use crate::{held, orgs, service::{Failure, Reply, State, Writes}, wire::{hex32, Malformed}};
use commonty_accounts_core::{access::{self, Rung, Service, Where}, content::{self, Head, Operation}, log::Key, signin};
use commonty_accounts_core::policy::Purpose;
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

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
const MAX_REQUEST: usize = 8192;
/// Rows kept in the object's memory between requests, the least lately asked
/// for going first. A request's own rows are never thrown out while it is
/// being answered (`Store::handle`).
pub const CACHE: usize = 256;
// Reader and reference rows of things not saved yet, listed per account that
// wrote them: what one member may cause, and what runs out (`sweep`)
pub const UNSAVED: &str = "~cu:";
// when the next sweep is due, and the upload that said so: "<time> <version>"
pub const SWEPT: &str = "~cs";
/// The most rows of unsaved things one account holds. Saving a thing frees
/// its place.
pub const MOST_UNSAVED: usize = 32;
/// An unsaved row is not pushed out by its own account's next one before this.
pub const UNSAVED_HELD: u64 = 3600;
/// An unsaved row goes this long after it was made. A writer that still wants
/// it names it again when it next opens the thing.
pub const UNSAVED_FOR: u64 = 7 * 86_400;
pub const SWEEP_EVERY: u64 = 86_400;
/// A Worker that kept no lists wrote rows with no age, and a save in flight
/// may have just named one. So an upload's first sweep waits this long:
/// whatever it then finds in no list is at least that old.
pub const SWEEP_GRACE: u64 = 3600;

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
    fn bytes(&self, owner: &Key) -> Vec<u8> {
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
    let state = crate::service::check_log(*owner, admins, names)?;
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
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ReaderRecord {
    keyset: String,
    epoch: u64,
    generation: u64,
    reader: String,
    // the MLS group's ways at its naming, everyone who holds its key: once
    // any of them is no longer a member, the gate shows no reader and only a
    // later generation, whose group no longer holds that way, is named
    ways: Vec<String>,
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
fn bad() -> Failure { Failure::Malformed(Malformed::Json) }
// Whether the account whose personal space is `storage` may reference it
// from the thing now: a member of the names log, Write at the thing, and
// content writes allowed by account policy.
fn may_reference(st: &State, ch: &orgs::Held, service: Service, thing: &Key, storage: &Key, now: u64) -> bool {
    st.signin.accounts.iter().find(|a| &a.storage == storage).is_some_and(|a|
        commonty_accounts_core::log::is_member(&st.names, &a.account)
            && access::allows(&ch.access, &a.account, &Where::Thing(service, *thing), Rung::Write)
            && st.access(&a.account, Purpose::ContentWrite, now))
}
// "<storage>/<object>", both hex keys
fn parse_object(o: &str) -> Result<(Key, Key), Failure> {
    let (s, b) = o.split_once('/').ok_or_else(bad)?;
    Ok((hex32(s).map_err(Failure::Malformed)?, hex32(b).map_err(Failure::Malformed)?))
}
fn verify(by: &Key, bytes: &[u8], signature: &str) -> Result<(), Failure> {
    let mut sig = [0; 64];
    hex::decode_to_slice(signature, &mut sig).map_err(|_| Failure::BadSignature)?;
    VerifyingKey::from_bytes(by).map_err(|_| Failure::BadSignature)?
        .verify_strict(bytes, &Signature::from_bytes(&sig)).map_err(|_| Failure::BadSignature)
}
fn speaker(st: &State, holds: &[held::Held], account: &str, by: &str, at: u64, now: u64) -> Result<Key, Failure> {
    let account = hex32(account).map_err(Failure::Malformed)?;
    let by = hex32(by).map_err(Failure::Malformed)?;
    if at.abs_diff(now) > orgs::AT_SLACK { return Err(Failure::SignIn(signin::SignInRefused::Replayed)); }
    let i = signin::find(&st.signin, &account).ok_or(Failure::SignIn(signin::SignInRefused::NotSpeaker))?;
    if !commonty_accounts_core::log::is_member(&st.names, &account)
        || !signin::listed(&st.signin.accounts[i].ways, &by) {
        return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
    }
    held::permits(st, holds.iter(), &account, &by, signin::Power::Use)?;
    Ok(account)
}

#[derive(Clone, Debug)]
pub struct Store {
    /// Rows are read as requests ask for them and only CACHE are kept: the
    /// Cloudflare build. Natively everything is restored into memory, unless
    /// a test turns this on to run as the object does.
    pub lazy: bool,
    // None means an authoritative storage read found no head. Malformed
    // stored values remain errors, never absence (which would reset CAS).
    // Beside each, the clock at which it was last asked for or written.
    cold: BTreeMap<String, (u64, Option<String>)>,
    clock: u64,
    // (account) -> (hour, asks): tickets and reader namings, in memory only
    rate: BTreeMap<Key, (u64, u32)>,
    // the seconds a refusal of this request asks its asker to wait
    wait: Option<u64>,
    // when this object last looked whether a sweep is due
    looked: Option<u64>,
}
#[allow(clippy::derivable_impls)] // `lazy` is false only off Cloudflare
impl Default for Store {
    fn default() -> Store {
        Store { lazy: cfg!(target_arch = "wasm32"), cold: BTreeMap::new(), clock: 0, rate: BTreeMap::new(), wait: None, looked: None }
    }
}

/// The ways that are members of the thing's key set now: every listed way of
/// every account in the names log that reaches the thing with Read. This is
/// who MLS keeps in the group; account policy over time is not.
fn members(st: &State, ch: &orgs::Held, service: Service, thing: &Key) -> Vec<String> {
    let mut ways: Vec<String> = st.signin.accounts.iter()
        .filter(|a| commonty_accounts_core::log::is_member(&st.names, &a.account)
            && access::allows(&ch.access, &a.account, &Where::Thing(service, *thing), Rung::Read))
        .flat_map(|a| a.ways.iter().map(|w| hex::encode(w.key))).collect();
    ways.sort();
    ways.dedup();
    ways
}

/// The ways that hold `rung` at the namespace's thing now, under account
/// policy for `purpose`: every listed way of every such current account.
fn holders(st: &State, ch: &orgs::Held, service: Service, thing: &Key, rung: Rung, purpose: Purpose, now: u64) -> Vec<Key> {
    let mut ways: Vec<Key> = st.signin.accounts.iter()
        .filter(|a| commonty_accounts_core::log::is_member(&st.names, &a.account)
            && access::allows(&ch.access, &a.account, &Where::Thing(service, *thing), rung) && st.access(&a.account, purpose, now))
        .flat_map(|a| a.ways.iter().map(|w| w.key)).collect();
    ways.sort();
    ways.dedup();
    ways
}
// A keyed digest, so a box that knows every way in the fleet cannot test
// which ones are behind it.
fn writers_digest(book: &orgs::Book, writers: &[Key], deleters: &[Key]) -> Result<String, Failure> {
    let signer = book.attester.as_ref().ok_or_else(|| Failure::Access("NoNamesAttester".into()))?;
    let key = blake3::derive_key("commonty shared content holders v1", &signer.to_bytes());
    let mut h = blake3::Hasher::new_keyed(&key);
    h.update(&(writers.len() as u64).to_be_bytes());
    for w in writers { h.update(w); }
    for d in deleters { h.update(d); }
    Ok(h.finalize().to_hex().to_string())
}
impl Store {
    pub fn supply(&mut self, key: &str, value: Option<String>) {
        if [STORED, INDEX, READERS, REFS, UNSAVED].iter().any(|p| key.starts_with(p)) { self.remember(key.to_owned(), value); }
    }
    fn remember(&mut self, key: String, value: Option<String>) {
        self.clock += 1;
        self.cold.insert(key, (self.clock, value));
    }
    // back to CACHE rows, the least lately asked for first; only once a
    // request is answered, so it never loses a row it is still to use
    fn trim(&mut self) {
        let over = self.cold.len().saturating_sub(CACHE);
        if !self.lazy || over == 0 { return; }
        let mut used: Vec<u64> = self.cold.values().map(|(used, _)| *used).collect();
        let (_, last, _) = used.select_nth_unstable(over - 1);
        let last = *last;
        self.cold.retain(|_, (used, _)| *used > last);
    }
    fn value(&self, key: &str) -> Option<&String> {
        self.cold.get(key).and_then(|(_, v)| v.as_ref())
    }
    fn current(&self, key: &str) -> Result<Option<Receipt>, Failure> {
        self.value(key).map(|s| serde_json::from_str(s).map_err(|_| Failure::Access("CorruptContentHead".into()))).transpose()
    }
    fn count(&self, key: &str) -> Result<u64, Failure> {
        self.value(key).map_or(Ok(0), |s| serde_json::from_str(s).map_err(|_| bad()))
    }
    fn index_page(&self, key: &str) -> Result<Vec<String>, Failure> {
        self.value(key).map_or(Ok(Vec::new()), |s| serde_json::from_str(s).map_err(|_| bad()))
    }
    fn need(&mut self, keys: &[String]) -> Option<Reply> {
        if !self.lazy { return None; }
        if keys.len() > CACHE {
            return Some(Reply::error(500, "this request needs more stored rows than the service holds at once"));
        }
        let mut need = Vec::new();
        for key in keys {
            self.clock += 1;
            match self.cold.get_mut(key) {
                Some(row) => row.0 = self.clock,
                None => need.push(key.clone()),
            }
        }
        if need.is_empty() { return None; }
        let mut reply = Reply::json(serde_json::Value::Null);
        reply.need = need;
        Some(reply)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn handle(&mut self, owner: &Key, st: &State, holds: &[held::Held], book: &orgs::Book, mls: &crate::mls::Store, names: u64, rest: &str, body: &[u8], now: u64) -> Reply {
        let got = match rest {
            "gate" => self.gate(owner, st, book, body, now),
            "reader" => self.reader(owner, st, holds, book, mls, body, now),
            "ticket" => self.ticket(owner, st, holds, book, body, now),
            "refs" => self.refs(owner, st, holds, book, body, now),
            _ => self.handle_checked(owner, st, holds, book, names, rest, body, now),
        };
        let wait = self.wait.take();
        let reply = got.unwrap_or_else(|f| match wait {
            Some(wait) => Reply::wait(f.status(), &f.message(), wait),
            None => Reply::error(f.status(), &f.message()),
        });
        if reply.need.is_empty() { self.trim(); }
        reply
    }
    // tickets and reader namings an account may ask for: ASKS_AN_HOUR
    fn ask(&mut self, account: &Key, now: u64) -> Result<(), Failure> {
        let hour = now / 3600;
        if self.rate.len() > 65_536 { self.rate.retain(|_, (h, _)| *h == hour); }
        let e = self.rate.entry(*account).or_insert((hour, 0));
        if e.0 != hour { *e = (hour, 0); }
        if e.1 >= ASKS_AN_HOUR { self.wait = Some(3600 - now % 3600); return Err(Failure::Access("ContentAsksAnHour".into())); }
        e.1 += 1;
        Ok(())
    }
    // Writing `row` (a reader or reference row) of a thing with no head: the
    // account's list of such rows with it on. At MOST_UNSAVED, saved things
    // leave the list first; then the oldest, with its row, once it has been
    // held UNSAVED_HELD. Changes nothing: `write_unsaved` does, with the row.
    // The caller has asked for the list and the row's head.
    fn unsaved(&mut self, account: &Key, row: &str, now: u64) -> Result<Unsaving, Box<Reply>> {
        let key = unsaved_key(account);
        if self.value(&head_of(row)).is_some() { return Ok(Unsaving::default()); }
        // a list that does not read starts again: the sweep takes its rows
        let mut list: Vec<Unsaved> = self.value(&key).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        if list.iter().any(|u| u.row == row) { return Ok(Unsaving::default()); }
        let mut out = None;
        if list.len() >= MOST_UNSAVED {
            let heads: Vec<String> = list.iter().map(|u| head_of(&u.row)).collect();
            // the list stays asked for too
            if let Some(reply) = self.need(&heads) { return Err(Box::new(reply)); }
            list.retain(|u| self.value(&head_of(&u.row)).is_none());
            if list.len() >= MOST_UNSAVED {
                let oldest = (0..list.len()).min_by_key(|i| list[*i].at).unwrap_or(0);
                let until = list[oldest].at.saturating_add(UNSAVED_HELD);
                if now < until {
                    return Err(Box::new(Reply::wait(429, "too many shared items opened and never saved; try again later", until - now)));
                }
                out = Some(list.remove(oldest).row);
            }
        }
        list.push(Unsaved { row: row.to_owned(), at: now });
        Ok(Unsaving { list: serde_json::to_string(&list).ok().map(|v| (key, v)), out })
    }
    fn write_unsaved(&mut self, unsaving: Unsaving, writes: &mut Writes) {
        if let Some((key, value)) = unsaving.list {
            writes.put.insert(key.clone(), value.clone());
            self.remember(key, Some(value));
        }
        if let Some(row) = unsaving.out {
            writes.delete.push(row.clone());
            self.remember(row, None);
        }
    }
    /// Whether the object should look when it last swept: at most once an
    /// hour of its life.
    pub fn look(&mut self, now: u64) -> bool {
        if self.looked.is_some_and(|at| now < at.saturating_add(3600)) { return false; }
        self.looked = Some(now);
        true
    }
    /// A sweep's writes are stored: what memory holds of those rows is old.
    pub fn swept(&mut self, writes: &Writes) {
        for key in &writes.delete {
            if self.lazy { self.cold.remove(key); } else { self.remember(key.clone(), None); }
        }
        for (key, value) in &writes.put {
            if self.lazy { self.cold.remove(key); } else { self.supply(key, Some(value.clone())); }
        }
    }
    fn writers_now(st: &State, book: &orgs::Book, ch: &orgs::Held, service: Service, thing: &Key, now: u64) -> Result<String, Failure> {
        let writers = holders(st, ch, service, thing, Rung::Write, Purpose::ContentWrite, now);
        let deleters = holders(st, ch, service, thing, Rung::Owner, Purpose::ManageContent, now);
        writers_digest(book, &writers, &deleters)
    }
    fn reader_record(&self, key: &str) -> Result<Option<ReaderRecord>, Failure> {
        self.value(key).map(|s| serde_json::from_str(s).map_err(|_| Failure::Access("CorruptContentReader".into()))).transpose()
    }
    // A box's question. Unauthenticated: thing IDs are random and the answer
    // holds only public keys and positions.
    fn gate(&mut self, owner: &Key, st: &State, book: &orgs::Book, body: &[u8], now: u64) -> Result<Reply, Failure> {
        if body.len() > MAX_REQUEST { return Err(bad()); }
        let q: GateQuery = serde_json::from_slice(body).map_err(|_| bad())?;
        hex32(&q.challenge).map_err(Failure::Malformed)?;
        let (record, service, thing) = q.namespace.parsed()?;
        let ch = book.chains.get(&record).filter(|c| !c.quarantined).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        let (head, readers) = (q.namespace.storage_key()?, q.namespace.reader_key()?);
        let asked = q.object.as_deref().map(parse_object).transpose()?;
        let refs = asked.map(|(storage, _)| q.namespace.refs_key(&storage)).transpose()?;
        let mut keys = vec![head.clone(), readers.clone()];
        keys.extend(refs.clone());
        if let Some(reply) = self.need(&keys) { return Ok(reply); }
        // core content::granted: exactly the objects the references name now,
        // and only while the space's account could name them now: a member
        // with Write at the album and content writes allowed. One that lost
        // Write or left has its references dropped here; should it be given
        // Write again first, they grant only what it could post again at once.
        let mut dropped = None;
        let granted = match (asked, &refs) {
            (Some((storage, object)), Some(key)) => {
                let held: Vec<Key> = self.index_page(key)?.iter().filter_map(|o| hex32(o).ok()).collect();
                if may_reference(st, ch, service, &thing, &storage, now) {
                    commonty_accounts_core::content::granted(&held, &object)
                } else {
                    if !held.is_empty() { dropped = Some(key.clone()); }
                    false
                }
            }
            _ => false,
        };
        let set = access::keyset_of(&ch.access, service, &thing);
        let keyset = hex::encode(crate::mls::place_bytes(&set.at));
        let now_members = members(st, ch, service, &thing);
        let current = self.reader_record(&readers)?
            .filter(|r| r.keyset == keyset && r.epoch == set.epoch && r.ways.iter().all(|w| now_members.contains(w)));
        let writers = Self::writers_now(st, book, ch, service, &thing, now)?;
        let deleted = self.current(&head)?.is_some_and(|r| r.request.version.deleted);
        let signer = book.attester.as_ref().ok_or_else(|| Failure::Access("NoNamesAttester".into()))?;
        let mut gate = Gate { namespace: q.namespace, reader: current.as_ref().map(|r| r.reader.clone()),
            generation: current.map_or(0, |r| r.generation), keyset, epoch: set.epoch, writers, deleted, at: now, nonce: q.challenge,
            object: q.object, granted, signature: String::new() };
        gate.signature = hex::encode(signer.sign(&gate.bytes(owner)).to_bytes());
        let mut reply = Reply::json(json!(gate));
        if let Some(key) = dropped {
            reply.writes.delete.push(key.clone());
            self.remember(key, None);
        }
        Ok(reply)
    }
    // A current writer names the reader key made from the current content
    // key, proving it holds its private half, with its MLS group's ways (who
    // holds that key): at the current epoch, never an earlier generation and
    // never past the key set's MLS log, and only while every one of those
    // ways is a member now. Readers name nothing: one
    // could otherwise park a key only it holds. The Worker cannot check the
    // key was derived from the content key; a writer, who can already spoil
    // content, could spoil reads too, and nobody else can.
    #[allow(clippy::too_many_arguments)]
    fn reader(&mut self, owner: &Key, st: &State, holds: &[held::Held], book: &orgs::Book, mls: &crate::mls::Store, body: &[u8], now: u64) -> Result<Reply, Failure> {
        if body.len() > MAX_REQUEST { return Err(bad()); }
        let r: ReaderPost = serde_json::from_slice(body).map_err(|_| bad())?;
        verify(&hex32(&r.by).map_err(Failure::Malformed)?, &r.bytes(owner), &r.signature)?;
        let reader = hex32(&r.reader).map_err(Failure::Malformed)?;
        verify(&reader, &r.proof_bytes(owner), &r.proof)?;
        let account = speaker(st, holds, &r.account, &r.by, r.at, now)?;
        if !st.access(&account, Purpose::ContentWrite, now) { return Err(Failure::Access("ContentPolicy".into())); }
        let (record, service, thing) = r.namespace.parsed()?;
        let ch = book.chains.get(&record).filter(|c| !c.quarantined).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        let scope = Where::Thing(service, thing);
        if !access::allows(&ch.access, &account, &scope, Rung::Write) { return Err(Failure::Access("ContentPermission".into())); }
        let set = access::keyset_of(&ch.access, service, &thing);
        let keyset = hex::encode(crate::mls::place_bytes(&set.at));
        if r.keyset != keyset || r.epoch != set.epoch { return Err(Failure::Access("ContentKeyset".into())); }
        if r.generation > mls.log_end(&crate::mls::group_id(&record, &set.at)) { return Err(Failure::Access("ContentKeyset".into())); }
        let key = r.namespace.reader_key()?;
        if let Some(reply) = self.need(&[key.clone(), unsaved_key(&account), head_of(&key)]) { return Ok(reply); }
        // Everyone holding this generation's key must be a member now: a way
        // removed since still holds it, so only a later generation, started
        // by the commit that removed it, is named.
        let now_members = members(st, ch, service, &thing);
        let mut ways = r.members.clone();
        ways.sort();
        ways.dedup();
        if ways.len() != r.members.len() || ways.iter().any(|w| hex32(w).is_err()) { return Err(bad()); }
        if !ways.contains(&r.by) { return Err(Failure::Access("ContentReaderMembers".into())); }
        if !ways.iter().all(|w| now_members.contains(w)) { return Err(Failure::Access("ContentReaderLostMember".into())); }
        let next = ReaderRecord { keyset, epoch: set.epoch, generation: r.generation, reader: r.reader.clone(), ways };
        match self.reader_record(&key)?.filter(|old| old.keyset == next.keyset && old.epoch == next.epoch) {
            Some(old) if old == next => return Ok(Reply::json(json!({"ok": true}))),
            Some(old) if next.generation < old.generation => return Err(Failure::Access("ContentReaderHeld".into())),
            // the held one's group had a way that is gone: it was the key that
            // way holds, and this one, at its generation, is too
            Some(old) if next.generation == old.generation && !old.ways.iter().all(|w| now_members.contains(w)) =>
                return Err(Failure::Access("ContentReaderHeld".into())),
            _ => {}
        }
        let unsaving = match self.unsaved(&account, &key, now) { Ok(u) => u, Err(reply) => return Ok(*reply) };
        self.ask(&account, now)?;
        let value = serde_json::to_string(&next).map_err(|_| bad())?;
        let mut reply = Reply::json(json!({"ok": true}));
        reply.writes.put.insert(key.clone(), value.clone());
        self.remember(key, Some(value));
        self.write_unsaved(unsaving, &mut reply.writes);
        Ok(reply)
    }
    // A writer's references into its own personal space: Write at the
    // namespace now, and the objects are the writer's own (its storage name
    // is the space they are granted in; nobody can name another's).
    #[allow(clippy::too_many_arguments)]
    fn refs(&mut self, owner: &Key, st: &State, holds: &[held::Held], book: &orgs::Book, body: &[u8], now: u64) -> Result<Reply, Failure> {
        if body.len() > MOST_REFS * 70 + MAX_REQUEST { return Err(bad()); }
        let r: RefsPost = serde_json::from_slice(body).map_err(|_| bad())?;
        verify(&hex32(&r.by).map_err(Failure::Malformed)?, &r.bytes(owner), &r.signature)?;
        let account = speaker(st, holds, &r.account, &r.by, r.at, now)?;
        let (record, service, thing) = r.namespace.parsed()?;
        let ch = book.chains.get(&record).filter(|c| !c.quarantined).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        let storage = st.signin.accounts.iter().find(|a| a.account == account).map(|a| a.storage).ok_or_else(bad)?;
        if r.objects.len() > MOST_REFS || r.objects.iter().any(|o| hex32(o).is_err()) { return Err(bad()); }
        let mut objects = r.objects.clone();
        objects.sort();
        objects.dedup();
        let key = r.namespace.refs_key(&storage)?;
        if let Some(reply) = self.need(&[key.clone(), unsaved_key(&account), head_of(&key)]) { return Ok(reply); }
        // adding needs Write now; taking references back (a smaller set, or
        // none) is the space's own account's at any time
        let held = self.index_page(&key)?;
        let shrinks = objects.iter().all(|o| held.contains(o));
        if !shrinks {
            if !st.access(&account, Purpose::ContentWrite, now) { return Err(Failure::Access("ContentPolicy".into())); }
            if !access::allows(&ch.access, &account, &Where::Thing(service, thing), Rung::Write) { return Err(Failure::Access("ContentPermission".into())); }
        }
        let unsaving = if objects.is_empty() {
            Unsaving::default()
        } else {
            match self.unsaved(&account, &key, now) { Ok(u) => u, Err(reply) => return Ok(*reply) }
        };
        self.ask(&account, now)?;
        let mut reply = Reply::json(json!({"ok": true, "storage": hex::encode(storage)}));
        if objects.is_empty() {
            // no references is no row
            reply.writes.delete.push(key.clone());
            self.remember(key, None);
        } else {
            let value = serde_json::to_string(&objects).map_err(|_| bad())?;
            reply.writes.put.insert(key.clone(), value.clone());
            self.remember(key, Some(value));
        }
        self.write_unsaved(unsaving, &mut reply.writes);
        Ok(reply)
    }
    // A write ticket: the rung is checked here, against the newest access
    // record and account policy; the ticket a box sees names nobody.
    #[allow(clippy::too_many_arguments)]
    fn ticket(&mut self, owner: &Key, st: &State, holds: &[held::Held], book: &orgs::Book, body: &[u8], now: u64) -> Result<Reply, Failure> {
        if body.len() > MAX_REQUEST { return Err(bad()); }
        let r: TicketAsk = serde_json::from_slice(body).map_err(|_| bad())?;
        hex32(&r.nonce).map_err(Failure::Malformed)?;
        hex32(&r.key).map_err(Failure::Malformed)?;
        hex32(&r.to).map_err(Failure::Malformed)?;
        verify(&hex32(&r.by).map_err(Failure::Malformed)?, &r.bytes(owner), &r.signature)?;
        let account = speaker(st, holds, &r.account, &r.by, r.at, now)?;
        let (rung, purpose) = if r.delete { (Rung::Owner, Purpose::ManageContent) } else { (Rung::Write, Purpose::ContentWrite) };
        if !st.access(&account, purpose, now) { return Err(Failure::Access("ContentPolicy".into())); }
        let (record, service, thing) = r.namespace.parsed()?;
        let ch = book.chains.get(&record).filter(|c| !c.quarantined).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        if !access::allows(&ch.access, &account, &Where::Thing(service, thing), rung) { return Err(Failure::Access("ContentPermission".into())); }
        let head = r.namespace.storage_key()?;
        if let Some(reply) = self.need(std::slice::from_ref(&head)) { return Ok(reply); }
        if self.current(&head)?.is_some_and(|h| h.request.version.deleted) { return Err(Failure::Access("ContentDeleted".into())); }
        self.ask(&account, now)?;
        let writers = Self::writers_now(st, book, ch, service, &thing, now)?;
        let set = access::keyset_of(&ch.access, service, &thing);
        let signer = book.attester.as_ref().ok_or_else(|| Failure::Access("NoNamesAttester".into()))?;
        let mut ticket = Ticket { namespace: r.namespace, keyset: hex::encode(crate::mls::place_bytes(&set.at)), epoch: set.epoch, writers,
            delete: r.delete, key: r.key, to: r.to, until: now.saturating_add(TICKET_FOR), nonce: r.nonce, signature: String::new() };
        ticket.signature = hex::encode(signer.sign(&ticket.bytes(owner)).to_bytes());
        Ok(Reply::json(json!(ticket)))
    }
    #[allow(clippy::too_many_arguments)]
    fn handle_checked(&mut self, owner: &Key, st: &State, holds: &[held::Held], book: &orgs::Book, names: u64, rest: &str, body: &[u8], now: u64) -> Result<Reply, Failure> {
        if body.len() > MAX_REQUEST { return Err(bad()); }
        if rest == "list" {
            let query: List = serde_json::from_slice(body).map_err(|_| bad())?;
            let r = &query.read;
            let (record, service, _) = r.namespace.parsed()?;
            hex32(&r.nonce).map_err(Failure::Malformed)?;
            verify(&hex32(&r.by).map_err(Failure::Malformed)?, &r.bytes(owner), &r.signature)?;
            let account = speaker(st, holds, &r.account, &r.by, r.at, now)?;
            let ch = book.chains.get(&record).filter(|c| !c.quarantined).ok_or_else(|| Failure::Access("NotHolder".into()))?;
            if !st.access(&account, Purpose::ReadExisting, now) || !access::allows(&ch.access, &account, &Where::Service(service), Rung::Read) {
                return Err(Failure::Access("NotHolder".into()));
            }
            let index = index_key(&r.namespace);
            let page = format!("{index}:{:020}", query.page);
            if let Some(reply) = self.need(&[index.clone(), page.clone()]) { return Ok(reply); }
            let count = self.count(&index)?;
            let start = query.page.checked_mul(INDEX_PAGE).ok_or_else(bad)?;
            let things = self.index_page(&page)?;
            if things.len() as u64 != count.saturating_sub(start).min(INDEX_PAGE) { return Err(Failure::Access("CorruptContentIndex".into())); }
            let mut listing = Listing { things, page: query.page, more: count.saturating_sub(start) > INDEX_PAGE,
                names, access: ch.len, nonce: r.nonce.clone(), at: now, signature: String::new() };
            let signer = book.attester.as_ref().ok_or_else(|| Failure::Access("NoNamesAttester".into()))?;
            listing.signature = hex::encode(signer.sign(&listing.bytes(owner, &query)).to_bytes());
            return Ok(Reply::json(json!(listing)));
        }
        let signer = book.attester.as_ref().ok_or_else(|| Failure::Access("NoNamesAttester".into()))?;
        let (namespace, account) = match rest {
            "read" => {
                let r: Read = serde_json::from_slice(body).map_err(|_| bad())?;
                hex32(&r.nonce).map_err(Failure::Malformed)?;
                verify(&hex32(&r.by).map_err(Failure::Malformed)?, &r.bytes(owner), &r.signature)?;
                let account = speaker(st, holds, &r.account, &r.by, r.at, now)?;
                if !st.access(&account, Purpose::ReadExisting, now) { return Err(Failure::Access("ContentPolicy".into())); }
                (r.namespace, account)
            }
            "commit" => {
                let r: Request = serde_json::from_slice(body).map_err(|_| bad())?;
                verify(&hex32(&r.by).map_err(Failure::Malformed)?, &r.bytes(owner), &r.signature)?;
                let account = speaker(st, holds, &r.account, &r.by, r.at, now)?;
                let purpose = match r.operation()? {
                    Operation::Edit => Purpose::ContentWrite,
                    Operation::Reseal => Purpose::ContentWrite,
                    Operation::Delete => Purpose::ManageContent,
                };
                if !st.access(&account, purpose, now) { return Err(Failure::Access("ContentPolicy".into())); }
                (r.namespace, account)
            }
            _ => return Ok(Reply::error(404, "not found")),
        };
        let (record, service, thing) = namespace.parsed()?;
        let ch = book.chains.get(&record).filter(|c| !c.quarantined).ok_or_else(|| Failure::Access("NotHolder".into()))?;
        if !access::allows(&ch.access, &account, &Where::Thing(service, thing), Rung::Read) {
            return Err(Failure::Access("NotHolder".into()));
        }
        let key = namespace.storage_key()?;
        let index = index_key(&namespace);
        if let Some(reply) = self.need(&[key.clone(), index.clone()]) { return Ok(reply); }
        let before = self.current(&key)?;
        if rest == "read" {
            let r: Read = serde_json::from_slice(body).map_err(|_| bad())?;
            let mut view = View { names, access: ch.len, receipt: before, at: now, nonce: r.nonce.clone(), signature: String::new() };
            view.signature = hex::encode(signer.sign(&view.bytes(owner, &r)).to_bytes());
            return Ok(Reply::json(json!(view)));
        }
        let r: Request = serde_json::from_slice(body).map_err(|_| bad())?;
        let head = r.version.parsed()?;
        if head.names != names || head.access != ch.len {
            return Err(Failure::Access("StaleContentPolicy".into()));
        }
        let previous = hex32(&r.previous).map_err(Failure::Malformed)?;
        let old = before.as_ref().map(|r| r.request.version.parsed()).transpose()?;
        content::advance(&ch.access, &account, service, &thing, old, &previous, &head, r.operation()?)
            .map_err(|e| Failure::Access(format!("Content{e:?}")))?;
        let index_write = if before.is_none() {
            let count = self.count(&index)?;
            let next = count.checked_add(1).ok_or_else(bad)?;
            let page = format!("{index}:{:020}", count / INDEX_PAGE);
            if let Some(reply) = self.need(std::slice::from_ref(&page)) { return Ok(reply); }
            let mut things = self.index_page(&page)?;
            if things.len() as u64 != count % INDEX_PAGE { return Err(Failure::Access("CorruptContentIndex".into())); }
            things.push(namespace.thing.clone());
            Some((index, next.to_string(), page, serde_json::to_string(&things).map_err(|_| bad())?))
        } else { None };
        let settings = if head.protected == [0; 32] {
            None
        } else if old.is_some_and(|old| old.protected == head.protected) {
            before.as_ref().and_then(|r| r.settings.clone())
        } else {
            let mut settings = SettingsReceipt { request: r.clone(), signature: String::new() };
            settings.signature = hex::encode(signer.sign(&settings.bytes(owner)).to_bytes());
            Some(settings)
        };
        let mut receipt = Receipt { request: r, settings, signature: String::new() };
        receipt.signature = hex::encode(signer.sign(&receipt.bytes(owner)).to_bytes());
        let value = serde_json::to_string(&receipt).map_err(|_| bad())?;
        let mut reply = Reply::json(json!(receipt));
        reply.writes.put.insert(key.clone(), value.clone());
        self.remember(key, Some(value));
        if let Some((index, count, page, things)) = index_write {
            reply.writes.put.insert(index.clone(), count.clone());
            reply.writes.put.insert(page.clone(), things.clone());
            self.remember(index, Some(count));
            self.remember(page, Some(things));
        }
        Ok(reply)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Unsaved {
    row: String,
    at: u64,
}
#[derive(Default)]
struct Unsaving {
    list: Option<(String, String)>,
    out: Option<String>,
}
fn unsaved_key(account: &Key) -> String { format!("{UNSAVED}{}", hex::encode(account)) }
// the head of the thing a reader or reference row is about
fn head_of(row: &str) -> String {
    let rest = row.strip_prefix(READERS).or_else(|| row.strip_prefix(REFS)).unwrap_or(row);
    // record:service:thing, and a reference row's space after them
    format!("{STORED}{}", rest.split(':').take(3).collect::<Vec<_>>().join(":"))
}

/// What the object does about sweeping, from what SWEPT holds.
#[derive(Debug, PartialEq, Eq)]
pub enum Due {
    No,
    /// Store this in SWEPT: a new upload's first sweep comes later.
    Later(String),
    Now,
}

pub fn sweep_due(stored: Option<&str>, version: &str, now: u64) -> Due {
    match stored.and_then(|s| s.split_once(' ')).and_then(|(at, v)| Some((at.parse::<u64>().ok()?, v))) {
        Some((at, v)) if v == version => if now >= at { Due::Now } else { Due::No },
        _ => Due::Later(format!("{} {version}", now.saturating_add(SWEEP_GRACE))),
    }
}

/// What a sweep did, in counts alone: for the object's log.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sweep {
    pub saved: usize,
    pub readers_removed: usize,
    pub refs_removed: usize,
    pub unsaved_kept: usize,
}

/// Removes every reader and reference row of a thing with no head, unless an
/// account's list made it within UNSAVED_FOR, and trims the lists to match.
/// `rows` holds every stored key under STORED, READERS, REFS and UNSAVED,
/// with the values of the last (the others' are not looked at). A saved
/// thing's rows are never touched.
pub fn sweep(rows: &BTreeMap<String, String>, version: &str, now: u64) -> (Writes, Sweep) {
    let under = |prefix: &'static str| rows.range(prefix.to_string()..).take_while(move |(k, _)| k.starts_with(prefix));
    let saved = |row: &str| rows.contains_key(&head_of(row));
    let mut writes = Writes::default();
    let mut done = Sweep { saved: under(STORED).count(), ..Sweep::default() };
    let mut young = BTreeSet::new();
    for (key, value) in under(UNSAVED) {
        let list: Vec<Unsaved> = serde_json::from_str(value).unwrap_or_default();
        let kept: Vec<&Unsaved> = list.iter()
            .filter(|u| now < u.at.saturating_add(UNSAVED_FOR) && !saved(&u.row) && rows.contains_key(&u.row))
            .collect();
        young.extend(kept.iter().map(|u| u.row.clone()));
        if kept.is_empty() {
            writes.delete.push(key.clone());
        } else if kept.len() != list.len() {
            if let Ok(value) = serde_json::to_string(&kept) { writes.put.insert(key.clone(), value); }
        }
    }
    done.unsaved_kept = young.len();
    for (prefix, removed) in [(READERS, &mut done.readers_removed), (REFS, &mut done.refs_removed)] {
        for (key, _) in under(prefix) {
            if !saved(key) && !young.contains(key) {
                writes.delete.push(key.clone());
                *removed += 1;
            }
        }
    }
    writes.put.insert(SWEPT.into(), format!("{} {version}", now.saturating_add(SWEEP_EVERY)));
    (writes, done)
}

fn index_key(namespace: &Namespace) -> String { format!("{INDEX}{}:{}", namespace.record, namespace.service) }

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

#[cfg(test)]
mod kept {
    use super::*;

    // a signed request is taken only near the Worker's time, either way
    #[test]
    fn a_speaker_is_heard_only_within_the_clock_window() {
        use commonty_accounts_core::{log, signin, username::Name};
        let me = [7; 32];
        let mut st = State::new([9; 32]);
        st.names.accounts.push(log::Account { key: me, kind: log::Kind::Person, name: Name::new(b"mine").unwrap(),
            old: vec![], admin: false, renamed_at: 0, seen: 0 });
        st.signin.accounts.push(signin::Ways { account: me, root: me, storage: me,
            ways: vec![signin::Way { key: me, kind: signin::DEVICE }], removed: vec![], last: 0, vouched: vec![me], pending: vec![],
            vouched_adds: 1, other_adds: 0, rotations: 0, asked_at: 0, endorsed: vec![me], contested: vec![], asks: vec![], root_ask: None });
        let heard = |at: u64| speaker(&st, &[], &hex::encode(me), &hex::encode(me), at, 1000).is_ok();
        let slack = orgs::AT_SLACK;
        assert!(heard(1000 - slack) && heard(1000 + slack));
        assert!(!heard(999 - slack) && !heard(1001 + slack));
    }

    // each request has a size it is read up to, before anything else
    #[test]
    fn a_request_over_its_size_is_not_read() {
        let (zero, long) = ("0".repeat(64), "0".repeat(128));
        let space = |body: serde_json::Value| {
            let mut v = body;
            for (k, x) in [("record", &zero), ("thing", &zero)] { v[k] = x.clone().into(); }
            v["service"] = "files".into();
            v.to_string()
        };
        let signed = serde_json::json!({ "account": zero, "by": zero, "at": 0, "signature": long });
        let with = |more: serde_json::Value| {
            let mut v = signed.clone();
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            space(v)
        };
        let gate = space(serde_json::json!({ "challenge": zero }));
        let reader = with(serde_json::json!({ "keyset": zero, "epoch": 0, "generation": 0, "reader": zero, "members": [], "proof": long }));
        let refs = with(serde_json::json!({ "objects": [] }));
        let ticket = with(serde_json::json!({ "nonce": zero, "key": zero, "box": zero, "delete": false }));
        let (owner, st, book, mls) = ([9; 32], State::new([9; 32]), orgs::Book::default(), crate::mls::Store::default());
        let read = |name: &str, body: &str, len: usize| {
            let body = format!("{body}{}", " ".repeat(len - body.len()));
            let mut s = Store::default();
            let b = body.as_bytes();
            let r = match name {
                "gate" => s.gate(&owner, &st, &book, b, 0),
                "reader" => s.reader(&owner, &st, &[], &book, &mls, b, 0),
                "refs" => s.refs(&owner, &st, &[], &book, b, 0),
                _ => s.ticket(&owner, &st, &[], &book, b, 0),
            };
            !matches!(r, Err(Failure::Malformed(Malformed::Json)))
        };
        for (name, body, most) in [("gate", &gate, MAX_REQUEST), ("reader", &reader, MAX_REQUEST),
            ("refs", &refs, MOST_REFS * 70 + MAX_REQUEST), ("ticket", &ticket, MAX_REQUEST)] {
            assert!(read(name, body, most), "{name}");
            assert!(!read(name, body, most + 1) && !read(name, body, most + 2), "{name}");
        }
    }

    #[test]
    fn every_service_has_its_namespace() {
        let named = |service: &str| Namespace { record: "0".repeat(64), service: service.into(), thing: "1".repeat(64) }.parsed().map(|p| p.1);
        for (name, service) in [("files", Service::Files), ("git", Service::Git), ("photos", Service::Photos), ("movies", Service::Movies)] {
            assert!(named(name).is_ok_and(|s| s == service), "{name}");
        }
        assert!(named("mail").is_err());
    }

    #[test]
    fn a_sweep_is_asked_for_once_an_hour_and_memory_follows_it() {
        let mut s = Store::default();
        assert!(s.look(10) && !s.look(10 + 3599));
        assert!(s.look(10 + 3600));
        let (old, new) = (format!("{READERS}old"), format!("{READERS}new"));
        s.supply(&old, Some("1".into()));
        let mut w = Writes::default();
        w.delete.push(old.clone());
        w.put.insert(new.clone(), "2".into());
        s.swept(&w);
        assert_eq!((s.value(&old).cloned(), s.value(&new).cloned()), (None, Some("2".into())));
    }

    #[test]
    fn a_request_asks_for_no_more_rows_than_are_held() {
        let mut s = Store { lazy: true, ..Store::default() };
        let keys = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(s.need(&keys(CACHE)).map(|r| r.need.len()), Some(CACHE));
        assert_eq!(s.need(&keys(CACHE + 1)).map(|r| r.status), Some(500));
    }

    // the oldest thing opened and never saved makes room once it was held long enough
    #[test]
    fn a_full_list_of_unsaved_things_lets_its_oldest_go_when_its_time_is_up() {
        let mut s = Store::default();
        let account = [1; 32];
        let list: Vec<Unsaved> = (0..MOST_UNSAVED).map(|i| Unsaved { row: format!("{READERS}{i}"), at: 10 + i as u64 }).collect();
        s.supply(&unsaved_key(&account), Some(serde_json::to_string(&list).unwrap()));
        let row = format!("{READERS}new");
        assert!(s.unsaved(&account, &row, 10 + UNSAVED_HELD - 1).is_err());
        let out = s.unsaved(&account, &row, 10 + UNSAVED_HELD).ok().and_then(|u| u.out);
        assert_eq!(out, Some(format!("{READERS}0")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(n: usize) -> Vec<String> { (0..n).map(|i| format!("{STORED}{i:05}")).collect() }

    #[test]
    fn a_requests_rows_stay_and_the_least_lately_asked_go() {
        let mut store = Store { lazy: true, ..Store::default() };
        let rows = keys(CACHE + 2);
        for key in &rows[..CACHE] { store.supply(key, None); }
        // the first by name, asked for again, is now the newest
        assert!(store.need(&rows[..1]).is_none());
        for key in &rows[CACHE..] { store.supply(key, None); }
        assert!(store.need(&[rows[0].clone(), rows[CACHE + 1].clone()]).is_none(), "nothing is lost before the request is answered");
        store.trim();
        assert_eq!(store.cold.len(), CACHE);
        assert!(store.cold.contains_key(&rows[0]) && !store.cold.contains_key(&rows[1]) && !store.cold.contains_key(&rows[2]));
    }

    #[test]
    fn more_rows_than_fit_is_said_so_never_busy() {
        let mut store = Store { lazy: true, ..Store::default() };
        let reply = store.need(&keys(CACHE + 1)).unwrap();
        assert!(reply.need.is_empty() && reply.status == 500, "{}", reply.body);
        for reply in [reply, Reply::asked_too_much()] {
            assert!(reply.body.contains("more stored rows") && !reply.body.contains("busy"), "{}", reply.body);
        }
    }

    #[test]
    fn the_asks_an_hour_refusal_says_how_long() {
        let mut store = Store::default();
        for _ in 0..ASKS_AN_HOUR { store.ask(&[1; 32], 7200).unwrap(); }
        assert!(store.ask(&[1; 32], 7260).is_err());
        assert_eq!(store.wait, Some(3540));
    }
}

// Every message about shared content that is signed: what a signature covers,
// and what each reader of one refuses (docs/design/shared-content.md).
#[cfg(test)]
mod signed {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    const OWNER: Key = [1; 32];

    fn key(i: u8) -> SigningKey { SigningKey::from_bytes(&[i; 32]) }
    fn public(i: u8) -> Key { key(i).verifying_key().to_bytes() }
    fn sign(i: u8, bytes: &[u8]) -> String { hex::encode(key(i).sign(bytes).to_bytes()) }
    fn h(b: u8) -> String { hex::encode([b; 32]) }

    // every way one field of `v` can be another value; a top-level
    // "signature" is what the others are checked against, and stays
    fn others(v: &Value, top: bool) -> Vec<(String, Value)> {
        match v {
            Value::Bool(b) => vec![(String::new(), Value::Bool(!b))],
            Value::Number(n) => vec![(String::new(), Value::from(n.as_u64().unwrap() + 1))],
            Value::String(s) => {
                let first = if s.starts_with('0') { "1" } else { "0" };
                vec![(String::new(), Value::String(format!("{first}{}", s.get(1..).unwrap_or(""))))]
            }
            Value::Array(a) => {
                let mut all = vec![("[+]".into(), Value::Array(a.iter().cloned().chain(a.first().cloned()).collect()))];
                for (i, x) in a.iter().enumerate() {
                    for (at, y) in others(x, false) {
                        let mut a = a.clone();
                        a[i] = y;
                        all.push((format!("[{i}]{at}"), Value::Array(a)));
                    }
                }
                all
            }
            Value::Object(o) => {
                let mut all = Vec::new();
                for (k, x) in o.iter().filter(|(k, _)| !(top && *k == "signature")) {
                    for (at, y) in others(x, false) {
                        let mut o = o.clone();
                        o.insert(k.clone(), y);
                        all.push((format!(".{k}{at}"), Value::Object(o)));
                    }
                }
                all
            }
            Value::Null => Vec::new(),
        }
    }

    fn changed<T: Serialize + DeserializeOwned>(x: &T) -> Vec<(String, T)> {
        let v = serde_json::to_value(x).unwrap();
        let all: Vec<_> = others(&v, true).into_iter()
            .filter_map(|(at, v)| Some((at, serde_json::from_value(v).ok()?))).collect();
        assert!(!all.is_empty());
        all
    }

    fn covers<T: Serialize + DeserializeOwned>(x: &T, bytes: impl Fn(&T, &Key) -> Vec<u8>) {
        let signed = bytes(x, &OWNER);
        assert_ne!(bytes(x, &[2; 32]), signed, "the fleet is not covered");
        for (at, y) in changed(x) {
            assert_ne!(bytes(&y, &OWNER), signed, "{at} is not covered");
        }
    }

    fn namespace() -> Namespace { Namespace { record: h(3), service: "files".into(), thing: h(4) } }

    fn request(protected: u8) -> Request {
        let mut r = Request { namespace: namespace(), account: h(5), by: hex::encode(public(6)), at: 1000, previous: h(0),
            operation: "edit".into(), signature: String::new(),
            version: Version { sequence: 1, ciphertext: h(7), blob_root: h(8), blob_bytes: 1, blob_count: 1, logical: h(9),
                protected: h(protected), keyset: "00".into(), epoch: 1, generation: 0, names: 2, access: 3, deleted: false } };
        r.signature = sign(6, &r.bytes(&OWNER));
        r
    }

    fn settings(of: Request) -> SettingsReceipt {
        let mut s = SettingsReceipt { request: of, signature: String::new() };
        s.signature = sign(20, &s.bytes(&OWNER));
        s
    }

    fn receipt(request: Request, settings: Option<SettingsReceipt>) -> Receipt {
        let mut r = Receipt { request, settings, signature: String::new() };
        r.signature = sign(20, &r.bytes(&OWNER));
        r
    }

    fn read() -> Read {
        Read { namespace: namespace(), account: h(5), by: h(6), at: 1000, nonce: h(10), signature: h(11) }
    }

    #[test]
    fn a_signature_covers_every_field_and_the_fleet() {
        covers(&request(0), Request::bytes);
        covers(&receipt(request(12), Some(settings(request(12)))), Receipt::bytes);
        covers(&settings(request(12)).request, |r, o| SettingsReceipt { request: r.clone(), signature: String::new() }.bytes(o));
        covers(&read(), Read::bytes);
        covers(&RefsPost { namespace: namespace(), account: h(5), by: h(6), at: 1, objects: vec![h(7)], signature: String::new() }, RefsPost::bytes);
        covers(&ReaderPost { namespace: namespace(), account: h(5), by: h(6), at: 1, keyset: "00".into(), epoch: 1, generation: 1,
            reader: h(7), members: vec![h(8)], proof: String::new(), signature: String::new() }, ReaderPost::bytes);
        covers(&TicketAsk { namespace: namespace(), account: h(5), by: h(6), at: 1, delete: false, key: h(7), to: h(8), nonce: h(9),
            signature: String::new() }, TicketAsk::bytes);
        // the reader key's proof is over the same post, and is not the post's own bytes
        let post = ReaderPost { namespace: namespace(), account: h(5), by: h(6), at: 1, keyset: "00".into(), epoch: 1, generation: 1,
            reader: h(7), members: vec![h(8)], proof: String::new(), signature: String::new() };
        assert_ne!(post.proof_bytes(&OWNER), post.bytes(&OWNER));
        assert_ne!(post.proof_bytes(&OWNER), ReaderPost { at: 2, ..post.clone() }.proof_bytes(&OWNER));
    }

    // a file entry's signature, checked alone once its author's rights were
    #[test]
    fn an_entrys_signature_is_its_authors_over_those_bytes() {
        let signature = sign(6, b"entry");
        entry_signature(&public(6), b"entry", &signature).unwrap();
        assert!(entry_signature(&public(7), b"entry", &signature).is_err());
        assert!(entry_signature(&public(6), b"other", &signature).is_err());
        assert!(entry_signature(&public(6), b"entry", "").is_err());
    }

    #[test]
    fn a_receipt_is_taken_only_as_signed_and_whole() {
        let names = public(20);
        for good in [receipt(request(0), None), receipt(request(12), Some(settings(request(12))))] {
            good.verify(&OWNER, &names).unwrap();
            assert!(good.verify(&OWNER, &public(21)).is_err());
            for (at, bad) in changed(&good) {
                assert!(bad.verify(&OWNER, &names).is_err(), "{at}");
            }
        }
        // each signed truly, and still not a receipt
        let elsewhere = |f: fn(&mut Request)| {
            let mut r = request(12);
            f(&mut r);
            r.signature = sign(6, &r.bytes(&OWNER));
            receipt(request(12), Some(settings(r))).verify(&OWNER, &names)
        };
        assert!(elsewhere(|r| r.namespace.thing = h(40)).is_err(), "another namespace's settings");
        assert!(elsewhere(|r| r.version.protected = h(41)).is_err(), "other settings than the head's");
        assert!(receipt(request(12), None).verify(&OWNER, &names).is_err(), "protected, with no settings");
    }

    #[test]
    fn a_boxs_and_a_devices_answers_are_taken_only_as_signed_and_in_time() {
        let names = public(20);
        let query = GateQuery { namespace: namespace(), challenge: h(10), object: None };
        let gate = |at: u64, reader: Option<String>| {
            let mut g = Gate { namespace: namespace(), reader, generation: 1, keyset: "00".into(), epoch: 1, writers: h(11),
                deleted: false, at, nonce: h(10), object: None, granted: false, signature: String::new() };
            g.signature = sign(20, &g.bytes(&OWNER));
            g
        };
        gate(1000, Some(h(12))).verify(&OWNER, &names, &query, 1000).unwrap();
        for (at, bad) in changed(&gate(1000, Some(h(12)))) {
            assert!(bad.verify(&OWNER, &names, &query, 1000).is_err(), "gate{at}");
        }
        for (at, fine) in [(1000 + orgs::AT_SLACK, true), (1000 + orgs::AT_SLACK + 1, false), (1000 - orgs::AT_SLACK - 1, false)] {
            assert_eq!(gate(at, None).verify(&OWNER, &names, &query, 1000).is_ok(), fine, "{at}");
        }
        // signed, for another question
        let asked = |f: fn(&mut GateQuery)| {
            let mut q = query.clone();
            f(&mut q);
            gate(1000, None).verify(&OWNER, &names, &q, 1000)
        };
        assert!(asked(|q| q.namespace.thing = h(40)).is_err());
        assert!(asked(|q| q.challenge = h(41)).is_err());
        assert!(asked(|q| q.object = Some(h(42))).is_err());

        let read = read();
        let view = |at: u64, nonce: String, receipt: Option<Receipt>| {
            let mut v = View { names: 2, access: 3, receipt, at, nonce, signature: String::new() };
            v.signature = sign(20, &v.bytes(&OWNER, &read));
            v
        };
        let whole = view(1000, h(10), Some(receipt(request(0), None)));
        whole.verify(&OWNER, &names, &read).unwrap();
        for (at, bad) in changed(&whole) {
            assert!(bad.verify(&OWNER, &names, &read).is_err(), "view{at}");
        }
        for (at, fine) in [(1000 + orgs::AT_SLACK, true), (1000 + orgs::AT_SLACK + 1, false)] {
            assert_eq!(view(at, h(10), None).verify(&OWNER, &names, &read).is_ok(), fine, "{at}");
        }
        assert!(view(1000, h(41), None).verify(&OWNER, &names, &read).is_err(), "signed, for another nonce");

        let query = List { read: read.clone(), page: 0 };
        let listing = |things: usize, page: u64, nonce: String, at: u64| {
            let mut l = Listing { things: vec![h(13); things], page, more: false, names: 2, access: 3, nonce, at, signature: String::new() };
            l.signature = sign(20, &l.bytes(&OWNER, &query));
            l
        };
        let whole = listing(1, 0, h(10), 1000);
        whole.verify(&OWNER, &names, &query).unwrap();
        for (at, bad) in changed(&whole) {
            assert!(bad.verify(&OWNER, &names, &query).is_err(), "list{at}");
        }
        for (l, fine) in [
            (listing(INDEX_PAGE as usize, 0, h(10), 1000 + orgs::AT_SLACK), true),
            (listing(INDEX_PAGE as usize + 1, 0, h(10), 1000), false),
            (listing(1, 1, h(10), 1000), false),
            (listing(1, 0, h(41), 1000), false),
            (listing(1, 0, h(10), 1000 + orgs::AT_SLACK + 1), false),
        ] {
            assert_eq!(l.verify(&OWNER, &names, &query).is_ok(), fine, "{l:?}");
        }

        let mut ticket = Ticket { namespace: namespace(), keyset: "00".into(), epoch: 1, writers: h(11), delete: false, key: h(12),
            to: h(13), until: 2000, nonce: h(14), signature: String::new() };
        ticket.signature = sign(20, &ticket.bytes(&OWNER));
        ticket.verify(&OWNER, &names).unwrap();
        for (at, bad) in changed(&ticket) {
            assert!(bad.verify(&OWNER, &names).is_err(), "ticket{at}");
        }
    }
}
