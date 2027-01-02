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

/// The accounts of this machine that may only read, by name, in the variable
/// `COMMONTY_RETENTION_READERS`: programs strangers talk to. A name the machine
/// does not have is an error, never a reader let through.
#[cfg(target_os = "linux")]
fn readers() -> io::Result<Vec<u32>> {
    let Ok(names) = std::env::var("COMMONTY_RETENTION_READERS") else { return Ok(Vec::new()) };
    let users = std::fs::read_to_string("/etc/passwd")?;
    names.split_whitespace().map(|name| {
        let user = users.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.first() == Some(&name));
        user.and_then(|f| f.get(2)?.parse().ok()).ok_or_else(|| invalid(format!("no such reader: {name}")))
    }).collect()
}
#[cfg(all(unix, not(target_os = "linux")))]
fn readers() -> io::Result<Vec<u32>> { Ok(Vec::new()) }

/// Whether the program at the other end is one of `readers`, by the account
/// the kernel says it connected as; one it cannot tell is, when there are any.
#[cfg(unix)]
fn is_reader(stream: &std::os::unix::net::UnixStream, readers: &[u32]) -> bool {
    if readers.is_empty() { return false; }
    #[cfg(target_os = "linux")]
    { rustix::net::sockopt::socket_peercred(stream).map_or(true, |c| readers.contains(&c.uid.as_raw())) }
    #[cfg(not(target_os = "linux"))]
    { let _ = stream; true }
}

#[cfg(unix)]
pub fn serve(socket: &Path, disks: Vec<Option<Arc<Disk>>>) -> io::Result<()> {
    use std::os::unix::{fs::PermissionsExt, net::UnixListener};
    if socket.exists() { std::fs::remove_file(socket)?; }
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o660))?;
    serve_listener_to(listener,disks,readers()?)
}

fn worker_slots(ram_bytes: u64, cgroup_bytes: Option<u64>) -> usize {
    bodies(ram_bytes, cgroup_bytes).min(2)
}
/// How many requests' bodies fit this service's memory, four copies of each.
fn bodies(ram_bytes: u64, cgroup_bytes: Option<u64>) -> usize {
    let budget = cgroup_bytes.map_or(ram_bytes / 16, |limit| (ram_bytes / 16).min(limit / 2));
    (budget / (4 * MAX_BODY as u64)) as usize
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
    serve_listener_to(listener,disks,Vec::new())
}

