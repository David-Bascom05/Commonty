//! Bounded local protocol for the separately owned retention service.
//! Socket access permits logical blob operations, never raw filesystem access
//! or deletion of retained payloads. The daemon owns both live and retained
//! names so a writable hardlink cannot bypass the boundary.

use crate::boxes::{DirStore, PieceStore};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[cfg(all(unix,not(target_os="linux")))]
use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_HEADER: usize = 1024 * 1024;
const MAX_BODY: usize = 30 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping { pub root: PathBuf, pub state: PathBuf, pub socket: PathBuf, pub disk: u64 }

/// Root-owned mapping shared by storage, mail and git. No application needs
/// direct access to a committed data directory to use its PieceStore.
pub fn mapped(root: &Path) -> io::Result<Option<DirStore>> {
    let bytes = match std::fs::read("/etc/commonty-storage/retention.json") {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mappings: Vec<Mapping> = serde_json::from_slice(&bytes).map_err(invalid)?;
    let mut matching = mappings.iter().filter(|m| m.root == root);
    let first = matching.next();
    if matching.next().is_some() { return Err(invalid("ambiguous retention mapping")); }
    Ok(first.map(|m| DirStore::remote(&m.state, &m.socket, m.disk)))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Op { Put, Get, Range, Exists, Delete, List, ListPage, Space, Versions, VersionsName, Retained, Usage, Commit, CommitListed, Capability, Protected, Latch, AuthorityKey, Receipt, Certificate, Reserve, Grant, Charged, LifecycleStatus, Expiry, SharedChallenge, SharedAuthorization, ProtectionReceipt }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub disk: u64,
    pub op: Op,
    pub name: String,
    #[serde(default)] pub offset: u64,
    #[serde(default)] pub len: u64,
    #[serde(default)] pub digest: String,
    #[serde(default)] pub dependencies: Vec<(String, [u8; 32])>,
    /// CommitListed: the pins as chunks the authority reads from the store
    #[serde(default, skip_serializing_if = "Option::is_none")] pub list: Option<crate::recovery_list::ListRef>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Response { error: Option<(String, String)> }

fn invalid(e: impl std::fmt::Display) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, e.to_string()) }

fn frame(stream: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut n = [0; 8]; stream.read_exact(&mut n)?;
    let n = usize::try_from(u64::from_le_bytes(n)).map_err(invalid)?;
    if n > limit { return Err(invalid("retention frame exceeds limit")); }
    let mut bytes = vec![0; n]; stream.read_exact(&mut bytes)?; Ok(bytes)
}
fn write_frame(stream: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    stream.write_all(&(bytes.len() as u64).to_le_bytes())?;
    stream.write_all(bytes)
}
fn json<T: Serialize>(value: &T) -> io::Result<Vec<u8>> {json_limit(value,MAX_BODY)}
fn json_limit<T:Serialize>(value:&T,limit:usize)->io::Result<Vec<u8>> {
    struct Bounded {bytes:Vec<u8>,limit:usize}
    impl Write for Bounded {fn write(&mut self,bytes:&[u8])->io::Result<usize>{if bytes.len()>self.limit.saturating_sub(self.bytes.len()){return Err(io::Error::new(io::ErrorKind::InvalidInput,"retention JSON exceeds bounded frame"));}self.bytes.extend_from_slice(bytes);Ok(bytes.len())}fn flush(&mut self)->io::Result<()>{Ok(())}}
    let mut output=Bounded{bytes:Vec::new(),limit};serde_json::to_writer(&mut output,value).map_err(invalid)?;Ok(output.bytes)
}

#[derive(Clone)]
pub struct Client { pub socket: PathBuf, pub disk: u64 }
impl Client {
    pub fn new(socket: PathBuf, disk: u64) -> Self { Self { socket, disk } }
    pub fn request(&self, op: Op, name: &str) -> Request {
        Request { disk: self.disk, op, name: name.into(), offset: 0, len: 0, digest: String::new(), dependencies: Vec::new(), list: None }
    }
    #[cfg(unix)]
    pub fn call(&self, request: Request, body: &[u8]) -> io::Result<Vec<u8>> {
        if body.len() > MAX_BODY { return Err(invalid("retention body exceeds limit")); }
        let header = json_limit(&request,MAX_HEADER)?;
        if header.len() > MAX_HEADER { return Err(invalid("retention header exceeds limit")); }
        let mut stream = crate::coverage::DeadlineStream::connect(&self.socket,std::time::Duration::from_secs(60))?;
        write_frame(&mut stream, &header)?; write_frame(&mut stream, body)?;
        let response: Response = serde_json::from_slice(&frame(&mut stream, MAX_HEADER)?).map_err(invalid)?;
        let body = frame(&mut stream, MAX_BODY)?;
        match response.error {
            None => Ok(body),
            // the custodian's own word (a local socket only this box reaches)
            Some((kind, message)) if kind == "not_found" => Err(crate::boxes::absent(&message)),
            Some((kind, message)) => Err(io::Error::new(match kind.as_str() {
                "permission" => io::ErrorKind::PermissionDenied,
                "invalid" => io::ErrorKind::InvalidInput,
                _ => io::ErrorKind::Other,
            }, message)),
        }
    }
    #[cfg(not(unix))]
    pub fn call(&self, _: Request, _: &[u8]) -> io::Result<Vec<u8>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "retention daemon requires Unix sockets"))
    }
    pub fn value<T: serde::de::DeserializeOwned>(&self, op: Op, name: &str) -> io::Result<T> {
        serde_json::from_slice(&self.call(self.request(op, name), &[])?).map_err(invalid)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub payload_bytes: u64,
    pub metadata_bytes: u64,
    /// Root custodian journals may live on another filesystem. They count
    /// against namespace usage but never inflate this disk's physical budget.
    pub custody_metadata_bytes: u64,
    pub retained_versions: u64,
    pub granted_bytes: u64,
    /// Attributable snapshot-only logical payload; not added to physical metrics.
    pub snapshot_bytes: u64,
    /// Exact dataset-wide snapshot allocation, reported once under system.
    pub snapshot_physical_bytes: u64,
    pub snapshot_accounting_complete: bool,
}

