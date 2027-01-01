//! Capture-on-write storage owned by the retention authority. Every value is kept
//! before its live name changes. Hardlinks share the payload with the live
//! name; replacing or unlinking that name cannot remove its retained value.
//!
//! Recovery commitments pin their dependencies independently of live aliases.
//! The lifecycle module alone releases expired obligations after authenticated
//! time evidence; deployed ordinary services use the separate authority's RPC.

use crate::boxes::{atomic_write, Faults};
use crate::boxes::{DirStore, PieceStore};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub(crate) const DIRECTORY: &str = ".retained-v1";
fn read_string(path:impl AsRef<Path>)->io::Result<String>{String::from_utf8(crate::boxes::read_blob(path.as_ref(),4096)?).map_err(|e|io::Error::new(io::ErrorKind::InvalidData,e))}

fn read_bounded(path:impl AsRef<Path>)->io::Result<Vec<u8>>{crate::boxes::read_blob(path.as_ref(),80*1024*1024)}

pub(crate) fn commit_namespace(name: &str) -> Option<&str> {
    if name.starts_with("recovery/commits/") { return Some(""); }
    name.split_once("/recovery/commits/").map(|(prefix, _)| prefix)
}

pub(crate) fn certificate_namespace(name: &str) -> Option<&str> {
    if name.starts_with("recovery/certificates/") { return Some(""); }
    name.split_once("/recovery/certificates/").map(|(prefix, _)| prefix)
}

pub(crate) fn observe_account(root: &Path, account: &crate::account::Account, allow_ancestor: bool) -> io::Result<()> {
    if !account.valid() { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "invalid account chain")); }
    let path = format!("{DIRECTORY}/accounts/{}", hex::encode(account.owner));
    match read_bounded(checked(root, &path)?) {
        Ok(bytes) => {
            let held = crate::account::Account::decode(&bytes).map_err(io::Error::other)?;
            if !held.valid() { return Err(io::Error::new(io::ErrorKind::InvalidData, "retention account anchor is corrupt")); }
            if bytes == account.encode() { return Ok(()); }
            if !account.replaces_valid(&held) {
                if allow_ancestor && held.extends(account) { return Ok(()); }
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "retention authority refuses an account rollback"));
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {},
        Err(e) => return Err(e),
    }
    atomic_write(root, &path, &account.encode(), None)?;
    sync_parents(root, root.join(path).parent().unwrap())
}

pub(crate) fn check_account_put(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let owner = if name == crate::account::ACCOUNT { None }
        else if let Some(prefix) = name.strip_suffix("/account").and_then(|p| p.strip_prefix("o/")) { Some(prefix) }
        else { return Ok(()); };
    let account = crate::account::Account::decode(bytes).map_err(io::Error::other)?;
    if owner.is_some_and(|owner| owner != hex::encode(account.owner)) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "account namespace mismatch"));
    }
    observe_account(root, &account, false)
}

pub fn authority_key(root: &Path, create: bool) -> io::Result<ed25519_dalek::SigningKey> {
    let relative = format!("{DIRECTORY}/authority-key");
    let path = checked(root, &relative)?;
    let bytes = match read_bounded(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound && create => {
            let key = crate::crypto::random_bytes::<32>().map_err(|_| io::Error::other("no secure randomness"))?;
            atomic_write(root, &relative, &key, None)?;
            sync_parents(root, &root.join(DIRECTORY))?;
            key.to_vec()
        },
        Err(e) => return Err(e),
    };
    let seed: [u8; 32] = bytes.try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid retention identity"))?;
    Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
}

pub(crate) fn owner_and_prefix(name: &str, bytes: &[u8]) -> io::Result<([u8; 32], String)> {
    if name.starts_with("s/") {
        let envelope=crate::shared_recovery::Envelope::parse(bytes).map_err(io::Error::other)?;
        if !name.starts_with(&envelope.namespace) {return Err(io::Error::new(io::ErrorKind::PermissionDenied,"shared recovery namespace mismatch"));}
        return Ok((envelope.owner(),envelope.namespace));
    }
    if let Some(rest) = name.strip_prefix("o/") {
        if let Some((owner, _)) = rest.split_once('/') {
            let owner: [u8; 32] = hex::decode(owner).map_err(io::Error::other)?.try_into().map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid owner namespace"))?;
            return Ok((owner, format!("o/{}/", hex::encode(owner))));
        }
    }
    let envelope: serde_json::Value = serde_json::from_slice(bytes).map_err(io::Error::other)?;
    let account = envelope.get("account").and_then(|v| v.as_str()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing recovery account"))?;
    let account = crate::account::Account::decode(&hex::decode(account).map_err(io::Error::other)?).map_err(io::Error::other)?;
    Ok((account.owner, String::new()))
}

pub(crate) fn receipt(store: &DirStore, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
    if let Some(socket)=&store.receipt_custodian {return crate::coverage::call(socket,store.root(),crate::coverage::Operation::Receipt{name:name.into(),epoch});}
    let key=authority_key(store.root(),true)?;
    receipt_with_key(store,name,epoch,&key)
}
/// The root custodian calls this on a held, read-only snapshot. It independently
/// checks the commit and each pinned dependency before signing any receipt.
pub fn receipt_with_key(store: &DirStore, name: &str, epoch: u64, key:&ed25519_dalek::SigningKey) -> io::Result<Vec<u8>> {
    receipt_with_verified_paths(store,name,epoch,key,&mut |_,_|Ok(()))
}
/// The root may checkpoint exactly the immutable paths whose bytes were hashed.
pub fn receipt_with_verified_paths(store:&DirStore,name:&str,epoch:u64,key:&ed25519_dalek::SigningKey,verified:&mut dyn FnMut(&Path,&str)->io::Result<()>)->io::Result<Vec<u8>> {
    let bytes = store.get(name)?;
    check_commit_put(store.root(), name, &bytes)?;
    let (owner, prefix) = owner_and_prefix(name, &bytes)?;
    verified(&store.root().join(name),blake3::hash(&bytes).to_hex().as_str())?;
    let ledger=open_ledger(store.root(),name)?.ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"commit pins absent"))?;
    if ledger.name()!=name {return Err(io::Error::new(io::ErrorKind::InvalidData,"recovery pin identity mismatch"));}
    if !name.starts_with("s/"){let(envelope,_)=crate::recovery::Envelope::parse(&bytes).map_err(io::Error::other)?;for(relative,digest)in envelope.metadata_dependencies(){if !ledger.lookup(&format!("{prefix}{relative}"))?.contains(&digest){return Err(io::Error::new(io::ErrorKind::InvalidData,"receipt omits a signed metadata chunk"));}}}
    ledger.each(&mut |crate::pin_ledger::Dep(dependency,digest)|{
        let live = store.get(&dependency).is_ok_and(|bytes|blake3::hash(&bytes).as_bytes()==&digest);
        if live{verified(&store.root().join(&dependency),&hex::encode(digest))?;}
        let valid=live || store.read_retained(&dependency,&hex::encode(digest)).is_ok();
        if !valid {return Err(io::Error::new(io::ErrorKind::InvalidData,"snapshot does not cover a recovery dependency"));}
        if !dependency.starts_with(&prefix) {return Err(io::Error::new(io::ErrorKind::InvalidData, "dependency outside recovery namespace"));}
        Ok(())
    })?;
    let to_error=|e:io::Error|crate::Error::Io(e);
    let receipt = crate::recovery_certificate::Receipt::issue_streamed(owner, *blake3::hash(&bytes).as_bytes(), epoch, &mut |f|{
        let mut failure=None;
        let out=ledger.each(&mut |crate::pin_ledger::Dep(name,digest)|{let relative=name.strip_prefix(&prefix).ok_or_else(||io::Error::new(io::ErrorKind::InvalidData,"dependency outside recovery namespace"))?.to_owned();f((relative,digest)).map_err(|e|{let m=e.to_string();failure=Some(e);io::Error::other(m)})});
        match (out,failure){(Ok(()),_)=>Ok(()),(Err(_),Some(e))=>Err(e),(Err(e),None)=>Err(to_error(e))}
    }, key).map_err(io::Error::other)?;
    serde_json::to_vec(&receipt).map_err(io::Error::other)
}

/// Chunks of a certificate's long lists, from this store's live or retained copies.
pub(crate) fn list_fetch<'a>(store:&'a DirStore,prefix:&'a str)->impl Fn(&crate::recovery::MetadataChunk)->Result<Vec<u8>,crate::Error>+'a {
    move |part|{
        let name=format!("{prefix}{}",part.name());
        store.get_range(&name,0,crate::recovery::METADATA_CHUNK as u64+1).or_else(|_|store.read_retained(&name,&hex::encode(part.digest)))
            .map_err(|e|crate::Error::NotFound(format!("recovery list chunk: {e}")))
    }
}

fn certificate_path(name: &str) -> String { format!("{DIRECTORY}/certificates/{}", blake3::hash(name.as_bytes()).to_hex()) }

/// authority -> (place, the group of those it has shared a home with)
pub(crate) type Together = std::collections::BTreeMap<String, (u64, String)>;

/// What a later assignment may not do (docs/design/storage-retention-protocol.md,
/// The home assignment): an authority a final protected certificate counted
/// keeps its place, and those it held in one home stay in one. Names of homes,
/// regions and merges are free. `count` adds these bindings to what is held
pub(crate) fn hold_together(held: &mut Together, bindings: &[crate::recovery_certificate::Binding], count: bool) -> io::Result<()> {
    let refused = |why: &str| io::Error::new(io::ErrorKind::PermissionDenied, why.to_string());
    let mut homes = std::collections::BTreeMap::new();
    for b in bindings {
        if let Some((place, group)) = held.get(&hex::encode(b.authority)) {
            if *place != b.place { return Err(refused("an enrolled authority cannot move to another place")); }
            if *homes.entry(group.clone()).or_insert(b.home) != b.home {
                return Err(refused("boxes a protected save held in one home cannot be split into two"));
            }
        }
    }
    if !count { return Ok(()); }
    let mut now = std::collections::BTreeMap::new();
    for b in bindings {
        let key = hex::encode(b.authority);
        let mine = held.entry(key.clone()).or_insert((b.place, key)).1.clone();
        let group: &mut String = now.entry(b.home).or_insert_with(|| mine.clone());
        let (keep, drop) = if *group < mine { (group.clone(), mine) } else { (mine, group.clone()) };
        if keep != drop {
            for (_, g) in held.values_mut() { if *g == drop { *g = keep.clone(); } }
        }
        *group = keep;
    }
    Ok(())
}

/// No device leaps so far that none could number an assignment after its own
pub(crate) fn near_enough(epoch: u64, held: u64) -> io::Result<()> {
    if epoch > held.saturating_add(crate::keeps::NEAR) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "home assignment epoch leaps ahead"));
    }
    Ok(())
}

/// `hold_together` over the record at `path`: the record to write, when it grew
fn keep_together(root: &Path, path: &str, bindings: &[crate::recovery_certificate::Binding], count: bool) -> io::Result<Option<Vec<u8>>> {
    let mut held: Together = match read_bounded(checked(root, path)?) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Default::default(),
        Err(e) => return Err(e),
    };
    hold_together(&mut held, bindings, count)?;
    if !count { return Ok(None); }
    serde_json::to_vec(&held).map(Some).map_err(io::Error::other)
}