/// The same, where the accounts `readers` may only read.
#[cfg(unix)]
pub fn serve_listener_to(listener:std::os::unix::net::UnixListener,disks:Vec<Option<Arc<Disk>>>,readers:Vec<u32>)->io::Result<()> {
    let disks = Arc::new(disks);
    // Limit body/response residency, not just pending socket count. Small
    // boxes serialize authority operations; larger boxes do two at once.
    let (ram, cgroup) = memory_limits();
    let (workers, all) = (worker_slots(ram, cgroup), bodies(ram, cgroup));
    if workers == 0 {
        // Not a crash loop: stay up, refuse each request before reading its
        // body, and let the status alert say why.
        eprintln!("ALERT: {MEMORY_FLOOR_MESSAGE}");
        return refuse_all(listener);
    }
    let (turns, places) = (Arc::new(Turns::new(workers, all)), Arc::new(Places { each: workers + 8, held: Mutex::default() }));
    for connection in listener.incoming() {
        // Waiting is part of the same deadline. Past its places a socket is
        // closed before its body is read or allocated.
        let Some(connection) = accepted(connection)? else { continue };
        let reader = is_reader(&connection,&readers);
        let mut stream = crate::coverage::DeadlineStream::new(connection,std::time::Duration::from_secs(60));
        let Some(place) = Places::take(&places, None) else { continue };
        let (disks, turns, places) = (disks.clone(), turns.clone(), places.clone());
        // no thread to be had: closed as well, and the caller asks again
        let _ = std::thread::Builder::new().spawn(move || {
            // kept until the answer is written: that is in memory too
            let (mut unread, mut waits, mut works) = (Some(place), None, None);
            let result = (|| {
                let req: Request = serde_json::from_slice(&frame(&mut stream, MAX_HEADER)?).map_err(invalid)?;
                let limit=if matches!(req.op,Op::Put|Op::Commit|Op::CommitListed|Op::Certificate|Op::SharedAuthorization){MAX_BODY}else{0};
                let Some(disk) = disks.get(req.disk as usize).and_then(Option::as_ref) else {
                    drain(&mut stream, limit)?;
                    return Err(io::Error::new(io::ErrorKind::NotFound, "retention disk unavailable"));
                };
                // among those of its disk from here on, no longer of those
                // unread; one refused there keeps that place to its end
                waits = Places::take(&places, Some(req.disk));
                if waits.is_some() { unread = None; }
                let turn = if waits.is_some() { turns.take(req.disk, stream.deadline()) } else { Err(io::Error::other("too many wait for that disk")) };
                works = match turn { Ok(turn) => Some(turn), Err(busy) => { drain(&mut stream, limit)?; return Err(busy); } };
                let body = frame(&mut stream, limit)?;
                // the whole request is off the socket first: the caller reads this
                // answer instead of a broken pipe
                if reader && !req.op.only_reads() {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "this program may only read the store"));
                }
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
            drop((works, waits, unread));
        });
    }
    Ok(())
}

/// A connection that broke off, or that there is no room for now, is that one's
/// loss and not the service's end.
#[cfg(unix)]
fn accepted<T>(connection: io::Result<T>) -> io::Result<Option<T>> {
    use rustix::io::Errno;
    match connection {
        Ok(connection) => Ok(Some(connection)),
        Err(e) if [Errno::MFILE, Errno::NFILE, Errno::CONNABORTED, Errno::INTR, Errno::NOMEM].iter().any(|n| e.raw_os_error() == Some(n.raw_os_error())) => {
            eprintln!("a connection was not taken: {e}");
            std::thread::sleep(std::time::Duration::from_millis(100));
            Ok(None)
        },
        Err(e) => Err(e),
    }
}

/// How many requests may wait, of each disk (`None`: not read yet, so nobody
/// knows), so that those for one that does not answer leave room for the rest.
#[cfg(unix)]
struct Places { each: usize, held: Mutex<BTreeMap<Option<u64>, usize>> }
#[cfg(unix)]
struct Place(Arc<Places>, Option<u64>);
#[cfg(unix)]
impl Places {
    fn take(places: &Arc<Places>, of: Option<u64>) -> Option<Place> {
        let mut held = places.held.lock().unwrap_or_else(|e| e.into_inner());
        let n = held.entry(of).or_default();
        if *n >= places.each { return None; }
        *n += 1;
        Some(Place(places.clone(), of))
    }
}
#[cfg(unix)]
impl Drop for Place {
    fn drop(&mut self) {
        let mut held = self.0.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = held.get_mut(&self.1) { *n -= 1; if *n == 0 { held.remove(&self.1); } }
    }
}