/// Every payload is charged once, including superseded/deleted data. Personal
/// namespaces are `o/<owner>`, shared namespaces `s/<record>/<service>/<thing>`;
/// other storage metadata is assigned to `system`. Shared namespace membership
/// accounting is handled above this physical namespace report.
pub fn namespace(name: &str) -> String {
    let parts: Vec<_> = name.split('/').collect();
    if parts.first() == Some(&"o") && parts.len() >= 2 { parts[..2].join("/") }
    else if parts.first() == Some(&"s") && parts.len() >= 4 { parts[..4].join("/") }
    else { "system".into() }
}

#[cfg(all(unix,not(target_os="linux")))]
pub fn usage(store: &DirStore) -> io::Result<BTreeMap<String, Usage>> {
    use std::os::unix::fs::MetadataExt;
    let root = store.root();
    let mut records = store.retained_versions()?;
    // Prefer attribution to a named owner over legacy/system aliases.
    records.sort_by_key(|v| (namespace(&v.name) == "system", namespace(&v.name), v.name.clone(), v.digest.clone()));
    let mut payloads = BTreeMap::new();
    let mut name_owners = BTreeMap::new();
    let mut out = BTreeMap::<String, Usage>::new();
    for version in records {
        let owner = namespace(&version.name);
        let key = blake3::hash(version.name.as_bytes()).to_hex().to_string();
        name_owners.insert(key.clone(), owner.clone());
        let metadata = std::fs::metadata(root.join(format!(".retained-v1/names/{key}/{}", version.digest)))?;
        payloads.entry((metadata.dev(), metadata.ino())).or_insert(owner.clone());
        out.entry(owner).or_default().retained_versions += 1;
    }
    let mut visited = BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() { return Err(invalid("symlink in authoritative storage accounting")); }
        if !visited.insert((metadata.dev(), metadata.ino())) { continue; }
        if metadata.is_dir() {
            for entry in std::fs::read_dir(&path)? { pending.push(entry?.path()); }
        }
        if let Some(owner) = payloads.get(&(metadata.dev(), metadata.ino())) {
            out.entry(owner.clone()).or_default().payload_bytes += metadata.len();
            continue;
        }
        let relative = path.strip_prefix(root).map_err(invalid)?.to_string_lossy();
        let mut owner = namespace(&relative);
        if let Some(rest) = relative.strip_prefix(".retained-v1/names/") {
            if let Some(found) = rest.split('/').next().and_then(|key| name_owners.get(key)) { owner = found.clone(); }
        } else if (relative.starts_with(".retained-v1/pins/") || relative.starts_with(".retained-v1/pin-pages/")) && metadata.is_file() {
            if let Some(name) = crate::pin_ledger::commitment_of(root, &relative)? { owner = namespace(&name); }
        } else if relative.starts_with(".retained-v1/policies/") && metadata.is_file() {
            owner = namespace(&std::fs::read_to_string(&path)?);
        } else if let Some(rest) = relative.strip_prefix(".retained-v1/accounts/").or_else(||relative.strip_prefix(".retained-v1/assignments/")).or_else(||relative.strip_prefix(".retained-v1/bootstrap-anchors/")) {
            if let Some(account) = rest.split('/').next() { owner = format!("o/{account}"); }
        } else if let Some(rest) = relative.strip_prefix(".retained-v1/retirements/") {
            if let Some(id) = rest.split('/').next() {
                let record = root.join(format!(".retained-v1/retirements/{id}/record"));
                if record.is_file() { owner = record_namespace(&serde_json::from_slice(&std::fs::read(record)?).map_err(invalid)?).unwrap_or(owner); }
            }
        } else if let Some(rest) = relative.strip_prefix(".retained-v1/delete-intents/") {
            if let Some(found) = rest.split('/').next().and_then(|key|name_owners.get(key)) { owner=found.clone(); }
        } else if metadata.is_file() && (relative.starts_with(".retained-v1/lifecycle/") || relative.starts_with(".retained-v1/retired-commits/") || relative.starts_with(".retained-v1/expiry-proofs/") || relative.starts_with(".retained-v1/protection-proofs/")) {
            owner=record_namespace(&serde_json::from_slice(&std::fs::read(&path)?).map_err(invalid)?).unwrap_or(owner);
        } else if metadata.is_file() && relative.starts_with(".retained-v1/certificates/") {
            let bytes=std::fs::read(&path)?;
            if let Ok(certificate)=serde_json::from_slice::<crate::shared_recovery::Certificate>(&bytes) { owner=namespace(&certificate.namespace); }
            else {let certificate:crate::recovery_certificate::Certificate=serde_json::from_slice(&bytes).map_err(invalid)?; owner=format!("o/{}",hex::encode(certificate.owner));}
        } else if relative.starts_with(".retained-v1/shared-admissions/") || relative.starts_with(".retained-v1/shared-assignments/") {
            let parts:Vec<_>=relative.split('/').collect();
            if parts.len()>=3 {
                let scope=root.join(parts[..3].join("/")).join("namespace");
                if let Ok(value)=std::fs::read_to_string(scope) {owner=namespace(&value);}
            }
        }
        // All remaining file contents and directory entry storage count,
        // including authority/expiry journals and interrupted uploads. Shared
        // filesystem inode tables are reflected in actual free capacity.
        out.entry(owner).or_default().metadata_bytes += metadata.len();
    }
    append_external_usage(store,out)
}