/// The newest assignment admitted, put beside the recovery metadata for the
/// account's other devices to take up. After the admission, not inside it: a
/// put takes the lock the admission holds. One at a time, so an older one
/// never lands over a newer
pub(crate) fn publish_assignment(store: &DirStore, name: &str, certificate: &[u8]) -> io::Result<()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if name.starts_with("s/") { return Ok(()); }
    let Some(namespace) = certificate_namespace(name) else { return Ok(()) };
    let certificate: crate::recovery_certificate::Certificate = serde_json::from_slice(certificate).map_err(io::Error::other)?;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let newest = read_bounded(checked(store.root(), &format!("{DIRECTORY}/assignments/{}/current", hex::encode(certificate.owner)))?)?;
    let prefix = if namespace.is_empty() { String::new() } else { format!("{namespace}/") };
    store.put(&format!("{prefix}{}", crate::recovery_certificate::ASSIGNMENT_NAME), &newest)
}

pub(crate) fn admit_certificate(store: &DirStore, name: &str, bytes: &[u8]) -> io::Result<()> {
    if name.starts_with("s/") {return admit_shared_certificate(store,name,bytes);}
    let namespace = certificate_namespace(name).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a recovery certificate name"))?;
    let certificate: crate::recovery_certificate::Certificate = serde_json::from_slice(bytes).map_err(io::Error::other)?;
    if protected(store.root(), namespace)? && !certificate.protected {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "established protection refuses a best-effort certificate"));
    }
    let relative = certificate.name().map_err(io::Error::other)?;
    let expected = if namespace.is_empty() { relative } else { format!("{namespace}/{relative}") };
    if expected != name { return Err(io::Error::new(io::ErrorKind::InvalidInput, "certificate digest does not match name")); }
    let prefix = if namespace.is_empty() { String::new() } else { format!("{namespace}/") };
    let commit_name = format!("{prefix}recovery/commits/{}", hex::encode(certificate.commit));
    let commit = store.get(&commit_name)?;
    let fetch=list_fetch(store,&prefix);
    (if certificate.upgrade {certificate.verify_placement_for_envelope_with(&commit,&fetch)} else {certificate.verify_for_envelope_with(&commit,&fetch)}).map_err(io::Error::other)?;
    let account = crate::account::Account::decode(&certificate.assignment.account).map_err(io::Error::other)?;
    observe_account(store.root(), &account, false)?;
    let own: crate::recovery_certificate::Receipt = serde_json::from_slice(&receipt(store, &commit_name, certificate.assignment.epoch)?).map_err(io::Error::other)?;
    if !certificate.receipts.iter().any(|r| r.authority == own.authority && r.commit == own.commit && r.owner == own.owner && r.assignment_epoch == own.assignment_epoch && r.dependencies == own.dependencies && r.dependency_list == own.dependency_list && r.manifest == own.manifest && r.signature == own.signature) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "certificate does not include this authority's exact durable admission"));
    }
    // Freeze accepted assignments. An owner cannot relabel homes at the same
    // epoch or replace already-pinned authority identities to justify expiry.
    let assignment_path = format!("{DIRECTORY}/assignments/{}/{}", hex::encode(certificate.owner), certificate.assignment.epoch);
    let assignment = serde_json::to_vec(&certificate.assignment).map_err(io::Error::other)?;
    let current_path = format!("{DIRECTORY}/assignments/{}/current", hex::encode(certificate.owner));
    match read_bounded(checked(store.root(), &current_path)?) {
        Ok(bytes) => {
            let previous: crate::recovery_certificate::Assignment = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
            if certificate.assignment.epoch < previous.epoch {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "home assignment epoch cannot roll back"));
            }
            near_enough(certificate.assignment.epoch, previous.epoch)?;
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => near_enough(certificate.assignment.epoch, 0)?,
        Err(e) => return Err(e),
    }
    let held_path = format!("{DIRECTORY}/assignments/{}/together", hex::encode(certificate.owner));
    let held = keep_together(store.root(), &held_path, &certificate.assignment.bindings, certificate.protected && !certificate.upgrade)?;
    match read_bounded(checked(store.root(), &assignment_path)?) {
        Ok(existing) if existing != assignment => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "home assignment epoch already has a different immutable value")),
        Ok(_) => {},
        Err(e) if e.kind() == io::ErrorKind::NotFound => atomic_write(store.root(), &assignment_path, &assignment, store.faults.as_deref())?,
        Err(e) => return Err(e),
    }
    sync_parents(store.root(), store.root().join(assignment_path).parent().unwrap())?;
    if let Some(held) = held { atomic_write(store.root(), &held_path, &held, store.faults.as_deref())?; }
    atomic_write(store.root(), &current_path, &assignment, store.faults.as_deref())?;
    sync_parents(store.root(), store.root().join(current_path).parent().unwrap())?;
    let path = certificate_path(name);
    match read_bounded(checked(store.root(), &path)?) {
        Ok(existing) if existing != bytes => return Err(io::Error::new(io::ErrorKind::InvalidData, "certificate identity collision")),
        Ok(_) => {},
        Err(e) if e.kind() == io::ErrorKind::NotFound => atomic_write(store.root(), &path, bytes, store.faults.as_deref())?,
        Err(e) => return Err(e),
    }
    sync_parents(store.root(), store.root().join(path).parent().unwrap())
}

fn policy_path(namespace: &str) -> String {
    format!("{DIRECTORY}/policies/{}", blake3::hash(namespace.trim_end_matches('/').as_bytes()).to_hex())
}

pub(crate) fn protected(root: &Path, namespace: &str) -> io::Result<bool> {
    let path = checked(root, &policy_path(namespace))?;
    match read_bounded(path) {
        Ok(bytes) if bytes == namespace.trim_end_matches('/').as_bytes() => Ok(true),
        Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidData, "protection policy is corrupt")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(crate) fn latch(root: &Path, namespace: &str) -> io::Result<()> {
    if protected(root, namespace)? { return Ok(()); }
    let name = policy_path(namespace);
    atomic_write(root, &name, namespace.trim_end_matches('/').as_bytes(), None)?;
    sync_parents(root, root.join(name).parent().unwrap())
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pins {
    pub name: String,
    pub digest: String,
    pub dependencies: Vec<(String, [u8; 32])>,
}

fn pin_path(name: &str) -> String { crate::pin_ledger::manifest_path(name) }
/// The pin ledger of commitment `name`, either format.
pub fn open_ledger(root:&Path,name:&str)->io::Result<Option<crate::pin_ledger::Stored>>{crate::pin_ledger::open(root,&checked(root,&pin_path(name))?)}

fn commit_shape(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let namespace = commit_namespace(name).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a recovery commit name"))?;
    if name.rsplit('/').next() != Some(blake3::hash(bytes).to_hex().as_str()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "recovery commit digest does not match its name"));
    }
    if namespace.starts_with("s/") {
        let envelope=crate::shared_recovery::Envelope::parse(bytes).map_err(io::Error::other)?;
        if namespace!=envelope.namespace.trim_end_matches('/') || (protected(root,namespace)? && !envelope.protected) {return Err(io::Error::new(io::ErrorKind::PermissionDenied,"shared recovery namespace or protection mismatch"));}
        return Ok(());
    }
    let (envelope, account) = crate::recovery::Envelope::parse(bytes).map_err(io::Error::other)?;
    if !namespace.is_empty() && namespace != format!("o/{}", hex::encode(account.owner)) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "recovery account does not own the namespace"));
    }
    if protected(root, namespace)? && !envelope.protected {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "established protection cannot fall back to best effort"));
    }
    Ok(())
}

pub(crate) fn check_commit_put(root: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    if certificate_namespace(name).is_some() {
        let admitted = read_bounded(checked(root, &certificate_path(name))?)?;
        return if admitted == bytes { Ok(()) } else { Err(io::Error::new(io::ErrorKind::PermissionDenied, "certificate was not admitted")) };
    }
    if commit_namespace(name).is_none() { return Ok(()); }
    if crate::retention_lifecycle::commit_retired(root, name)? { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "retired recovery commit cannot be resurrected")); }
    commit_shape(root, name, bytes)?;
    let pins = open_ledger(root, name)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "recovery commit has no admitted dependency set"))?;
    if pins.name() != name || pins.digest() != blake3::hash(bytes).to_hex().as_str() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "recovery commit has no matching admitted dependency set"));
    }
    Ok(())
}

pub(crate) fn grants(root: &Path) -> io::Result<std::collections::BTreeMap<String, u64>> {
    match read_bounded(checked(root, &format!("{DIRECTORY}/capacity-grants"))?) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e),
    }
}
pub(crate) fn grant(root: &Path, namespace: &str) -> io::Result<u64> { Ok(*grants(root)?.get(namespace.trim_end_matches('/')).unwrap_or(&0)) }

pub(crate) fn reserve(store: &DirStore, namespace: &str, desired: u64, reserve_bytes: u64) -> io::Result<u64> {
    let namespace = namespace.trim_end_matches('/');
    let mut grants = grants(store.root())?;
    let existing = *grants.get(namespace).unwrap_or(&0);
    if desired <= existing { return Ok(existing); }
    let charged=crate::retention_rpc::charged_local_total(store)?;
    let budget = store.free()?.saturating_add(charged).saturating_sub(reserve_bytes).saturating_sub(64 * 1024);
    let promised = grants.values().try_fold(0u64, |n, v| n.checked_add(*v)).ok_or_else(|| io::Error::other("capacity grant overflow"))?;
    if promised.saturating_sub(existing).saturating_add(desired) > budget {
        return Err(io::Error::other("protected capacity exhausted: outstanding namespace reservations and repair reserve must be preserved"));
    }
    grants.insert(namespace.into(), desired);
    let path = format!("{DIRECTORY}/capacity-grants");
    atomic_write(store.root(), &path, &serde_json::to_vec(&grants).map_err(io::Error::other)?, store.faults.as_deref())?;
    sync_parents(store.root(), &store.root().join(DIRECTORY))?;
    Ok(desired)
}

/// A commitment's dependency list as admission receives it: inline in the
/// request, or as the committing device's stored chunk list.
pub(crate) enum Dependencies<'a> {
    Inline(Vec<(String,[u8;32])>),
    Listed{prefix:&'a str,list:&'a crate::recovery_list::ListRef},
}
impl Dependencies<'_> {
    // in increasing order, each once
    fn each(&mut self,store:&DirStore,f:&mut dyn FnMut(crate::pin_ledger::Dep)->io::Result<()>)->io::Result<()> {
        match self {
            Dependencies::Inline(v)=>{v.sort();v.dedup();for (n,d) in v.iter(){f(crate::pin_ledger::Dep(n.clone(),*d))?;}Ok(())},
            Dependencies::Listed{prefix,list}=>{
                let mut failure=None;
                let out=crate::recovery_list::each_pin(store,prefix,list,&mut |(n,d)|f(crate::pin_ledger::Dep(format!("{prefix}{n}"),d)).map_err(|e|{let m=e.to_string();failure=Some(e);crate::Error::Refused(m)}));
                match (out,failure){(Ok(()),_)=>Ok(()),(Err(_),Some(e))=>Err(e),(Err(crate::Error::Io(e)),None)=>Err(e),(Err(e),None)=>Err(io::Error::new(io::ErrorKind::InvalidData,e.to_string()))}
            },
        }
    }
}

// a version retained under its name and digest: the authority made the link
// when it had the bytes, and takes it away only when the version retires
fn kept(root:&Path,dep:&crate::pin_ledger::Dep)->io::Result<bool> {
    let path=format!("{DIRECTORY}/names/{}/{}",blake3::hash(dep.0.as_bytes()).to_hex(),hex::encode(dep.1));
    Ok(crate::nofollow::exists(checked(root,&path)?).unwrap_or(false))
}
// how many of the commits before a new one are looked through
const LOOKED_BEFORE:usize=4;