/// Who works on a disk now, each with a body in memory: `most` at once. A disk
/// that failed can keep its caller for ever (a pulled one: a listing never came
/// back out of the kernel), and with it the turn: after `LENT` that one counts for its own disk
/// alone, and the others go on. Never more than `all` hold one together, however
/// many disks are slow: out of memory, every disk of the box would stop.
#[cfg(unix)]
struct Turns { most: usize, all: usize, at: Mutex<Vec<(u64, std::time::Instant)>>, next: std::sync::Condvar }
#[cfg(unix)]
const LENT: std::time::Duration = std::time::Duration::from_millis(500);
/// A disk silent this long is not waited for: whoever asks one disk after
/// another gets on to the next.
#[cfg(unix)]
const STUCK: std::time::Duration = std::time::Duration::from_secs(20);
#[cfg(unix)]
struct Turn<'a>(&'a Turns, (u64, std::time::Instant));
#[cfg(unix)]
impl Turns {
    fn new(most: usize, all: usize) -> Turns { Turns { most, all: all.max(most + 1), at: Mutex::default(), next: std::sync::Condvar::new() } }
    fn take(&self, disk: u64, until: std::time::Instant) -> io::Result<Turn<'_>> {
        let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        let mut full = None;
        loop {
            let now = std::time::Instant::now();
            // a moment for one of them to end, and no longer: they may be stuck
            let until = if at.len() < self.all { full = None; until } else { until.min(*full.get_or_insert(now + LENT)) };
            let live: Vec<_> = at.iter().filter(|(_, since)| now - *since < LENT).collect();
            if at.len() < self.all && live.len() < self.most && at.iter().filter(|(d, _)| *d == disk).count() < self.most {
                at.push((disk, now));
                return Ok(Turn(self, (disk, now)));
            }
            if at.iter().filter(|(d, since)| *d == disk && now - *since >= STUCK).count() >= self.most {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "that disk does not answer"));
            }
            if now >= until { return Err(io::Error::new(io::ErrorKind::TimedOut, if at.len() < self.all { "that disk does not answer" } else { "busy: too many disks are slow" })); }
            // until one ends, or the next of them no longer counts
            let stuck = at.iter().filter(|(d, _)| *d == disk).map(|(_, since)| *since + STUCK).filter(|t| *t > now);
            let wake = live.iter().map(|(_, since)| *since + LENT).chain(stuck).min().unwrap_or(until).min(until);
            at = self.next.wait_timeout(at, wake.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}
#[cfg(unix)]
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut at = self.0.at.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = at.iter().position(|t| *t == self.1) { at.swap_remove(i); }
        self.0.next.notify_all();
    }
}

/// Takes a refused request's body off the socket without keeping it, so the
/// caller reads the answer instead of a broken pipe. Not for long: it keeps a
/// place from others, and a caller on this box has its body ready.
#[cfg(unix)]
fn drain(stream:&mut crate::coverage::DeadlineStream,limit:usize)->io::Result<()> {
    stream.within(std::time::Duration::from_secs(2));
    let mut n=[0;8];stream.read_exact(&mut n)?;let n=u64::from_le_bytes(n);
    if n>limit as u64{return Err(invalid("retention frame exceeds limit"));}
    io::copy(&mut stream.take(n),&mut io::sink())?;Ok(())
}