#[cfg(target_os="linux")]
pub fn usage(store:&DirStore)->io::Result<BTreeMap<String,Usage>> {append_external_usage(store,crate::usage_index::usage(store)?)}

fn append_external_usage(store:&DirStore,out:BTreeMap<String,Usage>)->io::Result<BTreeMap<String,Usage>> {append_external_usage_scoped(store,out,None)}
fn append_external_usage_scoped(store:&DirStore,mut out:BTreeMap<String,Usage>,scope:Option<&str>)->io::Result<BTreeMap<String,Usage>> {
    let root=store.root();
    if let Ok(bytes) = std::fs::read("/var/lib/commonty-retention-snapshots/usage.json") {
        let report: BTreeMap<PathBuf, SnapshotUsage> = serde_json::from_slice(&bytes).map_err(invalid)?;
        if let Some(snapshot) = report.get(root) {
            for (namespace, bytes) in &snapshot.namespaces { if scope.is_none_or(|s|s==namespace){out.entry(namespace.clone()).or_default().snapshot_bytes = *bytes;} }
            if scope.is_none_or(|s|s=="system"){out.entry("system".into()).or_default().snapshot_physical_bytes = snapshot.physical_bytes;}
            let complete = std::fs::read("/var/lib/commonty-retention-snapshots/status").is_ok_and(|bytes|bytes==b"complete");
            for row in out.values_mut() { row.snapshot_accounting_complete = complete; }
        }
    }
    if let Ok(bytes)=std::fs::read("/var/lib/commonty-retention-snapshots/custody-usage.json") {
        let report:BTreeMap<PathBuf,BTreeMap<String,u64>>=serde_json::from_slice(&bytes).map_err(invalid)?;
        if let Some(rows)=report.get(root) {for (namespace,bytes) in rows {if scope.is_none_or(|s|s==namespace){out.entry(namespace.clone()).or_default().custody_metadata_bytes= *bytes;}}}
    }
    let grants=crate::retention::grants(root)?;
    for (namespace, row) in &mut out { row.granted_bytes = grants.get(namespace).copied().unwrap_or(0); }
    Ok(out)
}

pub fn charged_namespace(store:&DirStore,namespace:&str)->io::Result<u64>{
    #[cfg(target_os="linux")] let row={let base=crate::usage_index::usage_namespace(store,namespace)?;append_external_usage_scoped(store,BTreeMap::from([(namespace.into(),base)]),Some(namespace))?.remove(namespace).unwrap_or_default()};
    #[cfg(not(target_os="linux"))] let row=usage(store)?.remove(namespace).unwrap_or_default();
    Ok(row.payload_bytes.saturating_add(row.metadata_bytes).saturating_add(row.snapshot_bytes).saturating_add(row.custody_metadata_bytes))
}
pub(crate) fn charged_local_total(store:&DirStore)->io::Result<u64>{
    #[cfg(target_os="linux")] let mut charged=crate::usage_index::user_bytes(store)?;
    #[cfg(not(target_os="linux"))] let mut charged=usage(store)?.iter().filter(|(n,_)|n.as_str()!="system").map(|(_,u)|u.payload_bytes+u.metadata_bytes).sum::<u64>();
    if let Ok(bytes)=std::fs::read("/var/lib/commonty-retention-snapshots/usage.json"){let report:BTreeMap<PathBuf,SnapshotUsage>=serde_json::from_slice(&bytes).map_err(invalid)?;if let Some(snapshot)=report.get(store.root()){for(namespace,bytes) in &snapshot.namespaces{if namespace!="system"{charged=charged.checked_add(*bytes).ok_or_else(||invalid("snapshot charge overflow"))?;}}}}
    Ok(charged)
}

