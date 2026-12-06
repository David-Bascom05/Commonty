//! Ordered shared-content receipts. Boxes hold opaque ciphertext; the names
//! Worker orders the small head after checking the live way and access record.
//! Head storage is lazy and bounded, independently of the number of files.
use crate::{held, orgs, service::{Failure, Reply, State}, wire::{hex32, Malformed}};
use commonty_accounts_core::{access::{self, Rung, Service, Where}, content::{self, Head, Operation}, log::Key, signin};
use commonty_accounts_core::policy::Purpose;
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const STORED: &str = "~c:";
pub const INDEX: &str = "~ci:";
pub const INDEX_PAGE: u64 = 128;
const MAX_REQUEST: usize = 8192;
#[cfg(target_arch = "wasm32")]
const CACHE: usize = 256;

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
            "files" => Service::Files, "git" => Service::Git, "photos" => Service::Photos,
            _ => return Err(bad()),
        };
        Ok((hex32(&self.record).map_err(Failure::Malformed)?, service, hex32(&self.thing).map_err(Failure::Malformed)?))
    }
    pub fn storage_key(&self) -> Result<String, Failure> {
        let (record, _, thing) = self.parsed()?;
        Ok(format!("{STORED}{}:{}:{}", hex::encode(record), self.service, hex::encode(thing)))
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
pub struct Check {
    pub read: Read,
    pub challenge: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub read: Read,
    pub names: Vec<crate::wire::Record>,
    pub access: Vec<orgs::Stored>,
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
        self.verify_challenged(owner, names, read, &read.nonce)
    }
    pub fn verify_challenged(&self, owner: &Key, names: &Key, read: &Read, challenge: &str) -> Result<(), Failure> {
        if self.nonce != challenge || self.at.abs_diff(read.at) > orgs::AT_SLACK {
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
fn bad() -> Failure { Failure::Malformed(Malformed::Json) }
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

#[derive(Clone, Debug, Default)]
pub struct Store {
    // None means an authoritative storage read found no head. Malformed
    // stored values remain errors, never absence (which would reset CAS).
    cold: BTreeMap<String, Option<String>>,
}
impl Store {
    pub fn supply(&mut self, key: &str, value: Option<String>) {
        if key.starts_with(STORED) || key.starts_with(INDEX) { self.remember(key.to_owned(), value); }
    }
    fn remember(&mut self, key: String, value: Option<String>) {
        #[cfg(target_arch = "wasm32")]
        while self.cold.len() >= CACHE {
            let Some(first) = self.cold.keys().next().cloned() else { break };
            self.cold.remove(&first);
        }
        self.cold.insert(key, value);
    }
    fn current(&self, key: &str) -> Result<Option<Receipt>, Failure> {
        self.cold.get(key).and_then(|x| x.as_ref()).map(|s| serde_json::from_str(s).map_err(|_| Failure::Access("CorruptContentHead".into()))).transpose()
    }
    fn count(&self, key: &str) -> Result<u64, Failure> {
        self.cold.get(key).and_then(|s| s.as_ref()).map_or(Ok(0), |s| serde_json::from_str(s).map_err(|_| bad()))
    }
    fn index_page(&self, key: &str) -> Result<Vec<String>, Failure> {
        self.cold.get(key).and_then(|s| s.as_ref()).map_or(Ok(Vec::new()), |s| serde_json::from_str(s).map_err(|_| bad()))
    }
    fn need(&self, keys: &[String]) -> Option<Reply> {
        if !cfg!(target_arch = "wasm32") { return None; }
        let need: Vec<_> = keys.iter().filter(|k| !self.cold.contains_key(*k)).cloned().collect();
        if need.is_empty() { return None; }
        let mut reply = Reply::json(serde_json::Value::Null);
        reply.need = need;
        Some(reply)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn handle(&mut self, owner: &Key, st: &State, holds: &[held::Held], book: &orgs::Book, names: u64, rest: &str, body: &[u8], now: u64) -> Reply {
        let got = self.handle_checked(owner, st, holds, book, names, rest, body, now);
        got.unwrap_or_else(|f| Reply::error(f.status(), &f.message()))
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
        if rest == "check" {
            let check: Check = serde_json::from_slice(body).map_err(|_| bad())?;
            hex32(&check.challenge).map_err(Failure::Malformed)?;
            let read = serde_json::to_vec(&check.read).map_err(|_| bad())?;
            let mut reply = self.handle_checked(owner, st, holds, book, names, "read", &read, now)?;
            if !reply.need.is_empty() { return Ok(reply); }
            let mut view: View = serde_json::from_str(&reply.body).map_err(|_| bad())?;
            view.nonce = check.challenge;
            let signer = book.attester.as_ref().ok_or_else(|| Failure::Access("NoNamesAttester".into()))?;
            view.signature = hex::encode(signer.sign(&view.bytes(owner, &check.read)).to_bytes());
            reply.body = serde_json::to_string(&view).map_err(|_| bad())?;
            return Ok(reply);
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