pub(crate) fn admit_commit(store: &DirStore, name: &str, bytes: &[u8], mut dependencies: Dependencies<'_>) -> io::Result<()> {
    use crate::pin_ledger::{self as ledgers, Dep, Stored};
    let root = store.root();
    if crate::retention_lifecycle::commit_retired(root, name)? { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "retired recovery commit cannot be resurrected")); }
    commit_shape(root, name, bytes)?;
    let mut required=std::collections::BTreeSet::new();
    let mut shared_namespace=None;
    let predecessors;
    if name.starts_with("s/") {
        let envelope=crate::shared_recovery::Envelope::parse(bytes).map_err(io::Error::other)?;
        shared_namespace=Some(format!("{}pieces/",envelope.namespace));
        predecessors=envelope.predecessors.clone();
        crate::shared_authority::admit(store,bytes,&envelope)?;
    } else {
        let (envelope, account) = crate::recovery::Envelope::parse(bytes).map_err(io::Error::other)?;
        let prefix=name.split_once("recovery/commits/").map(|(p,_)|p).ok_or_else(||io::Error::other("invalid recovery namespace"))?;
        for (relative,digest) in envelope.metadata_dependencies(){required.insert(Dep(format!("{prefix}{relative}"),digest));}
        let path=format!("{DIRECTORY}/bootstrap-anchors/{}",hex::encode(account.owner));
        match read_bounded(checked(root,&path)?) {
            Ok(bytes)=>{
                let old:crate::recovery_certificate::Anchors=serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                if !envelope.anchors().follows(&old){return Err(io::Error::new(io::ErrorKind::PermissionDenied,"bootstrap anchors cannot be dropped"));}
            },Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e),
        }
        predecessors=envelope.predecessors.iter().map(|p|format!("{prefix}{p}")).collect::<Vec<_>>();
        observe_account(root, &account, true)?;
        atomic_write(root,&path,&serde_json::to_vec(&envelope.anchors()).map_err(io::Error::other)?,store.faults.as_deref())?;
        sync_parents(root,root.join(path).parent().unwrap())?;
    }
    let digest=blake3::hash(bytes).to_hex().to_string();
    let path = pin_path(name);
    let old=ledgers::open(root,&checked(root,&path)?)?;
    if let Some(old)=&old { if old.name() != name || old.digest() != digest { return Err(io::Error::new(io::ErrorKind::InvalidData, "recovery pin identity mismatch")); } }
    if !reconcile_pin_index(root)?{return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin index reconciliation pending"));}
    // The new list merged with the old, each dependency checked present, as
    // pages of a new generation; the old generation stays until it is replaced.
    // a failure from here on removes the pages it staged, never the live ones
    let staged=(||->io::Result<ledgers::Ledger>{
        let generation_key=ledgers::key(name);
        let generation=hex::encode(crate::crypto::random_bytes::<16>().map_err(|_|io::Error::other("no generation randomness"))?);
        let mut pages=crate::paged::PageDir::new(ledgers::pages_dir(root,&generation_key).join(&generation),store.faults.as_deref());
        let mut builder=crate::paged::Builder::new(&mut pages);
        let mut earlier=Vec::new();
        for predecessor in &predecessors {
            if earlier.len()==LOOKED_BEFORE {break;}
            if let Ok(Some(Stored::Paged{ledger,pages,..}))=ledgers::open(root,&checked(root,&pin_path(predecessor))?) {earlier.push((ledger.dependencies,crate::paged::PageDir::new(pages,None)));}
        }
        let mut earlier:Vec<_>=earlier.iter().filter_map(|(tree,src)|Some(crate::paged::Cursor::start(src,tree).ok()?.peekable())).collect();
        let mut check=|dep:Dep|->io::Result<()>{
            if let Some(scope)=&shared_namespace { if !dep.0.starts_with(scope.as_str()) {return Err(io::Error::new(io::ErrorKind::PermissionDenied,"shared dependency outside its namespace"));} }
            // what a commit before this one pins was read when it was admitted
            // and cannot have gone since: only what is new is read, so a save
            // does not have the box read the whole library. Rot is the scrub's
            let pinned=earlier.iter_mut().any(|ledger|{
                while ledger.peek().is_some_and(|p|p.as_ref().is_ok_and(|p|*p<dep)) {ledger.next();}
                ledger.peek().is_some_and(|p|p.as_ref().is_ok_and(|p|*p==dep))
            });
            let valid = pinned && kept(root,&dep)?
                || store.get(&dep.0).is_ok_and(|bytes| blake3::hash(&bytes).as_bytes() == &dep.1)
                || store.read_retained(&dep.0, &hex::encode(dep.1)).is_ok();
            if !valid { return Err(io::Error::new(io::ErrorKind::NotFound, format!("recovery dependency is absent or corrupt: {}",dep.0))); }
            required.remove(&dep);
            builder.push(dep)
        };
        let source=match &old {Some(Stored::Paged{ledger,pages,..})=>Some((ledger.dependencies.clone(),crate::paged::PageDir::new(pages,None))),_=>None};
        let mut previous:Box<dyn Iterator<Item=io::Result<Dep>>>=match &source {
            Some((tree,src))=>Box::new(crate::paged::Cursor::start(src,tree)?),
            None=>Box::new(std::iter::empty()),
        };
        // a format 1 ledger is merged by reading it whole once: it was
        // admitted under that format's read bound
        let mut legacy=Vec::new();
        if let Some(Stored::Legacy{..})=&old { old.as_ref().unwrap().each(&mut |d|{legacy.push(d);Ok(())})?; legacy.sort(); legacy.dedup(); previous=Box::new(legacy.into_iter().map(Ok)); }
        let mut previous=previous.peekable();
        dependencies.each(store,&mut |dep|{
            loop {
                match previous.peek() {
                    Some(Ok(p)) if *p<dep=>{let p=previous.next().unwrap()?;check(p)?;},
                    Some(Ok(p)) if *p==dep=>{previous.next();break;},
                    Some(Err(_))=>{return Err(previous.next().unwrap().unwrap_err());},
                    _=>break,
                }
            }
            check(dep)
        })?;
        for p in previous { check(p?)?; }
        drop(check);
        let tree=builder.finish()?;
        pages.seal()?;
        Ok(ledgers::Ledger{format:ledgers::FORMAT,name:name.into(),digest:digest.clone(),generation,dependencies:tree,legacy:None})
    })();
    let staged=match staged{Ok(staged)=>staged,Err(e)=>{ledgers::collect_unnamed(root,name)?;return Err(e);}};
    if !required.is_empty() { ledgers::collect_unnamed(root,name)?; return Err(io::Error::new(io::ErrorKind::InvalidData,"recovery metadata chunk missing from immutable pin set")); }
    if let Some(Stored::Paged{ledger,..})=&old {
        if ledger.dependencies==staged.dependencies { ledgers::collect(root,name,Some(&ledger.generation),usize::MAX)?; return Ok(()); }
    }
    // Reverse references become durable before the authoritative ledger.
    // A crash can leave an extra reference, never an omitted live pin.
    let published=(||->io::Result<()>{
        index_ledger(root,&ledgers::key(name),&staged)?;
        let data = ledgers::encode(&staged)?;
        pin_generation(root,false)?;
        atomic_write(root, &path, &data, store.faults.as_deref())?;
        sync_parents(root, root.join(&path).parent().unwrap())
    })();
    if let Err(e)=published {ledgers::collect_unnamed(root,name)?;return Err(e);}
    finish_pin_index(root)?;
    ledgers::collect(root,name,Some(&staged.generation),usize::MAX)?;
    Ok(())
}