pub fn record_namespace(value:&serde_json::Value)->Option<String> {
    let object=value.as_object()?;
    for name in ["name","predecessor","namespace"] { if let Some(value)=object.get(name).and_then(|v|v.as_str()) { return Some(namespace(value)); } }
    for name in ["record","Version","Commit","RootVersion"] { if let Some(value)=object.get(name).and_then(record_namespace) { return Some(value); } }
    None
}

#[cfg(not(unix))]
pub fn usage(_store: &DirStore) -> io::Result<BTreeMap<String, Usage>> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "authoritative inode accounting requires Unix"))
}

#[derive(Default, Serialize, Deserialize)]
pub struct SnapshotUsage { pub namespaces: BTreeMap<String,u64>, pub physical_bytes: u64 }

pub struct Disk {
    pub store: Arc<DirStore>,
    pub reserve_bytes: u64,
    admission: Mutex<()>,
}
impl Disk {
    pub fn new(store: Arc<DirStore>, reserve_bytes: u64) -> Self {
        let reserve_bytes = if crate::protection::ON { reserve_bytes } else { 0 };
        Self { store, reserve_bytes, admission: Mutex::new(()) }
    }
    fn admit(&self, name: &str, bytes: &[u8], extra_metadata: u64) -> io::Result<()> {
        // nothing is kept beside the value, so nothing is reserved or charged;
        // a full disk refuses the write itself
        if !crate::protection::ON { return Ok(()); }
        // Conservative reservation includes room for metadata; duplicate
        // payloads may consume less, but never dip into the repair reserve.
        let existing = self.store.root().join(format!(".retained-v1/objects/{}", blake3::hash(bytes).to_hex())).is_file();
        let depth = name.split('/').count() as u64;
        let growth = (if existing { 0 } else { bytes.len() as u64 })
            .saturating_add(extra_metadata).saturating_add(depth.saturating_mul(8192)).saturating_add(256 * 1024);
        let needed = self.reserve_bytes.saturating_add(growth);
        if self.store.free()? < needed {
            return Err(io::Error::other("protected capacity exhausted: retention and repair reserve cannot be reclaimed"));
        }
        let namespace = namespace(name);
        if namespace != "system" {
            let desired = self.store.charged_usage(&namespace)?.saturating_add(growth);
            self.store.reserve_authority(&namespace, desired, self.reserve_bytes)?;
        }
        Ok(())
    }
    pub fn dispatch(&self, req: Request, body: &[u8]) -> io::Result<Vec<u8>> {
        let store = &self.store;
        // off: nothing of the protection is taken, promised or written
        if !crate::protection::ON && matches!(req.op, Op::Commit | Op::CommitListed | Op::Certificate | Op::Latch | Op::Receipt
            | Op::ProtectionReceipt | Op::Expiry | Op::Reserve | Op::AuthorityKey | Op::SharedChallenge | Op::SharedAuthorization) {
            return Err(crate::protection::refuse());
        }
        match req.op {
            Op::SharedChallenge => {
                let _guard = self.admission.lock().unwrap_or_else(|e|e.into_inner());
                self.admit(&req.name, &[], 4096)?;
                json(&store.shared_challenge(&req.name)?)
            },
            Op::SharedAuthorization => {
                let _guard = self.admission.lock().unwrap_or_else(|e|e.into_inner());
                let commit: [u8;32] = hex::decode(&req.digest).map_err(invalid)?.try_into().map_err(|_|invalid("invalid shared commit digest"))?;
                self.admit(&req.name, body, 4096)?;
                store.authorize_shared(&req.name, commit, body)?; Ok(Vec::new())
            },
            Op::Put => { let _guard = self.admission.lock().unwrap_or_else(|e| e.into_inner()); self.admit(&req.name, body, 0)?; store.put(&req.name, body)?; Ok(Vec::new()) },
            Op::Get => store.get_range(&req.name,0,MAX_BODY as u64+1),
            Op::Range => store.get_range(&req.name, req.offset, req.len.min(MAX_BODY as u64)),
            Op::Exists => json(&store.exists(&req.name)?),
            Op::Delete => { store.delete(&req.name)?; Ok(Vec::new()) },
            Op::List => json(&store.list(&req.name)?),
            Op::ListPage => json(&store.list_page(&req.name,&req.digest,usize::try_from(req.len).map_err(invalid)?)?),
            Op::Space => { let (free, total) = store.space()?; json(&(free.saturating_sub(self.reserve_bytes), total)) },
            Op::Versions => json(&store.retained_versions()?),
            Op::VersionsName => json(&store.retained_versions_for_name(&req.name)?),
            Op::Retained => crate::retention::read_limited(store.root(),&req.name,&req.digest,MAX_BODY as u64),
            Op::Usage => json(&usage(store)?),
            Op::Capability => json(&crate::protection::ON),
            Op::Commit => {
                let _guard = self.admission.lock().unwrap_or_else(|e| e.into_inner());
                self.admit(&req.name, body, (json(&req)?.len() as u64).saturating_mul(4).saturating_add((body.len() as u64).saturating_mul(4)))?;
                store.commit_recovery(&req.name, body, &req.dependencies)?;
                Ok(Vec::new())
            },
            Op::CommitListed => {
                let list = req.list.as_ref().ok_or_else(|| invalid("chunked commit without its list"))?;
                // the ledger grows by about the list's bytes
                let listed = list.chunks.iter().map(|c| c.len as u64).sum::<u64>();
                let _guard = self.admission.lock().unwrap_or_else(|e| e.into_inner());
                self.admit(&req.name, body, listed.saturating_mul(4).saturating_add((body.len() as u64).saturating_mul(4)))?;
                store.commit_recovery_listed(&req.name, body, list)?;
                Ok(Vec::new())
            },
            Op::ProtectionReceipt=>store.protection_receipt(&req.name),
            Op::Protected => json(&store.retention_protected(&req.name)?),
            Op::Latch => {
                let _guard = self.admission.lock().unwrap_or_else(|e|e.into_inner());
                if !store.retention_protected(&req.name)? { self.admit(&req.name, req.name.as_bytes(), 0)?; }
                store.latch_protection(&req.name)?; Ok(Vec::new())
            },
            Op::AuthorityKey => json(&store.authority_key()?),
            Op::Receipt => store.recovery_receipt(&req.name, req.offset),
            Op::Certificate => {
                let _guard = self.admission.lock().unwrap_or_else(|e| e.into_inner());
                self.admit(&req.name, body, (json(&req)?.len() as u64).saturating_mul(4).saturating_add((body.len() as u64).saturating_mul(4)))?;
                store.admit_recovery_certificate(&req.name, body)?; Ok(Vec::new())
            },
            Op::Reserve => {
                let _guard = self.admission.lock().unwrap_or_else(|e| e.into_inner());
                json(&store.reserve_authority(&req.name, req.len, self.reserve_bytes)?)
            },
            Op::Grant => json(&store.capacity_grant(&req.name)?),
            Op::Charged => json(&store.charged_usage(&req.name)?),
            Op::Expiry => store.retirement_proof(&req.name),
            Op::LifecycleStatus => json(&store.retention_status()?),
        }
    }
}