#[cfg(unix)]
fn refuse_all(listener:std::os::unix::net::UnixListener)->io::Result<()> {
    for connection in listener.incoming() {
        let Some(connection)=accepted(connection)? else {continue};
        let mut stream=crate::coverage::DeadlineStream::new(connection,std::time::Duration::from_secs(5));
        let drained=frame(&mut stream,MAX_HEADER).and_then(|_|drain(&mut stream,MAX_BODY));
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
    // a disk pulled out of a box: a listing of it never came back out of the
    // kernel, and it held the one worker every disk of the box was served by
    #[cfg(unix)]
    #[test]
    fn a_disk_that_hangs_holds_up_no_other(){
        let (stuck,well)=(tempfile::tempdir().unwrap(),tempfile::tempdir().unwrap());
        let disk=|dir:&tempfile::TempDir|{let store=Arc::new(DirStore::create_local(dir.path()).unwrap());store.put("o/a/x",b"here").unwrap();Some(Arc::new(Disk::new(store,0)))};
        let disks=vec![disk(&stuck),disk(&well)];
        // a read of this name waits until somebody writes to it
        let name=stuck.path().join(".retained-v1/names/aa/name");std::fs::create_dir_all(name.parent().unwrap()).unwrap();
        rustix::fs::mknodat(rustix::fs::CWD,&name,rustix::fs::FileType::Fifo,rustix::fs::Mode::from_raw_mode(0o600),0).unwrap();
        let socket=well.path().join("authority.sock");
        let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move||serve_listener(listener,disks).unwrap());
        let list=|disk|{let client=DirStore::remote(well.path(),&socket,disk);loop{match client.list_page("o/a/","",8){Err(e) if e.to_string().contains("pending")=>{},answer=>break answer}}};
        std::thread::scope(|s|{
            // more of them than there are workers
            let hung:Vec<_>=(0..6).map(|_|s.spawn(||list(0))).collect();
            let writer=loop{use std::os::unix::fs::OpenOptionsExt;match std::fs::OpenOptions::new().write(true).custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32).open(&name){Ok(f)=>break f,Err(_)=>std::thread::sleep(std::time::Duration::from_millis(5))}};
            let (said,on)=std::sync::mpsc::channel();
            let list=&list;s.spawn(move||{let _=said.send(list(1).unwrap());});
            let answered=on.recv_timeout(std::time::Duration::from_secs(1));
            // the disk is back: each of those that waited for it is answered
            std::fs::write(stuck.path().join("aside"),b"o/a/x").unwrap();std::fs::rename(stuck.path().join("aside"),&name).unwrap();
            drop(writer);
            for one in hung {one.join().unwrap().unwrap();}
            assert_eq!(answered.expect("the other disk waits for the one that hangs"),["o/a/x"]);
        });
    }
    // a key looked up on each disk in turn waited a minute for the one that hangs
    #[cfg(unix)]
    #[test]
    fn a_disk_that_hung_a_while_is_refused_at_once(){
        let turns=Turns::new(2,5);
        let soon=||std::time::Instant::now()+std::time::Duration::from_secs(60);
        let long_ago=std::time::Instant::now()-STUCK;
        turns.at.lock().unwrap().push((0,long_ago));
        assert!(turns.take(0,soon()).is_ok(),"it may hold two");
        turns.at.lock().unwrap().push((0,long_ago));
        let asked=std::time::Instant::now();
        assert!(turns.take(0,soon()).is_err());
        assert!(asked.elapsed()<std::time::Duration::from_secs(1));
        assert!(turns.take(1,soon()).is_ok());
    }
    // each disk that is slow would have held bodies of its own, until the
    // service was out of memory and every disk stopped
    #[cfg(unix)]
    #[test]
    fn however_many_disks_are_slow_their_bodies_fit_the_memory(){
        let gib=1u64<<30;
        // the smallest box that stores, with the fifth of its memory the service may have
        let (ram,cgroup)=(2*gib,2*gib/5);
        let turns=Turns::new(worker_slots(ram,Some(cgroup)),bodies(ram,Some(cgroup)));
        assert!((turns.all*4*MAX_BODY) as u64<=cgroup*3/5,"{} bodies at once",turns.all);
        let soon=||std::time::Instant::now()+std::time::Duration::from_secs(60);
        let mut slow=Vec::new();
        for disk in 0..turns.all as u64 {slow.push(turns.take(disk,soon()).ok().unwrap());}
        // one slow disk more than may hold any, then one that is well
        for disk in [7,8] {
            let asked=std::time::Instant::now();
            let busy=turns.take(disk,soon()).err().unwrap();
            assert!(busy.to_string().starts_with("busy"),"{busy}");
            assert!(asked.elapsed()<std::time::Duration::from_secs(2));
        }
        assert_eq!(turns.at.lock().unwrap().len(),turns.all);
        slow.pop();
        assert!(turns.take(8,soon()).is_ok());
    }
    // one refused for its disk's sake was counted nowhere while its body came:
    // threads and connections without a limit, up to the end of the service
    #[cfg(unix)]
    #[test]
    fn many_callers_of_a_disk_that_hangs_stay_few_and_the_others_are_answered(){
        let (stuck,well)=(tempfile::tempdir().unwrap(),tempfile::tempdir().unwrap());
        let disk=|dir:&tempfile::TempDir|{let store=Arc::new(DirStore::create_local(dir.path()).unwrap());store.put("o/a/x",b"here").unwrap();Some(Arc::new(Disk::new(store,0)))};
        let disks=vec![disk(&stuck),disk(&well)];
        let socket=well.path().join("authority.sock");
        let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move||serve_listener(listener,disks).unwrap());
        // the first keep the disk's turns, their bodies never come whole
        let mut held:Vec<_>=(0..60).filter_map(|_|{
            let mut stream=std::os::unix::net::UnixStream::connect(&socket).unwrap();
            write_frame(&mut stream,&json_limit(&Client::new(socket.clone(),0).request(Op::Put,"o/a/y"),MAX_HEADER).unwrap()).ok()?;
            stream.write_all(&1_000_000u64.to_le_bytes()).ok()?;
            std::thread::sleep(std::time::Duration::from_millis(10));Some(stream)
        }).collect();
        // those still open have a thread each: the unread ones' places and the disk's
        held.retain_mut(|stream|{stream.set_read_timeout(Some(std::time::Duration::from_millis(1))).unwrap();
            matches!(stream.read(&mut [0]),Err(e) if matches!(e.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::TimedOut))});
        assert!(held.len()<=2*(authority_workers()+8),"{} held",held.len());
        // closed unread while the refused ones have the places: it asks again, as callers do
        let asked=std::time::Instant::now();let client=Client::new(socket.clone(),1);
        while client.call(client.request(Op::Get,"o/a/x"),&[]).ok().as_deref()!=Some(b"here") {
            assert!(asked.elapsed()<std::time::Duration::from_secs(10),"the other disk is not answered");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    #[cfg(unix)]
    #[test]
    fn a_connection_there_is_no_room_for_does_not_end_the_service(){
        use rustix::io::Errno;
        for passing in [Errno::MFILE,Errno::NFILE,Errno::CONNABORTED,Errno::INTR,Errno::NOMEM] {
            assert!(accepted::<()>(Err(passing.into())).unwrap().is_none(),"{passing}");
        }
        assert!(accepted::<()>(Err(Errno::BADF.into())).is_err());
        assert_eq!(accepted(Ok(1)).unwrap(),Some(1));
    }
    // a place was kept for every number a caller made up, with its threads
    #[cfg(unix)]
    #[test]
    fn a_disk_the_box_does_not_have_is_refused_before_it_waits(){
        let dir=tempfile::tempdir().unwrap();
        let store=Arc::new(DirStore::create_local(dir.path()).unwrap());
        let socket=dir.path().join("authority.sock");
        let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move||serve_listener(listener,vec![Some(Arc::new(Disk::new(store,0))),None]).unwrap());
        for disk in [1,2,u64::MAX] {
            let client=Client::new(socket.clone(),disk);
            // told so, and not by a broken pipe, with a body on its way
            let error=client.call(client.request(Op::Put,"o/a/x"),&vec![7;4_000_000]).unwrap_err();
            assert_eq!(error.kind(),io::ErrorKind::NotFound,"{error}");
        }
        // one number after another, each with a body that never comes: together
        // they get no more room than any connection nobody has read yet
        let held:Vec<_>=(100..130).filter_map(|disk|{
            let mut stream=std::os::unix::net::UnixStream::connect(&socket).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_millis(50))).unwrap();
            write_frame(&mut stream,&json_limit(&Client::new(socket.clone(),disk).request(Op::Put,"o/a/x"),MAX_HEADER).unwrap()).ok()?;
            match stream.read(&mut [0]) {Err(e) if matches!(e.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::TimedOut)=>Some(stream),_=>None}
        }).collect();
        assert!(held.len()<=authority_workers()+8,"{} held",held.len());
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