/// Any recovery commitment keeps its dependencies alive. Time authorization
/// alone cannot bypass this independently persisted pin ledger.
pub(crate) fn pin_generation(root:&Path,complete:bool)->io::Result<()> {
    let mut bytes=vec![u8::from(complete)];bytes.extend(crate::crypto::random_bytes::<32>().map_err(|_|io::Error::other("no pin generation randomness"))?);
    atomic_write(root,".retained-v1/pin-generation",&bytes,None)?;sync_parents(root,&root.join(DIRECTORY))
}
fn pin_epoch(root:&Path)->io::Result<Vec<u8>> {
    let marker=match read_bounded(root.join(".retained-v1/pin-generation")){Ok(bytes)=>{if bytes.len()!=33 || bytes[0]!=1{return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin publication is incomplete"));}Some(bytes)},Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    serde_json::to_vec(&(marker,crate::reference_index::stamp(&root.join(".retained-v1/pins"))?)).map_err(io::Error::other)
}
#[derive(Clone)]
pub struct PinEvidence {epoch:Vec<u8>,names:std::collections::BTreeSet<String>,pins:std::collections::BTreeMap<String,std::collections::BTreeSet<[u8;32]>>,seen:Option<Seen>}
/// The ledger files an audit has read, each as it was.
type Identity=(u64,u64,i64,i64,u64);
type Seen=std::collections::BTreeMap<std::ffi::OsString,Identity>;
fn ledger_file(entry:&Path)->std::ffi::OsString{entry.file_name().unwrap_or_default().to_owned()}
/// Changes whenever the ledger is written or replaced. None: it is gone.
fn ledger_identity(entry:&Path)->io::Result<Option<Identity>>{
    #[cfg(unix)]
    {use std::os::unix::fs::MetadataExt;match fs::symlink_metadata(entry){Ok(m)=>Ok(Some((m.dev(),m.ino(),m.ctime(),m.ctime_nsec(),m.len()))),Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e)}}
    // none to compare: every catch-up reads every ledger
    #[cfg(not(unix))]
    {let _=entry;Ok(None)}
}
impl PinEvidence {
    pub(crate) fn covers(&self,name:&str)->bool{self.names.contains(name)}
    /// Under the mutation lock, before deciding by it: every ledger written or
    /// replaced since the audit read it is read now, so the evidence holds all
    /// there is pinned. One removed since only makes it keep more. Returns the
    /// bytes read.
    pub(crate) fn catch_up(&mut self,root:&Path,pace:&mut dyn FnMut(usize))->io::Result<usize>{
        let now=pin_epoch(root)?;
        if now==self.epoch || self.seen.is_none(){return Ok(0);}
        let mut audit=PinAudit{pin_bytes:self.pins.iter().map(|(n,d)|n.len()+128+d.len()*64).sum(),epoch:now,names:std::mem::take(&mut self.names),pins:std::mem::take(&mut self.pins),entries:None,seen:self.seen.take()};
        let mut bytes=0usize;
        let read=(||->io::Result<()>{
            let entries=match crate::nofollow::read_dir(checked(root,".retained-v1/pins")?){Ok(e)=>e,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
            for entry in entries {
                let path=entry?.path();
                let identity=ledger_identity(&path)?;
                if identity.is_some() && audit.seen.as_ref().and_then(|s|s.get(&ledger_file(&path)))==identity.as_ref(){continue;}
                bytes=bytes.saturating_add(audit.ledger(root,&path,pace)?);
            }
            Ok(())
        })();
        // a failed catch-up leaves the old epoch, so nothing is decided by it
        if read.is_ok(){self.epoch=audit.epoch;}
        self.names=audit.names;self.pins=audit.pins;self.seen=audit.seen;
        read.map(|()|bytes)
    }
    pub fn pinned(&self,root:&Path,name:&str,digest:&[u8;32])->io::Result<bool>{
        if !self.names.contains(name){return Err(io::Error::new(io::ErrorKind::WouldBlock,"name not covered by independent pin audit"));}
        if pin_epoch(root)?!=self.epoch{return Err(io::Error::new(io::ErrorKind::WouldBlock,"authoritative pin ledgers changed during audit"));}
        Ok(self.pins.get(name).is_some_and(|pins|pins.contains(digest)))
    }
}
/// Destructive decisions verify actual ledgers independently of the accelerator.
/// Call outside hot mutation locks, then recheck the generation while locked.
/// In-memory resumable independent audit. Restart discards progress and begins
/// from authoritative files; no unsigned disk cache supplies negative evidence.
#[cfg(all(target_os="linux",target_pointer_width="64"))]
struct PinCursor {directory:PathBuf,reader:rustix::fs::Dir,cookie:i64,device:u64,inode:u64}
#[cfg(all(target_os="linux",target_pointer_width="64"))]
impl PinCursor {
    fn open(directory:&Path)->io::Result<Self>{use std::os::unix::fs::MetadataExt;let file=crate::nofollow::open_dir(directory)?;let metadata=file.metadata()?;Ok(Self{directory:directory.into(),reader:rustix::fs::Dir::read_from(&file).map_err(io::Error::from)?,cookie:0,device:metadata.dev(),inode:metadata.ino()})}
    fn next(&mut self)->Option<io::Result<PathBuf>>{use std::os::unix::ffi::OsStrExt;loop{let entry=match self.reader.read()?{Ok(entry)=>entry,Err(error)=>return Some(Err(error.into()))};self.cookie=entry.offset();let name=entry.file_name().to_bytes();if name==b"."||name==b".."{continue;}return Some(Ok(self.directory.join(std::ffi::OsStr::from_bytes(name))));}}
}
#[cfg(not(all(target_os="linux",target_pointer_width="64")))]
struct PinCursor(crate::nofollow::ReadDir);
#[cfg(not(all(target_os="linux",target_pointer_width="64")))]
impl PinCursor{fn open(directory:&Path)->io::Result<Self>{crate::nofollow::read_dir(directory).map(Self)}fn next(&mut self)->Option<io::Result<PathBuf>>{self.0.next().map(|entry|entry.map(|entry|entry.path()))}}
/// Caller must authenticate this checkpoint before resuming a destructive audit.
/// Opaque directory cookies are usable only with the same source inode/epoch.
#[derive(serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinAuditCheckpoint {epoch:Vec<u8>,names_hash:[u8;32],pins:std::collections::BTreeMap<String,std::collections::BTreeSet<[u8;32]>>,cursor:Option<(u64,u64,i64)>}
fn pin_names_hash(names:&std::collections::BTreeSet<String>)->[u8;32]{let mut hash=blake3::Hasher::new();for name in names{hash.update(&(name.len() as u64).to_le_bytes());hash.update(name.as_bytes());}*hash.finalize().as_bytes()}
static AUDIT_READER:std::sync::Mutex<()>=std::sync::Mutex::new(());
pub struct PinAudit {pin_bytes:usize,epoch:Vec<u8>,names:std::collections::BTreeSet<String>,pins:std::collections::BTreeMap<String,std::collections::BTreeSet<[u8;32]>>,entries:Option<PinCursor>,seen:Option<Seen>}
impl PinAudit {
    pub fn begin(root:&Path,names:std::collections::BTreeSet<String>)->io::Result<Self>{
        let epoch=pin_epoch(root)?;
        let entries=if names.is_empty(){None}else{match PinCursor::open(&checked(root,".retained-v1/pins")?){Ok(entries)=>Some(entries),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)}};
        Ok(Self{pin_bytes:0,epoch,names,pins:Default::default(),entries,seen:None})
    }
    #[cfg(all(target_os="linux",target_pointer_width="64"))]
    pub fn checkpoint(&self)->io::Result<PinAuditCheckpoint>{Ok(PinAuditCheckpoint{epoch:self.epoch.clone(),names_hash:pin_names_hash(&self.names),pins:self.pins.clone(),cursor:self.entries.as_ref().map(|cursor|(cursor.device,cursor.inode,cursor.cookie))})}
    #[cfg(not(all(target_os="linux",target_pointer_width="64")))]
    pub fn checkpoint(&self)->io::Result<PinAuditCheckpoint>{Err(io::Error::new(io::ErrorKind::Unsupported,"durable pin audit requires64-bit Linux directory cookies"))}
    /// Only a root-authenticated checkpoint over an immutable held source may
    /// resume here. Unsigned local caches must begin a fresh independent audit.
    #[cfg(all(target_os="linux",target_pointer_width="64"))]
    pub fn resume_authenticated(root:&Path,names:&std::collections::BTreeSet<String>,checkpoint:PinAuditCheckpoint)->io::Result<Self>{
        if checkpoint.epoch!=pin_epoch(root)? || checkpoint.names_hash!=pin_names_hash(names){return Err(io::Error::new(io::ErrorKind::InvalidData,"pin checkpoint source or scope changed"));}
        let mut audit=Self::begin(root,names.clone())?;
        match checkpoint.cursor{Some((device,inode,cookie))=>{let cursor=audit.entries.as_mut().ok_or_else(||io::Error::other("pin checkpoint source disappeared"))?;if (cursor.device,cursor.inode)!=(device,inode){return Err(io::Error::other("pin checkpoint source inode changed"));}cursor.reader.seek(cookie).map_err(io::Error::from)?;cursor.cookie=cookie;},None=>audit.entries=None}
        for(name,digests)in checkpoint.pins{if !names.contains(&name){return Err(io::Error::other("pin checkpoint evidence outside audited scope"));}for digest in digests{audit.remember(name.clone(),digest)?;}}Ok(audit)
    }
    #[cfg(not(all(target_os="linux",target_pointer_width="64")))]
    pub fn resume_authenticated(_root:&Path,_names:&std::collections::BTreeSet<String>,_checkpoint:PinAuditCheckpoint)->io::Result<Self>{Err(io::Error::new(io::ErrorKind::Unsupported,"durable pin audit requires64-bit Linux directory cookies"))}
    fn remember(&mut self,name:String,digest:[u8;32])->io::Result<()>{
        let existing=self.pins.get(&name);if existing.is_some_and(|pins|pins.contains(&digest)){return Ok(());}
        let charge=64usize.saturating_add(if existing.is_none(){name.len()+128}else{0});
        if charge>16*1024*1024usize-self.pin_bytes{return Err(io::Error::new(io::ErrorKind::OutOfMemory,"independent pin evidence exceeds16MiB budget"));}
        self.pin_bytes+=charge;self.pins.entry(name).or_default().insert(digest);Ok(())
    }
    /// What one ledger pins of the names audited; the bytes read.
    fn ledger(&mut self,root:&Path,entry:&Path,pace:&mut dyn FnMut(usize))->io::Result<usize>{
        // noted before the read: one replaced meanwhile is read again
        let identity=if self.seen.is_some(){ledger_identity(entry)?}else{None};
        // Only one background source-ledger buffer/parser is resident in
        // this process, even when many disks reconcile concurrently.
        let _reader=AUDIT_READER.lock().unwrap_or_else(|e|e.into_inner());
        let Some(stored)=crate::pin_ledger::open(root,entry)? else{return Ok(0)};
        let mut read=0usize;
        if self.names.contains(stored.name()){let digest=hex::decode(stored.digest()).map_err(io::Error::other)?.try_into().map_err(|_|io::Error::other("invalid pin digest"))?;self.remember(stored.name().to_string(),digest)?;}
        // few names: a lookup each; many: one pass over the ledger
        if stored.count().is_some_and(|n|(self.names.len() as u64).saturating_mul(64)<=n.max(64)) {
            let names:Vec<String>=self.names.iter().cloned().collect();
            for name in names {for digest in stored.lookup_paced(&name,&mut |n|{read+=n;pace(n)})?{if stored.name()!=name || hex::encode(digest)!=stored.digest(){self.remember(name.clone(),digest)?;}}}
        } else {
            let mut found=Vec::new();
            stored.each_paced(&mut |d|{if self.names.contains(&d.0){found.push((d.0,d.1));}Ok(())},&mut |n|{read+=n;pace(n)})?;
            for (name,digest) in found{self.remember(name,digest)?;}
        }
        if let (Some(seen),Some(identity))=(&mut self.seen,identity){seen.insert(ledger_file(entry),identity);}
        Ok(read)
    }
    /// At most eight ledgers /4MiB per slice (one existing bounded ledger may
    /// exceed the byte target). Every completed slice checks publication epoch,
    /// unless the audit follows the ledgers (`begin_following`).
    pub fn advance(&mut self,root:&Path,pace:&mut dyn FnMut(usize))->io::Result<bool>{
        let strict=self.seen.is_none();
        if strict && pin_epoch(root)?!=self.epoch{return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin ledger generation changed during audit"));}
        let mut bytes=0usize;
        for _ in 0..8 {
            let next=self.entries.as_mut().and_then(|entries|entries.next());
            let Some(entry)=next else{self.entries=None;break;};
            bytes=bytes.saturating_add(self.ledger(root,&entry?,pace)?);
            if bytes>=4*1024*1024{break;}
        }
        if strict && pin_epoch(root)?!=self.epoch{return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin ledger generation changed during audit"));}
        Ok(self.entries.is_none())
    }
    pub fn finish(self)->io::Result<PinEvidence>{if self.entries.is_some(){return Err(io::Error::new(io::ErrorKind::WouldBlock,"independent pin audit incomplete"));}Ok(PinEvidence{epoch:self.epoch,names:self.names,pins:self.pins,seen:self.seen})}
    /// An audit that saves do not start again: it notes what it has read, and
    /// `PinEvidence::catch_up` reads what was written since.
    pub fn begin_following(root:&Path,names:std::collections::BTreeSet<String>)->io::Result<Self>{
        let mut audit=Self::begin(root,names)?;audit.seen=Some(Default::default());Ok(audit)
    }
}
pub fn audit_pins(root:&Path,names:&std::collections::BTreeSet<String>,pace:&mut dyn FnMut(usize))->io::Result<PinEvidence>{
    let mut audit=PinAudit::begin(root,names.clone())?;while !audit.advance(root,pace)?{}audit.finish()
}

pub fn read_metadata_paced(path:&Path,pace:&mut dyn FnMut(usize))->io::Result<Vec<u8>>{
    let mut file=crate::nofollow::open(path)?;if file.metadata()?.len()>64*1024*1024{return Err(io::Error::new(io::ErrorKind::InvalidData,"metadata exceeds 64 MiB recovery budget"));}
    let mut out=Vec::new();let mut chunk=[0u8;64*1024];loop{let n=file.read(&mut chunk)?;if n==0{break;}
    if out.len()+n>64*1024*1024{return Err(io::Error::new(io::ErrorKind::InvalidData,"metadata grew past recovery budget"));}out.extend_from_slice(&chunk[..n]);pace(n);}Ok(out)
}
pub fn pinned(root: &Path, name: &str, digest: &[u8; 32]) -> io::Result<bool> {
    audit_pins(root,&std::collections::BTreeSet::from([name.to_string()]),&mut |_|{})?.pinned(root,name,digest)
}

fn index_ledger(root:&Path,key:&str,ledger:&crate::pin_ledger::Ledger)->io::Result<()> {
    let pages=crate::pin_ledger::pages_dir(root,key).join(&ledger.generation);
    let stored=crate::pin_ledger::Stored::Paged{ledger:ledger.clone(),pages,manifest_digest:String::new()};
    let mut index=crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(root),true)?;
    index_stored(&mut index,key,&stored)
}
/// One ledger's reverse references, streamed from the ledger itself.
pub(crate) fn index_stored(index:&mut crate::reference_index::ReferenceIndex,key:&str,stored:&crate::pin_ledger::Stored)->io::Result<()> {
    let owner=crate::retention_rpc::namespace(stored.name());
    index.replace_streamed(key,&owner,&mut |f|{f(stored.name())?;let mut last=String::new();stored.each(&mut |d|{if d.0!=last{f(&d.0)?;last=d.0;}Ok(())})})
}
fn finish_pin_index(root:&Path)->io::Result<()> {
    crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(root),true)?.mark_current(&root.join(".retained-v1/pins"))?;
    pin_generation(root,true)
}
/// A missing/corrupt or stale index is rebuilt from authoritative ledgers under
/// the mutation lock. All rebuilt rows share one durable SQLite transaction.
pub(crate) fn bootstrap_pin_index(root:&Path)->io::Result<()> {
    use crate::reference_index::{ReferenceIndex,path};
    // The index is a cache: the first open of a disk in each process rebuilds
    // it from the authoritative ledgers, whatever it held before.
    static REBUILT:std::sync::Mutex<std::collections::BTreeSet<PathBuf>>=std::sync::Mutex::new(std::collections::BTreeSet::new());
    let first=!REBUILT.lock().unwrap_or_else(|e|e.into_inner()).contains(root);
    if first {crate::pin_ledger::migrate(root,None)?;}
    let file=path(root);
    // an unreadable cache is started again
    let mut index=match ReferenceIndex::open(&file,true){Ok(index)=>index,Err(_)=>{crate::nofollow::remove_file(file.join("root"))?;ReferenceIndex::open(&file,true)?}};
    let directory=root.join(".retained-v1/pins");if !first && index.current(&directory)? && read_bounded(root.join(".retained-v1/pin-generation")).is_ok_and(|bytes|bytes.len()==33&&bytes[0]==1){return Ok(());}
    index.begin_rebuild()?;
    let entries=match crate::nofollow::read_dir(&directory){Ok(v)=>Some(v),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    if let Some(entries)=entries {for entry in entries {let entry=entry?;let Some(stored)=crate::pin_ledger::open(root,&entry.path())? else{continue};index_stored(&mut index,&entry.file_name().to_string_lossy(),&stored)?;}}
    index.finish_rebuild(&directory)?;pin_generation(root,true)?;
    REBUILT.lock().unwrap_or_else(|e|e.into_inner()).insert(root.to_path_buf());
    Ok(())
}
/// Incremental repair of a stale reconstructible index. The active index is
/// replaced only after all authoritative sources match the starting generation.
/// Call under the disk mutation lock. Interrupted scratch state is disposable.
pub(crate) fn reconcile_pin_index(root:&Path)->io::Result<bool>{
    use crate::reference_index::{ReferenceIndex,path};
    struct Rebuild {source:Vec<u8>,entries:Option<crate::nofollow::ReadDir>}
    static JOBS:std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeMap<PathBuf,Rebuild>>>=std::sync::OnceLock::new();
    let directory=root.join(".retained-v1/pins");let active=path(root);
    let marker=match read_bounded(root.join(".retained-v1/pin-generation")){Ok(bytes)=>Some(bytes),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    if marker.as_ref().is_some_and(|m|m.len()==33&&m[0]==1) && ReferenceIndex::open(&active,false).and_then(|i|i.current(&directory)).unwrap_or(false){return Ok(true);}
    let source=serde_json::to_vec(&(crate::reference_index::stamp(&directory)?,marker)).map_err(io::Error::other)?;
    let mut jobs=JOBS.get_or_init(||std::sync::Mutex::new(Default::default())).lock().unwrap_or_else(|e|e.into_inner());
    jobs.retain(|root,_|root.exists());let mut job=jobs.remove(root);
    if job.as_ref().is_some_and(|j|j.source!=source){job=None;}
    let mut job=match job{Some(job)=>job,None=>{
        if jobs.len()>=32{return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin index rebuild queue full"));}
        crate::reference_index::discard_next(&active)?;
        let entries=match crate::nofollow::read_dir(&directory){Ok(entries)=>Some(entries),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
        Rebuild{source,entries}
    }};
    let mut index=ReferenceIndex::open_next(&active)?;index.begin_batch()?;let mut bytes=0usize;
    for _ in 0..8{let Some(entry)=job.entries.as_mut().and_then(|entries|entries.next())else{job.entries=None;break};let entry=entry?;
        let _reader=AUDIT_READER.lock().unwrap_or_else(|e|e.into_inner());let Some(stored)=crate::pin_ledger::open(root,&entry.path())? else{continue};
        bytes=bytes.saturating_add(stored.weight() as usize);index_stored(&mut index,&entry.file_name().to_string_lossy(),&stored)?;if bytes>=4*1024*1024{break;}
    }
    index.commit_batch()?;
    if job.entries.is_some(){jobs.insert(root.to_path_buf(),job);return Ok(false);}
    let marker=match read_bounded(root.join(".retained-v1/pin-generation")){Ok(bytes)=>Some(bytes),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    if serde_json::to_vec(&(crate::reference_index::stamp(&directory)?,marker)).map_err(io::Error::other)?!=job.source{return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin sources changed before index publication"));}
    index.mark_current(&directory)?;drop(index);crate::reference_index::publish_next(&active)?;pin_generation(root,true)?;Ok(true)
}
pub(crate) fn remove_pin_index(root:&Path,ledger:&str,previous_stamp:&[u8])->io::Result<()> {
    let mut index=crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(root),true)?;
    let current=index.matches_stamp(previous_stamp)?;
    let ledger=Path::new(ledger).file_name().ok_or_else(||io::Error::other("invalid pin ledger"))?.to_string_lossy();index.remove(&ledger)?;
    if current{index.mark_current(&root.join(".retained-v1/pins"))?;}Ok(())
}

pub fn pins_for_name(root: &Path, name: &str) -> io::Result<Vec<[u8; 32]>> {
    let directory=checked(root,&format!("{DIRECTORY}/pins"))?;
    // the index streams the ledgers naming it, each read as it comes; an
    // index that fails (not a ledger) falls back to the independent audit
    let mut out=Vec::new();let mut ledger_error=None;
    let indexed=crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(root),false).and_then(|index|{
        if !index.current(&directory)?{return Ok(false);}
        index.each_reference(name,&mut |ledger|{
            match crate::pin_ledger::open(root,&directory.join(ledger)).and_then(|stored|match stored{Some(stored)=>stored.lookup(name),None=>Ok(Vec::new())}){
                Ok(digests)=>{out.extend(digests);Ok(true)},
                Err(e)=>{ledger_error=Some(e);Ok(false)},
            }
        })?;Ok(true)
    }).unwrap_or(false);
    if let Some(e)=ledger_error{return Err(e);}
    if !indexed {
        static RECONCILING:std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeMap<(PathBuf,String),PinAudit>>>=std::sync::OnceLock::new();
        let mut jobs=RECONCILING.get_or_init(||std::sync::Mutex::new(Default::default())).lock().unwrap_or_else(|e|e.into_inner());
        jobs.retain(|(root,_),_|root.exists());let key=(root.to_path_buf(),name.to_string());
        let mut job=match jobs.remove(&key){Some(job)=>job,None=>{if jobs.len()>=32{return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin reconciliation queue full"));}PinAudit::begin(root,std::collections::BTreeSet::from([name.to_string()]))?}};
        if !job.advance(root,&mut |_|{})?{jobs.insert(key,job);return Err(io::Error::new(io::ErrorKind::WouldBlock,"independent pin lookup reconciliation pending"));}
        return Ok(job.finish()?.pins.remove(name).unwrap_or_default().into_iter().collect());
    }
    out.sort(); out.dedup(); Ok(out)
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Version {
    pub name: String,
    pub digest: String,
    pub bytes: u64,
}

// The archive is private to the storage implementation. Refuse pre-existing
// symlink paths rather than following them out of its directory. This does
// not defend against a privileged process racing filesystem mutations.
pub(crate) fn checked(root: &Path, relative: &str) -> io::Result<PathBuf> {
    if relative.starts_with('/') || relative.contains(['\\','\0']) || relative.split('/').any(|part|part=="." || part=="..") {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied,"retention path escapes its registered root"));
    }
    let mut path = root.to_path_buf();
    for component in std::iter::once("").chain(relative.split('/')) {
        if !component.is_empty() { path.push(component); }
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "symlink in retained storage path")),
            Ok(_) => {},
            Err(e) if e.kind() == io::ErrorKind::NotFound => {},
            Err(e) => return Err(e),
        }
    }
    Ok(path)
}

fn step(faults: Option<&Faults>) -> io::Result<()> {
    faults.map_or(Ok(()), Faults::step)
}

pub(crate) fn sync_parents(root: &Path, path: &Path) -> io::Result<()> {
    for parent in path.ancestors() {
        crate::boxes::sync_dir(parent)?;
        if parent == root { break; }
    }
    Ok(())
}

thread_local! {static CAPTURE_PACER:std::cell::RefCell<Option<crate::retention_lifecycle::ReadPacer>>=const {std::cell::RefCell::new(None)};}
pub(crate) fn paced_capture<T>(operation:impl FnOnce()->io::Result<T>)->io::Result<T>{
    struct Reset;impl Drop for Reset{fn drop(&mut self){CAPTURE_PACER.with(|p|*p.borrow_mut()=None);}}
    CAPTURE_PACER.with(|p|*p.borrow_mut()=Some(crate::retention_lifecycle::ReadPacer::new(10*1024*1024)));let _reset=Reset;operation()
}
pub(crate) fn digest_file(path: &Path) -> io::Result<String> {digest_file_paced(path,&mut |n|CAPTURE_PACER.with(|p|if let Some(pacer)=p.borrow_mut().as_mut(){pacer.charge(n)}))}
pub(crate) fn digest_file_paced(path:&Path,pace:&mut dyn FnMut(usize))->io::Result<String> {
    let mut f = crate::nofollow::open(path)?;
    let mut hash = blake3::Hasher::new();
    let mut buf = [0; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        hash.update(&buf[..n]);
        pace(n);
    }
    Ok(hash.finalize().to_hex().to_string())
}

fn reference(root: &Path, name: &str, digest: &str, object: &Path, faults: Option<&Faults>) -> io::Result<()> {
    let key = blake3::hash(name.as_bytes()).to_hex();
    let dir = format!("{DIRECTORY}/names/{key}");
    let mapping = format!("{dir}/name");
    match read_bounded(checked(root, &mapping)?) {
        Ok(bytes) if bytes == name.as_bytes() => {},
        Ok(_) => return Err(io::Error::new(io::ErrorKind::InvalidData, "retained name collision or corruption")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => atomic_write(root, &mapping, name.as_bytes(), faults)?,
        Err(e) => return Err(e),
    }
    let target = checked(root, &format!("{dir}/{digest}"))?;
    step(faults)?;
    match fs::hard_link(object, &target) {
        Ok(()) => crate::note_change(&target),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if digest_file(&target)? != digest {
                if digest_file(object)? != digest {return Err(io::Error::new(io::ErrorKind::InvalidData,"replacement archive does not match retained digest"));}
                // Reattach the same immutable digest to verified restored bytes.
                publish(root,&format!("{dir}/{digest}"),object,faults)?;
            }
        },
        Err(e) => return Err(e),
    }
    sync_parents(root, target.parent().unwrap())?;
    step(faults)
}

/// An idempotent publication needs one integrity read, not six. Metadata is
/// only an identity shortcut: the shared inode is still hashed on every call.
pub(crate) fn captured_unchanged(root:&Path,name:&str,bytes:&[u8])->io::Result<bool> {
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        let digest=blake3::hash(bytes).to_hex().to_string();
        let object=checked(root,&format!("{DIRECTORY}/objects/{digest}"))?;
        let retained=checked(root,&format!("{DIRECTORY}/names/{}/{digest}",blake3::hash(name.as_bytes()).to_hex()))?;
        let mut identity=None;
        for path in [&object,&retained,&root.join(name)] {
            let m=match fs::metadata(path){Ok(m)=>m,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(false),Err(e)=>return Err(e)};
            let current=(m.dev(),m.ino());
            if !m.is_file() || m.len()!=bytes.len() as u64 || identity.is_some_and(|old|old!=current){return Ok(false);}
            identity=Some(current);
        }
        Ok(digest_file(&object)?==digest)
    }
    #[cfg(not(unix))] {let _=(root,name,bytes);Ok(false)}
}

pub(crate) fn capture(root: &Path, name: &str, bytes: &[u8], faults: Option<&Faults>) -> io::Result<PathBuf> {
    let digest = blake3::hash(bytes).to_hex().to_string();
    let relative = format!("{DIRECTORY}/objects/{digest}");
    let object = checked(root, &relative)?;
    if crate::nofollow::exists(&object)? {
        if digest_file(&object)? != digest {
            // The path derives from these exact bytes, so this can repair only
            // that content-addressed obligation, never replace it with new data.
            atomic_write(root,&relative,bytes,faults)?;
            sync_parents(root,object.parent().unwrap())?;
        }
    } else {
        atomic_write(root, &relative, bytes, faults)?;
        sync_parents(root, object.parent().unwrap())?;
    }
    reference(root, name, &digest, &object, faults)?;
    Ok(object)
}

// Bootstrap old stores without copying payloads. This also makes a legacy
// value safe before an overwrite/delete; a failed capture refuses mutation.
pub(crate) fn capture_existing(root: &Path, name: &str, faults: Option<&Faults>) -> io::Result<()> {
    let source = root.join(name);
    if !crate::nofollow::exists(&source)? { return Ok(()); }
    let digest = digest_file(&source)?;
    let object = checked(root, &format!("{DIRECTORY}/objects/{digest}"))?;
    fs::create_dir_all(object.parent().unwrap())?;
    crate::boxes::sync_file(&source)?;
    step(faults)?;
    match fs::hard_link(&source, &object) {
        Ok(()) => crate::note_change(&object),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if digest_file(&object)? != digest {
                let bytes=read_bounded(&source)?;
                if blake3::hash(&bytes).to_hex().as_str()!=digest {return Err(io::Error::new(io::ErrorKind::InvalidData,"live source changed during verified archive restoration"));}
                atomic_write(root,&format!("{DIRECTORY}/objects/{digest}"),&bytes,faults)?;
            }
        },
        Err(e) => return Err(e),
    }
    sync_parents(root, object.parent().unwrap())?;
    reference(root, name, &digest, &object, faults)
}

pub(crate) fn publish(root: &Path, name: &str, object: &Path, faults: Option<&Faults>) -> io::Result<()> {
    let dest = root.join(name);
    fs::create_dir_all(dest.parent().unwrap())?;
    fs::create_dir_all(root.join("tmp"))?;
    let nonce = crate::crypto::random_bytes::<16>().map_err(|_| io::Error::other("no randomness"))?;
    let tmp = root.join("tmp").join(hex::encode(nonce));
    step(faults)?;
    fs::hard_link(object, &tmp)?;
    crate::note_change(&tmp);
    step(faults)?;
    fs::rename(&tmp, &dest)?;
    crate::note_change(&dest);
    // POSIX rename is a no-op when both names already link the same inode
    // (an idempotent put). Remove that remaining temporary alias explicitly.
    match crate::nofollow::remove_file(&tmp) {
        Ok(()) => {},
        Err(e) if e.kind() == io::ErrorKind::NotFound => {},
        Err(e) => return Err(e),
    }
    sync_parents(root, dest.parent().unwrap())?;
    step(faults)
}

/// Enumerate one name without traversing unrelated retained histories.
pub(crate) fn versions_for_name(root: &Path, name: &str) -> io::Result<Vec<Version>> {
    let dir = checked(root, &format!("{DIRECTORY}/names/{}", blake3::hash(name.as_bytes()).to_hex()))?;
    let mapped = match read_bounded(dir.join("name")) { Ok(v) => v, Err(e) if e.kind()==io::ErrorKind::NotFound => return Ok(vec![]), Err(e)=>return Err(e) };
    if mapped != name.as_bytes() { return Err(io::Error::new(io::ErrorKind::InvalidData,"retained name mismatch")); }
    let mut out=Vec::new();
    for entry in crate::nofollow::read_dir(dir)? {
        let entry=entry?;let digest=entry.file_name().to_string_lossy().into_owned();
        if digest=="name" {continue;}
        if !entry.file_type()?.is_file() || digest.len()!=64 || !digest.bytes().all(|b|b.is_ascii_hexdigit()) {return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid retained version"));}
        if out.len().saturating_add(1).saturating_mul(name.len()+192)>16*1024*1024{return Err(io::Error::new(io::ErrorKind::OutOfMemory,"retained name history exceeds 16 MiB budget"));}
        out.push(Version{name:name.into(),digest,bytes:entry.metadata()?.len()});
    }
    out.sort_by(|a,b|a.digest.cmp(&b.digest));Ok(out)
}

/// Remove only an unreferenced canonical object, under the authority mutation
/// lock. Retained names are checked too: a repaired canonical inode may differ
/// from an older corrupt name link, and remains its recovery fallback.
#[cfg(target_os="linux")]
struct Sweep {epoch:(u64,u64,u64),pass:u64,entries:Option<crate::nofollow::ReadDir>}
#[cfg(target_os="linux")]
thread_local!{static SWEEPS:std::cell::RefCell<std::collections::BTreeMap<(PathBuf,String),Sweep>>=Default::default();}
/// Audits left open for digests no longer in hand are dropped, so they do not
/// use up the places of those that are.
pub(crate) fn keep_sweeps(root:&Path,digests:&std::collections::BTreeSet<String>) {
    #[cfg(target_os="linux")]
    SWEEPS.with(|sweeps|sweeps.borrow_mut().retain(|(of,digest),_|of!=root || digests.contains(digest)));
    #[cfg(not(target_os="linux"))]
    let _=(root,digests);
}
pub(crate) fn collect_object(root:&Path,digest:&str)->io::Result<()> {
    if digest.len()!=64 || !digest.bytes().all(|b|b.is_ascii_hexdigit()){return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid canonical digest"));}
    let object=checked(root,&format!("{DIRECTORY}/objects/{digest}"))?;
    let metadata=match fs::metadata(&object){Ok(m)=>m,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
    #[cfg(unix)] { use std::os::unix::fs::MetadataExt; if metadata.nlink()>1{return Ok(());} }
    #[cfg(not(unix))] {let _=metadata;return Ok(());}
    #[cfg(target_os="linux")]
    {
        // A sweep also waits for a full accounting pass begun after it started:
        // the store notes its own captures, the pass catches any other alias.
        let epoch=crate::usage_index::capture_epoch(root,digest)?;let key=(root.to_path_buf(),digest.to_string());
        let done=SWEEPS.with(|sweeps|->io::Result<bool>{let mut sweeps=sweeps.borrow_mut();
            if sweeps.get(&key).is_some_and(|s|s.epoch!=epoch){sweeps.remove(&key);return Err(io::Error::new(io::ErrorKind::WouldBlock,"capture changed during canonical reference audit"));}
            if !sweeps.contains_key(&key){if sweeps.len()>=32{return Err(io::Error::new(io::ErrorKind::OutOfMemory,"canonical audit job limit reached"));}
                let pass=crate::usage_index::passes(root)?;
                match crate::nofollow::read_dir(checked(root,&format!("{DIRECTORY}/names"))?){Ok(entries)=>{sweeps.insert(key.clone(),Sweep{epoch,pass,entries:Some(entries)});},Err(e) if e.kind()==io::ErrorKind::NotFound=>{sweeps.insert(key.clone(),Sweep{epoch,pass,entries:None});},Err(e)=>return Err(e)}
            }
            let sweep=sweeps.get_mut(&key).unwrap();
            if let Some(entries)=sweep.entries.as_mut() {
                let mut finished=false;let mut found=false;
                for _ in 0..256 {match entries.next(){Some(entry)=>{if crate::nofollow::exists(entry?.path().join(digest))?{found=true;break;}},None=>{finished=true;break;}}}
                if found{sweeps.remove(&key);return Ok(false);}
                if !finished{return Err(io::Error::new(io::ErrorKind::WouldBlock,"canonical reference audit pending"));}
                sweep.entries=None;
            }
            let target=sweep.pass+2;
            if crate::usage_index::drive(root,target,4096)?<target {return Err(io::Error::new(io::ErrorKind::WouldBlock,"canonical reference audit waits for an accounting pass"));}
            sweeps.remove(&key);Ok(true)
        })?;
        if !done{return Ok(());}
        if crate::usage_index::capture_epoch(root,digest)?!=epoch{return Err(io::Error::new(io::ErrorKind::WouldBlock,"capture changed before canonical collection"));}
    }
    #[cfg(not(target_os="linux"))]
    {return Err(io::Error::new(io::ErrorKind::Unsupported,"canonical negative proof requires the accounting index"));}
    crate::nofollow::remove_file(&object)?;sync_parents(root,object.parent().unwrap())
}

// Read-only recovery operations, usable with DirStore::reading on a disk
// copy. These return encrypted storage blobs, not a complete file restore.
pub(crate) fn visit_versions(root:&Path,visitor:&mut dyn FnMut(Version)->io::Result<()>)->io::Result<()> {
    let dirs = match crate::nofollow::read_dir(checked(root, &format!("{DIRECTORY}/names"))?) {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for dir in dirs {
        let dir = dir?;
        if !dir.file_type()?.is_dir() { return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid retained name directory")); }
        let name = match read_string(dir.path().join("name")) {
            Ok(name) => name,
            // A crash can create the directory before committing its name.
            // No version link can have been committed before that name.
            Err(e) if e.kind() == io::ErrorKind::NotFound && crate::nofollow::read_dir(dir.path())?.next().is_none() => continue,
            Err(e) => return Err(e),
        };
        if dir.file_name() != blake3::hash(name.as_bytes()).to_hex().as_str() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "retained name is corrupt"));
        }
        for entry in crate::nofollow::read_dir(dir.path())? {
            let entry = entry?;
            if !entry.file_type()?.is_file() { return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid retained value")); }
            let digest = entry.file_name().to_string_lossy().into_owned();
            if digest == "name" { continue; }
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid retained digest"));
            }
            visitor(Version { name: name.clone(), digest, bytes: entry.metadata()?.len() })?;
        }
    }
    Ok(())
}

pub(crate) fn versions(root:&Path)->io::Result<Vec<Version>> {
    let mut out=Vec::new();let mut bytes=0usize;visit_versions(root,&mut |version|{bytes=bytes.saturating_add(version.name.len()+version.digest.len()+128);if bytes>16*1024*1024{return Err(io::Error::new(io::ErrorKind::OutOfMemory,"retained inventory exceeds 16 MiB budget; use streaming visitor"));}out.push(version);Ok(())})?;
    out.sort_by(|a,b|(&a.name,&a.digest).cmp(&(&b.name,&b.digest)));Ok(out)
}

pub(crate) fn read(root: &Path, name: &str, digest: &str) -> io::Result<Vec<u8>> {read_limited(root,name,digest,80*1024*1024)}
// where `name`'s kept versions are, once its own record of its name agrees
fn version_folder(root:&Path,name:&str,digest:&str)->io::Result<PathBuf> {
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid retained digest"));
    }
    let key = blake3::hash(name.as_bytes()).to_hex();
    let base = checked(root, &format!("{DIRECTORY}/names/{key}"))?;
    checked(root, &format!("{DIRECTORY}/names/{key}/name"))?;
    checked(root, &format!("{DIRECTORY}/names/{key}/{digest}"))?;
    if read_bounded(base.join("name"))? != name.as_bytes() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "retained name is corrupt"));
    }
    Ok(base)
}
/// Whether `read` would give the version back, without holding it
pub(crate) fn check(root:&Path,name:&str,digest:&str)->io::Result<()> {
    let base=version_folder(root,name,digest)?;
    if digest_file(&base.join(digest))?==digest || digest_file(&checked(root,&format!("{DIRECTORY}/objects/{digest}"))?)?==digest {return Ok(());}
    Err(io::Error::new(io::ErrorKind::InvalidData,"retained version is corrupt"))
}
pub(crate) fn read_limited(root: &Path, name: &str, digest: &str,limit:u64) -> io::Result<Vec<u8>> {
    let base=version_folder(root,name,digest)?;
    let bytes = crate::boxes::read_blob(&base.join(digest),limit)?;
    if blake3::hash(&bytes).to_hex().as_str() == digest {return Ok(bytes);}
    // Another alias may already have repaired the shared content-addressed
    // object. Read-only recovery can use it without rewriting this reference.
    let bytes=crate::boxes::read_blob(&checked(root,&format!("{DIRECTORY}/objects/{digest}"))?,limit)?;
    if blake3::hash(&bytes).to_hex().as_str()!=digest {return Err(io::Error::new(io::ErrorKind::InvalidData,"retained value is corrupt"));}
    Ok(bytes)
}

fn admit_shared_certificate(store:&DirStore,name:&str,bytes:&[u8])->io::Result<()> {
    let bad=|s:&str|io::Error::new(io::ErrorKind::PermissionDenied,s);
    let mut certificate:crate::shared_recovery::Certificate=serde_json::from_slice(bytes).map_err(io::Error::other)?;
    if certificate.name().map_err(io::Error::other)?!=name {return Err(bad("shared certificate digest mismatch"));}
    let namespace_prefix=certificate.namespace.clone();
    certificate.load(&list_fetch(store,&namespace_prefix)).map_err(io::Error::other)?;
    let namespace=certificate.namespace.trim_end_matches('/');
    if protected(store.root(),namespace)? && !certificate.protected {return Err(bad("established protection refuses best-effort certificate"));}
    let commit_name=format!("{}recovery/commits/{}",certificate.namespace,hex::encode(certificate.commit));
    let commit=store.get(&commit_name)?;
    check_commit_put(store.root(),&commit_name,&commit)?;
    (if certificate.upgrade {certificate.verify_placement_for_envelope(&commit)} else {certificate.verify_for_envelope(&commit)}).map_err(io::Error::other)?;
    let own:crate::recovery_certificate::Receipt=serde_json::from_slice(&receipt(store,&commit_name,certificate.assignment_epoch)?).map_err(io::Error::other)?;
    if !certificate.receipts.iter().any(|r|r.authority==own.authority && r.signature==own.signature && r.dependencies==own.dependencies && r.dependency_list==own.dependency_list && r.manifest==own.manifest) {return Err(bad("shared certificate omits exact durable admission"));}
    let base=format!("{DIRECTORY}/shared-assignments/{}",hex::encode(certificate.owner()));
    atomic_write(store.root(),&format!("{base}/namespace"),namespace.as_bytes(),store.faults.as_deref())?;
    let epoch_path=format!("{base}/epoch");
    match read_bounded(checked(store.root(),&epoch_path)?) {
        Ok(bytes)=>{let previous:u64=serde_json::from_slice(&bytes).map_err(io::Error::other)?;if certificate.assignment_epoch<previous {return Err(bad("shared home assignment cannot roll back"));}},
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e),
    }
    let held_path=format!("{base}/together");
    let held=keep_together(store.root(),&held_path,&certificate.bindings,certificate.protected && !certificate.upgrade)?;
    let assignment_path=format!("{base}/{}",certificate.assignment_epoch);
    let assignment=serde_json::to_vec(&certificate.bindings).map_err(io::Error::other)?;
    match read_bounded(checked(store.root(),&assignment_path)?) {
        Ok(bytes) if bytes!=assignment=>return Err(bad("shared assignment epoch collision")),Ok(_)=>{},
        Err(e) if e.kind()==io::ErrorKind::NotFound=>atomic_write(store.root(),&assignment_path,&assignment,store.faults.as_deref())?,Err(e)=>return Err(e),
    }
    if let Some(held)=held {atomic_write(store.root(),&held_path,&held,store.faults.as_deref())?;}
    atomic_write(store.root(),&epoch_path,&serde_json::to_vec(&certificate.assignment_epoch).map_err(io::Error::other)?,store.faults.as_deref())?;
    sync_parents(store.root(),&store.root().join(base))?;
    let path=certificate_path(name);
    match read_bounded(checked(store.root(),&path)?) {
        Ok(old) if old!=bytes=>return Err(bad("shared certificate identity collision")),Ok(_)=>{},
        Err(e) if e.kind()==io::ErrorKind::NotFound=>atomic_write(store.root(),&path,bytes,store.faults.as_deref())?,Err(e)=>return Err(e),
    }
    sync_parents(store.root(),store.root().join(path).parent().unwrap())
}