impl Op {
    /// Changes nothing and promises nothing.
    fn only_reads(&self) -> bool {
        matches!(self, Op::Get | Op::Range | Op::Exists | Op::List | Op::ListPage | Op::Space | Op::Capability)
    }
}

/// The accounts of this machine whose programs strangers talk to, by number.
#[derive(Clone, Debug, Default)]
pub struct Accounts {
    /// May read and nothing else.
    pub readers: Vec<u32>,
    /// Wait in a queue of their own, so that a member's reads and writes
    /// neither wait nor fail for what strangers ask for.
    pub public: Vec<u32>,
}

impl Accounts {
    /// By name, in the variables `COMMONTY_RETENTION_READERS` and
    /// `COMMONTY_RETENTION_PUBLIC`. A name the machine does not have is an
    /// error, never a program let through.
    #[cfg(unix)]
    fn named() -> io::Result<Accounts> {
        Ok(Accounts { readers: accounts("COMMONTY_RETENTION_READERS")?, public: accounts("COMMONTY_RETENTION_PUBLIC")? })
    }
}

#[cfg(target_os = "linux")]
fn accounts(variable: &str) -> io::Result<Vec<u32>> {
    let Ok(names) = std::env::var(variable) else { return Ok(Vec::new()) };
    let users = std::fs::read_to_string("/etc/passwd")?;
    names.split_whitespace().map(|name| {
        let user = users.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.first() == Some(&name));
        user.and_then(|f| f.get(2)?.parse().ok()).ok_or_else(|| invalid(format!("{variable}: no such account: {name}")))
    }).collect()
}
#[cfg(all(unix, not(target_os = "linux")))]
fn accounts(_: &str) -> io::Result<Vec<u32>> { Ok(Vec::new()) }

/// Whether the program at the other end is one of `these`, by the account the
/// kernel says it connected as; one it cannot tell is, when there are any.
#[cfg(unix)]
fn is_one_of(stream: &std::os::unix::net::UnixStream, these: &[u32]) -> bool {
    if these.is_empty() { return false; }
    #[cfg(target_os = "linux")]
    { rustix::net::sockopt::socket_peercred(stream).map_or(true, |c| these.contains(&c.uid.as_raw())) }
    #[cfg(not(target_os = "linux"))]
    { let _ = stream; true }
}

#[cfg(unix)]
pub fn serve(socket: &Path, disks: Vec<Option<Arc<Disk>>>) -> io::Result<()> {
    use std::os::unix::{fs::PermissionsExt, net::UnixListener};
    if socket.exists() { std::fs::remove_file(socket)?; }
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o660))?;
    serve_listener_to(listener,disks,Accounts::named()?)
}

fn worker_slots(ram_bytes: u64, cgroup_bytes: Option<u64>) -> usize {
    let budget = cgroup_bytes.map_or(ram_bytes / 16, |limit| (ram_bytes / 16).min(limit / 2));
    (budget / (4 * MAX_BODY as u64)).min(2) as usize
}
pub(crate) fn memory_limits() -> (u64,Option<u64>) {
    let ram = std::fs::read_to_string("/proc/meminfo").ok().and_then(|s|
        s.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|n| n.parse::<u64>().ok())
    ).unwrap_or(2 * 1024 * 1024).saturating_mul(1024);
    let mut cgroup = None;
    if let Ok(group) = std::fs::read_to_string("/proc/self/cgroup") {
        if let Some(path) = group.lines().find_map(|l| l.strip_prefix("0::")) {
            let root = Path::new("/sys/fs/cgroup"); let leaf = root.join(path.trim_start_matches('/'));
            for at in leaf.ancestors().take_while(|p| p.starts_with(root)) {
                if let Ok(n) = std::fs::read_to_string(at.join("memory.max")).unwrap_or_default().trim().parse::<u64>() {
                    cgroup = Some(cgroup.map_or(n, |old:u64| old.min(n)));
                }
            }
        }
    }
    (ram,cgroup)
}
fn authority_workers()->usize {let (ram,cgroup)=memory_limits();worker_slots(ram,cgroup)}
/// Below about 2 GiB of RAM (or under a tight cgroup) not one maximum frame
/// fits; such a box runs but stores nothing (os/services/storage/capability.nix).
pub fn below_memory_floor()->bool {authority_workers()==0}
pub const MEMORY_FLOOR_MESSAGE:&str="this box has too little memory to store (at least 2 GiB, with a quarter for storage); it keeps running and stores nothing";

/// Serve an already-bound listener. Tests can establish readiness synchronously
/// before starting their authority thread; no readiness polling is required.
#[cfg(unix)]
pub fn serve_listener(listener:std::os::unix::net::UnixListener,disks:Vec<Option<Arc<Disk>>>)->io::Result<()> {
    serve_listener_to(listener,disks,Accounts::default())
}

/// The same, where `accounts` says which programs strangers talk to.
#[cfg(unix)]
pub fn serve_listener_to(listener:std::os::unix::net::UnixListener,disks:Vec<Option<Arc<Disk>>>,accounts:Accounts)->io::Result<()> {
    // Limit body/response residency, not just pending socket count. Small
    // boxes serialize authority operations; larger boxes get two workers.
    let workers = authority_workers();
    if workers == 0 {
        // Not a crash loop: stay up, refuse each request before reading its
        // body, and let the status alert say why.
        eprintln!("ALERT: {MEMORY_FLOOR_MESSAGE}");
        return refuse_all(listener);
    }
    let queues=Queues::new(Arc::new(disks),workers);
    accept(&listener,&queues,&accounts)
}

/// How many requests wait while the workers of a queue are at others.
#[cfg(unix)]
const WAITING: usize = 8;

#[cfg(unix)]
type Queue = std::sync::mpsc::SyncSender<(crate::coverage::DeadlineStream,bool)>;

/// One queue for the box's own programs and one, with a single worker, for
/// those strangers talk to. The memory floor leaves half the service's own for
/// that worker, which holds one answer at a time.
#[cfg(unix)]
struct Queues { own: Queue, public: Queue }

#[cfg(unix)]
impl Queues {
    fn new(disks: Arc<Vec<Option<Arc<Disk>>>>, workers: usize) -> Queues {
        Queues { own: queue(disks.clone(), workers), public: queue(disks, 1) }
    }
}

#[cfg(unix)]
fn queue(disks: Arc<Vec<Option<Arc<Disk>>>>, workers: usize) -> Queue {
    let (tx, rx) = std::sync::mpsc::sync_channel::<(crate::coverage::DeadlineStream,bool)>(WAITING);
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..workers {
        let (rx, disks) = (rx.clone(), disks.clone());
        std::thread::spawn(move || loop {
            let Ok((mut stream,reader)) = rx.lock().unwrap_or_else(|e| e.into_inner()).recv() else { break };
            let result = (|| {
                let req: Request = serde_json::from_slice(&frame(&mut stream, MAX_HEADER)?).map_err(invalid)?;
                let limit=if matches!(req.op,Op::Put|Op::Commit|Op::CommitListed|Op::Certificate|Op::SharedAuthorization){MAX_BODY}else{0};
                let body = frame(&mut stream, limit)?;
                // the whole request is off the socket first: the caller reads this
                // answer instead of a broken pipe
                if reader && !req.op.only_reads() {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "this program may only read the store"));
                }
                let disk = disks.get(req.disk as usize).and_then(Option::as_ref).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "retention disk unavailable"))?;
                disk.dispatch(req, &body)
            })();
            let (response, body) = match result {
                Ok(body) if body.len()<=MAX_BODY => (Response { error: None }, body),
                Ok(_) => (Response {error:Some(("invalid".into(),"retention response exceeds bounded frame; use pagination".into()))},Vec::new()),
                Err(e) => {
                    let code = match e.kind() { io::ErrorKind::NotFound => "not_found", io::ErrorKind::PermissionDenied => "permission", io::ErrorKind::InvalidInput => "invalid", _ => "other" };
                    (Response { error: Some((code.into(), e.to_string())) }, Vec::new())
                }
            };
            if let Ok(header) = json(&response) { let _ = write_frame(&mut stream, &header).and_then(|_| write_frame(&mut stream, &body)); }
        });
    }
    tx
}