pub(crate) fn protection_namespace(root:&Path,namespace:&str)->io::Result<String> {
    if !namespace.trim_end_matches('/').is_empty(){return Ok(namespace.trim_end_matches('/').into());}
    let mut owners=std::collections::BTreeSet::new();
    for entry in crate::nofollow::read_dir(checked(root,&format!("{DIRECTORY}/accounts"))?)? {
        let account=crate::account::Account::decode(&read_bounded(entry?.path())?).map_err(io::Error::other)?;
        if !account.valid(){return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid protection owner"));}
        owners.insert(account.owner);
    }
    if owners.len()!=1{return Err(io::Error::new(io::ErrorKind::PermissionDenied,"ambiguous unscoped protection owner"));}
    Ok(format!("o/{}",hex::encode(owners.into_iter().next().unwrap())))
}

/// Upgrade witnesses attest every locally admitted, unexpired commitment,
/// not the caller's potentially incomplete List result. A staged protected
/// certificate proves byte coverage but cannot itself acknowledge protection.
pub struct ProtectionCoverage {digests:std::collections::BTreeSet<[u8;32]>}
impl ProtectionCoverage {pub fn covers(&self,bytes:&[u8])->bool{self.digests.contains(blake3::hash(bytes).as_bytes())}}
pub fn protection_coverage(root:&Path,namespace:&str)->io::Result<ProtectionCoverage>{
    let canonical=protection_namespace(root,namespace)?;let mut coverage=ProtectionCoverage{digests:Default::default()};
    let entries=match crate::nofollow::read_dir(checked(root,&format!("{DIRECTORY}/certificates"))?){Ok(entries)=>entries,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(coverage),Err(e)=>return Err(e)};
    for entry in entries{let entry=entry?;if !entry.file_type()?.is_file(){return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid certificate inventory"));}let bytes=read_bounded(entry.path())?;
        let digests=if let Ok(mut cert)=serde_json::from_slice::<crate::shared_recovery::Certificate>(&bytes){
            if !cert.protected || cert.namespace.trim_end_matches('/')!=canonical{continue;}
            let name=format!("{}recovery/commits/{}",cert.namespace,hex::encode(cert.commit));let candidate=match read_bounded(checked(root,&name)?).or_else(|_|read(root,&name,&hex::encode(cert.commit))){Ok(bytes)=>bytes,Err(_)=>continue};
            let store=match DirStore::reading_local(root){Ok(store)=>store,Err(_)=>continue};
            let namespace_prefix=cert.namespace.clone();let fetch=list_fetch(&store,&namespace_prefix);
            if cert.load(&fetch).is_err(){continue;}
            match cert.placement_covered_digests_with(&candidate,&fetch){Ok(digests)=>digests,Err(_)=>continue}
        }else if let Ok(cert)=serde_json::from_slice::<crate::recovery_certificate::Certificate>(&bytes){
            if !cert.protected || format!("o/{}",hex::encode(cert.owner))!=canonical{continue;}
            let prefix=if namespace.trim_end_matches('/').is_empty(){String::new()}else{format!("{canonical}/")};let name=format!("{prefix}recovery/commits/{}",hex::encode(cert.commit));
            let candidate=match read_bounded(checked(root,&name)?).or_else(|_|read(root,&name,&hex::encode(cert.commit))){Ok(bytes)=>bytes,Err(_)=>continue};
            let store=match DirStore::reading_local(root){Ok(store)=>store,Err(_)=>continue};
            let fetch=list_fetch(&store,&prefix);let covered=cert.placement_covered_digests_with(&candidate,&fetch);match covered{Ok(digests)=>digests,Err(_)=>continue}
        }else{continue};
        for digest in digests{coverage.digests.insert(digest);if coverage.digests.len()>100_000{return Err(io::Error::new(io::ErrorKind::OutOfMemory,"verified upgrade coverage exceeds100000 identity budget"));}}
    }Ok(coverage)
}
pub fn protected_inventory(root:&Path,namespace:&str,commits:&[(String,Vec<u8>)])->io::Result<bool>{if commits.is_empty(){return Ok(true);}let coverage=protection_coverage(root,namespace)?;Ok(commits.iter().all(|(_,bytes)|coverage.covers(bytes)))}

pub(crate) fn local_protected_inventory(root:&Path,namespace:&str)->io::Result<bool> {
    let prefix=if namespace.trim_end_matches('/').is_empty(){"recovery/commits/".into()}else{format!("{}/recovery/commits/",namespace.trim_end_matches('/'))};
    let entries=match crate::nofollow::read_dir(checked(root,&format!("{DIRECTORY}/pins"))?) {
        Ok(entries)=>entries,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(true),Err(e)=>return Err(e),
    };
    let mut coverage=None;
    for entry in entries {
        let entry=entry?;
        if !entry.file_type()?.is_file(){return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid admitted inventory"));}
        let Some(pins)=crate::pin_ledger::open(root,&entry.path())? else{continue};
        if !pins.name().starts_with(&prefix){continue;}
        let bytes=read_bounded(checked(root,pins.name())?).or_else(|_|read(root,pins.name(),pins.digest()))?;
        if blake3::hash(&bytes).to_hex().as_str()!=pins.digest(){return Err(io::Error::new(io::ErrorKind::InvalidData,"admitted inventory is corrupt"));}
        if coverage.is_none(){coverage=Some(protection_coverage(root,namespace)?);}
        if !coverage.as_ref().unwrap().covers(&bytes){return Ok(false);}

    }
    Ok(true)
}

#[cfg(test)]
mod canonical_resource_tests {
    use super::*;
    #[cfg(target_os="linux")]
    fn sweep_fixture()->(tempfile::TempDir,DirStore,String,PathBuf,PathBuf){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();let names=dir.path().join(DIRECTORY).join("names");fs::create_dir_all(&names).unwrap();
        let mut last=PathBuf::new();for i in 0..300{let name=format!("o/test/pieces/{i}");last=names.join(blake3::hash(name.as_bytes()).to_hex().as_str());fs::create_dir(&last).unwrap();fs::write(last.join("name"),name).unwrap();}
        let digest=blake3::hash(b"canonical").to_hex().to_string();let objects=dir.path().join(DIRECTORY).join("objects");fs::create_dir_all(&objects).unwrap();let object=objects.join(&digest);fs::write(&object,b"canonical").unwrap();
        for _ in 0..1000{if store.reconcile_accounting().unwrap(){break;}}(dir,store,digest,object,last)
    }
    #[cfg(target_os="linux")]
    #[cfg(all(target_os="linux",target_pointer_width="64"))]
    #[test]
    fn authenticated_pin_checkpoint_resumes_exact_directory_cookie_and_scope() {
        let dir=tempfile::tempdir().unwrap();let _store=DirStore::create_local(dir.path()).unwrap();let pins=dir.path().join(DIRECTORY).join("pins");fs::create_dir_all(&pins).unwrap();
        for i in 0..17u8{let row=Pins{name:"target".into(),digest:hex::encode([i;32]),dependencies:vec![]};fs::write(pins.join(i.to_string()),serde_json::to_vec(&row).unwrap()).unwrap();}
        let names=std::collections::BTreeSet::from(["target".into()]);let mut audit=PinAudit::begin(dir.path(),names.clone()).unwrap();assert!(!audit.advance(dir.path(),&mut |_|{}).unwrap());
        let saved=serde_json::to_vec(&audit.checkpoint().unwrap()).unwrap();drop(audit);
        assert!(PinAudit::resume_authenticated(dir.path(),&std::collections::BTreeSet::from(["wrong".into()]),serde_json::from_slice(&saved).unwrap()).is_err());
        let mut resumed=PinAudit::resume_authenticated(dir.path(),&names,serde_json::from_slice(&saved).unwrap()).unwrap();assert!(!resumed.advance(dir.path(),&mut |_|{}).unwrap());assert!(resumed.advance(dir.path(),&mut |_|{}).unwrap());
        let done=serde_json::to_vec(&resumed.checkpoint().unwrap()).unwrap();let evidence=resumed.finish().unwrap();for i in 0..17{assert!(evidence.pinned(dir.path(),"target",&[i;32]).unwrap());}
        let mut complete=PinAudit::resume_authenticated(dir.path(),&names,serde_json::from_slice(&done).unwrap()).unwrap();let mut reads=0;assert!(complete.advance(dir.path(),&mut |n|reads+=n).unwrap());assert_eq!(reads,0);
        fs::write(pins.join("new"),b"new source publication").unwrap();assert!(PinAudit::resume_authenticated(dir.path(),&names,serde_json::from_slice(&saved).unwrap()).is_err());
    }
    #[test]
    fn unrelated_writes_do_not_restart_canonical_sweep() {
        let(dir,store,digest,object,_)=sweep_fixture();assert_eq!(collect_object(dir.path(),&digest).unwrap_err().kind(),io::ErrorKind::WouldBlock);
        store.put("o/test/pieces/unrelated",b"unrelated bytes").unwrap();for _ in 0..1000{if store.reconcile_accounting().unwrap(){break;}}
        collect_object(dir.path(),&digest).unwrap();assert!(!object.exists(),"unrelated capture restarted or blocked final-reference sweep");
    }
    #[cfg(target_os="linux")]
    #[test]
    fn moved_fallback_alias_invalidates_canonical_sweep() {
        let(dir,store,digest,object,last)=sweep_fixture();assert_eq!(collect_object(dir.path(),&digest).unwrap_err().kind(),io::ErrorKind::WouldBlock);
        let sibling=last.parent().unwrap().read_dir().unwrap().map(|e|e.unwrap().path()).find(|p|p!=&last).unwrap();
        fs::write(last.join(&digest),b"detached fallback").unwrap();fs::rename(last.join(&digest),sibling.join(&digest)).unwrap();for _ in 0..1000{if store.reconcile_accounting().unwrap(){break;}}
        assert_eq!(collect_object(dir.path(),&digest).unwrap_err().kind(),io::ErrorKind::WouldBlock);
        let mut done=false;for _ in 0..10{match collect_object(dir.path(),&digest){Ok(())=>{done=true;break},Err(e) if e.kind()==io::ErrorKind::WouldBlock=>(),Err(e)=>panic!("{e}")}}assert!(done);assert!(object.exists());
    }
    #[cfg(target_os="linux")]
    #[test]
    fn notification_overflow_invalidates_canonical_sweep() {
        let(dir,store,digest,object,_)=sweep_fixture();let churn=dir.path().join("notification-churn");fs::create_dir(&churn).unwrap();for _ in 0..1000{if store.reconcile_accounting().unwrap(){break;}}
        assert_eq!(collect_object(dir.path(),&digest).unwrap_err().kind(),io::ErrorKind::WouldBlock);
        // Inject the kernel's actual overflow flag through the production
        // event validation path, independent of host queue-size tuning.
        crate::usage_index::inject_queue_overflow(dir.path());
        assert!(collect_object(dir.path(),&digest).is_err());assert!(object.exists());
        for _ in 0..1000{if store.reconcile_accounting().unwrap(){break;}}
        assert_eq!(collect_object(dir.path(),&digest).unwrap_err().kind(),io::ErrorKind::WouldBlock,"observer replacement must invalidate prior negative evidence");assert!(object.exists());
    }
    #[test]
    fn stale_reference_index_rebuild_is_bounded_and_atomic() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();let pins=dir.path().join(DIRECTORY).join("pins");fs::create_dir_all(&pins).unwrap();
        let row=Pins{name:"o/test/recovery/commits/target".into(),digest:"09".repeat(32),dependencies:vec![]};
        for i in 0..17{fs::write(pins.join(i.to_string()),serde_json::to_vec(&row).unwrap()).unwrap();}
        // a SQLite index left by an older release is a cache: dropped
        fs::write(dir.path().join(DIRECTORY).join("reference-index.sqlite"),b"old cache").unwrap();
        // an index that predates the ledgers is stale, and rebuilt in bounded slices
        {let mut index=crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(dir.path()),true).unwrap();index.mark_current(&dir.path().join("elsewhere")).unwrap();}
        assert!(!dir.path().join(DIRECTORY).join("reference-index.sqlite").exists());
        assert!(!store.reconcile_reference_index().unwrap());assert!(!crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(dir.path()),false).unwrap().current(&pins).unwrap());
        assert!(!store.reconcile_reference_index().unwrap());assert!(store.reconcile_reference_index().unwrap());
        assert!(crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(dir.path()),false).unwrap().current(&pins).unwrap());
        assert_eq!(pins_for_name(dir.path(),&row.name).unwrap(),vec![[9;32]]);
        assert!(!crate::reference_index::path(dir.path()).join("next").exists());
    }
    #[test]
    fn independent_pin_audit_yields_and_invalidates_changed_sources() {
        let dir=tempfile::tempdir().unwrap();let _store=DirStore::create_local(dir.path()).unwrap();let pins=dir.path().join(DIRECTORY).join("pins");fs::create_dir_all(&pins).unwrap();
        let row=Pins{name:"target".into(),digest:"07".repeat(32),dependencies:vec![]};
        for i in 0..17{fs::write(pins.join(i.to_string()),serde_json::to_vec(&row).unwrap()).unwrap();}
        let mut audit=PinAudit::begin(dir.path(),std::collections::BTreeSet::from(["target".into()])).unwrap();assert!(!audit.advance(dir.path(),&mut |_|{}).unwrap());
        fs::write(pins.join("new-publication"),serde_json::to_vec(&row).unwrap()).unwrap();assert!(audit.advance(dir.path(),&mut |_|{}).is_err());
        let mut restarted=PinAudit::begin(dir.path(),std::collections::BTreeSet::from(["target".into()])).unwrap();let mut slices=0;while !restarted.advance(dir.path(),&mut |_|{}).unwrap(){slices+=1;}assert_eq!(slices,2);
        assert!(restarted.finish().unwrap().pinned(dir.path(),"target",&[7;32]).unwrap());
    }
    #[cfg(target_os="linux")]
    #[test]
    fn canonical_reference_sweep_yields_and_rechecks_kernel_generation() {
        // The alias appears in a directory the sweep has already passed (the
        // first read) or has still to read (the last): readdir order is the
        // filesystem's, so both are tried. Either way the object stays: the
        // sweep answers "pending" (the capture changed) or "kept" (alias found)
        for later in [false,true] {
            let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();let names=dir.path().join(DIRECTORY).join("names");fs::create_dir_all(&names).unwrap();
            for i in 0..300{let name=format!("o/test/pieces/{i}");let at=names.join(blake3::hash(name.as_bytes()).to_hex().as_str());fs::create_dir(&at).unwrap();fs::write(at.join("name"),name).unwrap();}
            let mut order=crate::nofollow::read_dir(&names).unwrap().map(|e|e.unwrap().path());
            let alias_dir=if later {order.last().unwrap()} else {order.next().unwrap()};
            let digest=blake3::hash(b"canonical").to_hex().to_string();let objects=dir.path().join(DIRECTORY).join("objects");fs::create_dir_all(&objects).unwrap();let object=objects.join(&digest);fs::write(&object,b"canonical").unwrap();
            for _ in 0..1000{if store.reconcile_accounting().unwrap(){break;}}
            assert_eq!(collect_object(dir.path(),&digest).unwrap_err().kind(),io::ErrorKind::WouldBlock);
            // A repaired retained alias can be a different inode; nlink alone does
            // not establish absence. Its creation must invalidate prior scan work.
            fs::write(alias_dir.join(&digest),b"damaged old inode").unwrap();
            match collect_object(dir.path(),&digest) {
                Err(e) if e.kind()==io::ErrorKind::WouldBlock=>assert!(!later,"an alias still to be read was not found"),
                Ok(())=>assert!(later,"an alias in a swept directory did not invalidate the sweep"),
                Err(e)=>panic!("{e}"),
            }
            assert!(object.exists());
            let mut complete=false;for _ in 0..10{match collect_object(dir.path(),&digest){Ok(())=>{complete=true;break},Err(e) if e.kind()==io::ErrorKind::WouldBlock=>(),Err(e)=>panic!("{e}")}}assert!(complete);assert!(object.exists());
        }
    }
    #[test]
    fn canonical_gc_preserves_payload_when_reference_directory_cannot_be_read() {
        let root=tempfile::tempdir().unwrap();let digest=blake3::hash(b"payload").to_hex().to_string();
        let base=root.path().join(DIRECTORY);fs::create_dir_all(base.join("objects")).unwrap();
        let object=base.join("objects").join(&digest);fs::write(&object,b"payload").unwrap();
        fs::write(base.join("names"),b"damaged directory").unwrap();
        assert!(collect_object(root.path(),&digest).is_err());assert_eq!(read_bounded(&object).unwrap(),b"payload");
    }
}

#[cfg(test)]
mod authority_path_tests {
    #[test]
    fn daemon_journal_paths_cannot_escape_root_custody_reads() {
        let root=tempfile::tempdir().unwrap();
        for path in ["../other-store/commit","/etc/passwd","o/owner/../../commit",".retained-v1/./certificate", "bad\\name"] {
            assert!(super::checked(root.path(),path).is_err(),"{path}");
        }
        assert!(super::checked(root.path(),".retained-v1/certificates/valid").is_ok());
    }
}