#[cfg(unix)]
fn accept(listener:&std::os::unix::net::UnixListener,queues:&Queues,accounts:&Accounts)->io::Result<()> {
    for connection in listener.incoming() {
        // Queue residence is part of the same deadline. A full queue closes
        // excess sockets before reading or allocating their body.
        let connection = connection?;
        let reader = is_one_of(&connection,&accounts.readers);
        let queue = if is_one_of(&connection,&accounts.public) { &queues.public } else { &queues.own };
        let stream = crate::coverage::DeadlineStream::new(connection,std::time::Duration::from_secs(60));
        match queue.try_send((stream,reader)) {
            Ok(()) | Err(std::sync::mpsc::TrySendError::Full(_)) => {}
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return Err(invalid("retention workers stopped")),
        }
    }
    Ok(())
}

#[cfg(unix)]
fn refuse_all(listener:std::os::unix::net::UnixListener)->io::Result<()> {
    for connection in listener.incoming() {
        let mut stream=crate::coverage::DeadlineStream::new(connection?,std::time::Duration::from_secs(5));
        // take the request off the socket without keeping it, so the caller
        // reads this answer instead of a broken pipe
        let drained=(||->io::Result<()>{let _=frame(&mut stream,MAX_HEADER)?;let mut n=[0;8];stream.read_exact(&mut n)?;io::copy(&mut (&mut stream).take(u64::from_le_bytes(n).min(MAX_BODY as u64)),&mut io::sink())?;Ok(())})();
        if drained.is_err(){continue;}
        let response=Response{error:Some(("unavailable".into(),MEMORY_FLOOR_MESSAGE.into()))};
        if let Ok(header)=json(&response){let _=write_frame(&mut stream,&header).and_then(|_|write_frame(&mut stream,&[]));}
    }
    Ok(())
}

/// Incremental root-journal accounting shares the same bounded, reconstructible
/// filesystem index as data accounting; journals contain metadata, not payload.
#[cfg(target_os="linux")]
pub fn custody_usage(root:&Path)->io::Result<BTreeMap<String,u64>> {
    Ok(crate::usage_index::usage_root(root,true)?.into_iter().map(|(n,u)|(n,u.payload_bytes+u.metadata_bytes)).collect())
}

#[cfg(not(target_os="linux"))]
pub fn custody_usage(_root:&Path)->io::Result<BTreeMap<String,u64>>{Err(io::Error::new(io::ErrorKind::Unsupported,"root custody accounting requires Linux kernel notifications"))}

#[cfg(test)]
mod resource_tests {
    use super::*;
    #[test]
    fn oversized_frame_is_rejected_from_its_prefix_without_reading_a_body() {
        let mut input = std::io::Cursor::new(((MAX_BODY + 1) as u64).to_le_bytes());
        assert!(frame(&mut input, MAX_BODY).is_err());
        assert_eq!(input.position(), 8);
    }
    #[test]
    fn json_serialization_stops_before_materializing_an_oversized_request() {
        struct Many(std::sync::atomic::AtomicUsize);
        impl Serialize for Many {
            fn serialize<S:serde::Serializer>(&self,s:S)->Result<S::Ok,S::Error> {
                use serde::ser::SerializeSeq;
                let mut seq = s.serialize_seq(Some(1_000_000))?;
                for _ in 0..1_000_000 {
                    self.0.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
                    seq.serialize_element("0123456789abcdef")?;
                }
                seq.end()
            }
        }
        let many = Many(std::sync::atomic::AtomicUsize::new(0));
        assert!(json_limit(&many, 1024).is_err());
        assert!(many.0.load(std::sync::atomic::Ordering::Relaxed) < 1000);
    }
    #[test]
    fn authority_workers_fit_the_effective_memory_budget() {
        let gib = 1u64 << 30;
        assert_eq!(worker_slots(2*gib,Some(2*gib/5)),1);
        assert_eq!(worker_slots(4*gib,Some(4*gib/5)),2);
        assert_eq!(worker_slots(32*gib,Some(128<<20)),0);
    }
    // Members' sites: however many visitors ask, and also when the program they
    // talk to holds every place it has, a member's own reads and writes go on
    #[cfg(target_os="linux")]
    #[test]
    fn a_members_writes_beside_64_visitors_never_fail() {
        use std::sync::atomic::{AtomicBool,AtomicUsize,Ordering};
        use std::time::{Duration,Instant};
        let dir=tempfile::tempdir().unwrap();
        let store=Arc::new(DirStore::create_local(&dir.path().join("box")).unwrap());
        let page=format!("o/{}/sites/page","ab".repeat(32));
        store.put(&page,&vec![7;1<<20]).unwrap();
        // one test has one account, so the two programs have a socket each here
        let queues=Arc::new(Queues::new(Arc::new(vec![Some(Arc::new(Disk::new(store,0)))]),1));
        let me=std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").unwrap());
        let at=|name:&str,public:Vec<u32>|{
            let socket=dir.path().join(name);
            let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
            let queues=queues.clone();
            std::thread::spawn(move||accept(&listener,&queues,&Accounts{readers:public.clone(),public}));
            socket
        };
        let (own,public)=(at("own",vec![]),at("public",vec![me]));
        let member=DirStore::remote(&dir.path().join("state"),&own,0);
        let write=|what:&str|(0..100).map(|n|{
            let (name,from)=(format!("o/{}/pieces/{what}{n}","cd".repeat(32)),Instant::now());
            member.put(&name,&vec![n as u8;64<<10]).unwrap_or_else(|e|panic!("{what}, write {n}: {e}"));
            assert_eq!(member.get(&name).unwrap_or_else(|e|panic!("{what}, read {n}: {e}")).len(),64<<10);
            from.elapsed()
        }).max().unwrap();
        let alone=write("alone");
        let (done,answered)=(AtomicBool::new(false),AtomicUsize::new(0));
        let beside=std::thread::scope(|s|{
            for v in 0..64 {
                let (visitor,page,done,answered)=(DirStore::remote(&dir.path().join(format!("state{v}")),&public,0),&page,&done,&answered);
                s.spawn(move||while !done.load(Ordering::Relaxed){if visitor.get(page).is_ok(){answered.fetch_add(1,Ordering::Relaxed);}});
            }
            while answered.load(Ordering::Relaxed)<64{std::thread::sleep(Duration::from_millis(1));}
            let slowest=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||write("beside")));
            done.store(true,Ordering::Relaxed);
            slowest
        }).unwrap_or_else(|e|std::panic::resume_unwind(e));
        eprintln!("the slowest write and read: {alone:?} alone, {beside:?} beside 64 visitors, who had {} answers",answered.load(Ordering::Relaxed));
        // connections that ask nothing keep the public worker for a minute
        let silent:Vec<_>=(0..64).filter_map(|_|std::os::unix::net::UnixStream::connect(&public).ok()).collect();
        let from=Instant::now();
        write("silent");
        assert!(from.elapsed()<Duration::from_secs(30),"a member waited for a stranger's silence");
        drop(silent);
    }
    #[cfg(unix)]
    #[test]
    fn a_box_below_the_memory_floor_answers_unavailable_instead_of_exiting() {
        let dir=tempfile::tempdir().unwrap();
        let socket=dir.path().join("authority.sock");
        let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let server=std::thread::spawn(move||refuse_all(listener));
        for _ in 0..2 {
            let mut stream=crate::coverage::DeadlineStream::connect(&socket,std::time::Duration::from_secs(60)).unwrap();
            let req=Request{disk:0,op:Op::Put,name:"o/a/x".into(),offset:0,len:0,digest:String::new(),dependencies:vec![],list:None};
            write_frame(&mut stream,&json_limit(&req,MAX_HEADER).unwrap()).unwrap();
            write_frame(&mut stream,&[7u8;100_000]).unwrap();
            let response:Response=serde_json::from_slice(&frame(&mut stream,MAX_HEADER).unwrap()).unwrap();
            assert_eq!(response.error.unwrap().0,"unavailable");
        }
        assert!(!server.is_finished(),"the authority keeps serving");
    }
    #[test]
    fn bodyless_rpc_refuses_an_announced_payload_before_waiting_for_its_bytes() {
        let dir=tempfile::tempdir().unwrap();
        let socket=dir.path().join("authority.sock");
        let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move||serve_listener(listener,vec![]).unwrap());
        let mut stream=crate::coverage::DeadlineStream::connect(&socket,std::time::Duration::from_secs(60)).unwrap();
        let req=Request{disk:0,op:Op::Exists,name:"some-object".into(),offset:0,len:0,digest:String::new(),dependencies:vec![],list:None};
        write_frame(&mut stream,&json_limit(&req,MAX_HEADER).unwrap()).unwrap();
        stream.write_all(&(MAX_BODY as u64).to_le_bytes()).unwrap();
        let response:Response=serde_json::from_slice(&frame(&mut stream,MAX_HEADER).unwrap()).unwrap();
        assert!(response.error.is_some());
        assert!(frame(&mut stream,MAX_BODY).unwrap().is_empty());
    }
}
