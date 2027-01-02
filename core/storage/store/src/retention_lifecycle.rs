//! Authority-owned retirement journal. Call observation hooks under the same
//! filesystem lock as publication/deletion; never accept a caller's clock or
//! assertion that references are gone. Network evidence is collected outside
//! that lock and all barriers are checked again before unlinking.
use crate::{boxes::{atomic_write, DirStore}, retention, retention_queue as queue, time_evidence as time};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

const TASKS: &str = ".retained-v1/lifecycle";
fn read_string(path:impl AsRef<Path>)->io::Result<String>{String::from_utf8(crate::boxes::read_blob(path.as_ref(),4096)?).map_err(|e|io::Error::new(io::ErrorKind::InvalidData,e))}

fn read_bounded(path:impl AsRef<Path>)->io::Result<Vec<u8>>{retention::read_metadata_paced(path.as_ref(),&mut |_|{})}
fn bad(e: impl std::fmt::Display)->io::Error {io::Error::new(io::ErrorKind::InvalidData,e.to_string())}
fn key(name:&str)->String {blake3::hash(name.as_bytes()).to_hex().to_string()}
fn encoded<T:Serialize>(v:&T)->io::Result<Vec<u8>> {serde_json::to_vec(v).map_err(bad)}
fn remove(root:&Path,name:&str)->io::Result<()> {
    let path=retention::checked(root,name)?;
    match crate::nofollow::remove_file(&path) {Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)}
    retention::sync_parents(root,path.parent().unwrap())
}
fn read_optional(root:&Path,name:&str)->io::Result<Option<Vec<u8>>> {
    match read_bounded(retention::checked(root,name)?) {
        Ok(v)=>Ok(Some(v)),Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e),
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Record {
    Version {name:String,digest:String},
    Commit {predecessor:String, successor:String, certificate:String, pins_digest:String},
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {record:Record, retirement:String}
fn slot(record:&Record)->String {
    let identity=match record {Record::Version{name,digest}=>format!("version/{name}/{digest}"),
        Record::Commit{predecessor,..}=>format!("commit/{predecessor}")};
    format!("{TASKS}/{}",key(&identity))
}
fn start(root:&Path,record:Record,policy:&time::Policy)->io::Result<()> {
    let path=slot(&record);
    if let Some(bytes)=read_optional(root,&path)? {
        let previous:Task=serde_json::from_slice(&bytes).map_err(bad)?;
        if previous.record==record {return Ok(());}
        // A changed pin ledger/transition starts a fresh obligation; it can
        // never inherit an older interval from the same predecessor name.
    }
    let retirement=time::begin(root,&encoded(&record)?,policy)?;
    // the successor index entry first: a crash before the task leaves only
    // an entry that names no pending task, which lookups ignore
    if let Record::Commit{predecessor,successor,..}=&record {index_successor(root,successor,predecessor)?;}
    let name=path.strip_prefix(TASKS).unwrap().trim_start_matches('/').to_string();
    atomic_write(root,&path,&encoded(&Task{record,retirement:retirement.id})?,None)?;
    retention::sync_parents(root,&root.join(TASKS))?;
    queue::add(root,&name,0)
}

// Which pending commit retirements name a commit as their successor: one
// entry per (successor, predecessor), holding the predecessor's name. A hint
// only: the journal stays authoritative, and each entry is checked against
// the task slot it names. Built from the journal once, for journals older
// than the index (SUCCESSORS_READY marks it complete).
const SUCCESSORS: &str = ".retained-v1/successors";
const SUCCESSORS_READY: &str = ".retained-v1/successors-ready";
fn successor_entry(successor:&str,predecessor:&str)->String {format!("{SUCCESSORS}/{}/{}",key(successor),key(predecessor))}
fn index_successor(root:&Path,successor:&str,predecessor:&str)->io::Result<()> {
    let entry=successor_entry(successor,predecessor);
    if read_optional(root,&entry)?.is_some_and(|b|b==predecessor.as_bytes()) {return Ok(());}
    atomic_write(root,&entry,predecessor.as_bytes(),None)?;
    retention::sync_parents(root,root.join(&entry).parent().unwrap())
}
fn unindex_successor(root:&Path,record:&Record)->io::Result<()> {
    if let Record::Commit{predecessor,successor,..}=record {remove(root,&successor_entry(successor,predecessor))?;}
    Ok(())
}
// the index from the whole journal, once; the marker last, so a crash
// rebuilds again
fn ensure_successor_index(root:&Path)->io::Result<()> {
    if read_optional(root,SUCCESSORS_READY)?.is_some() {return Ok(());}
    match crate::nofollow::read_dir(retention::checked(root,TASKS)?) {
        Ok(entries)=>for entry in entries {
            let entry=entry?;
            if !entry.file_type()?.is_file(){continue;}
            let task:Task=serde_json::from_slice(&read_bounded(entry.path())?).map_err(bad)?;
            if let Record::Commit{predecessor,successor,..}=&task.record {index_successor(root,successor,predecessor)?;}
        },
        Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
        Err(e)=>return Err(e),
    }
    atomic_write(root,SUCCESSORS_READY,b"1",None)?;
    retention::sync_parents(root,&root.join(".retained-v1"))
}
fn intent(name:&str,digest:&str)->String {format!(".retained-v1/delete-intents/{}/{digest}",key(name))}
// the folder of a name's delete intents
#[cfg(target_os="linux")]
pub(crate) fn intent_key(name:&str)->String {key(name)}
fn validate_digest(digest:&str)->io::Result<[u8;32]> {
    hex::decode(digest).map_err(bad)?.try_into().map_err(|_|bad("invalid retained digest"))
}

/// A fresh publication makes this digest live again. A later retirement must
/// get a new post-commit time challenge, even if identical bytes existed before.
pub fn observe_publish(root:&Path,name:&str,digest:&str)->io::Result<()> {
    validate_digest(digest)?;
    // said, as it restarts a retention interval
    if read_optional(root,&intent(name,digest))?.is_some() {eprintln!("retention: {name} written again: its deletion is withdrawn");}
    remove(root,&intent(name,digest))?;
    remove(root,&version_retired_path(name,digest))?;
    remove(root,&slot(&Record::Version{name:name.into(),digest:digest.into()}))
}

// a purged version's journal: no delete intent, retirement or task is left
// for bytes that are gone (purge.rs)
pub(crate) fn forget_version(root:&Path,name:&str,digest:&str)->io::Result<()> {
    validate_digest(digest)?;
    remove(root,&intent(name,digest))?;
    remove(root,&version_retired_path(name,digest))?;
    remove(root,&slot(&Record::Version{name:name.into(),digest:digest.into()}))
}

/// Publish the replacement first. A crash before this hook leaks storage;
/// it cannot lose the old retained version or start its interval too early.
pub fn observe_replacement(root:&Path,name:&str,old_digest:&str,policy:&time::Policy)->io::Result<()> {
    validate_digest(old_digest)?;
    let live=read_optional(root,name)?;
    if live.as_ref().is_some_and(|b|blake3::hash(b).to_hex().as_str()==old_digest) {return Ok(());}
    retention::read(root,name,old_digest)?;
    start(root,Record::Version{name:name.into(),digest:old_digest.into()},policy)
}

/// Catalog deletion hides the user file. Pinned piece aliases stay readable
/// until the last recovery commit expires; this journal records cleanup intent.
pub fn observe_delete(root:&Path,name:&str,policy:&time::Policy)->io::Result<()> {
    for v in retention::versions_for_name(root,name)? {
        let path=intent(name,&v.digest);
        if read_optional(root,&path)?.is_none() {
            atomic_write(root,&path,name.as_bytes(),None)?;
            retention::sync_parents(root,root.join(&path).parent().unwrap())?;
            remove(root,&version_retired_path(name,&v.digest))?;
            // A new delete after republishing must restart the entire interval.
            remove(root,&slot(&Record::Version{name:name.into(),digest:v.digest.clone()}))?;
        }
        start(root,Record::Version{name:name.into(),digest:v.digest},policy)?;
    }
    Ok(())
}
fn pins_path(name:&str)->String {format!(".retained-v1/pins/{}",key(name))}
fn version_retired_path(name:&str,digest:&str)->String {format!(".retained-v1/retired-versions/{}",key(&format!("{name}/{digest}")))}
fn retired_path(name:&str)->String {format!(".retained-v1/retired-commits/{}",key(name))}
pub(crate) fn commit_retired(root:&Path,name:&str)->io::Result<bool> {
    Ok(read_optional(root,&retired_path(name))?.is_some())
}
struct Transition {
    owner:[u8;32], successor:String, sequence:u64,
    predecessors:Vec<String>, shared:bool,
}
fn admitted_certificate(root:&Path,name:&str)->io::Result<Transition> {
    let bytes=read_optional(root,&format!(".retained-v1/certificates/{}",key(name)))?
        .ok_or_else(||bad("retirement certificate was not admitted by this authority"))?;
    let (owner,successor,sequence,prefix,predecessors,shared)=if name.starts_with("s/") {
        let mut cert:crate::shared_recovery::Certificate=serde_json::from_slice(&bytes).map_err(bad)?;
        if cert.name().map_err(bad)?!=name {return Err(bad("shared certificate namespace mismatch"));}
        {let store=crate::boxes::DirStore::reading_local(root)?;let ns=cert.namespace.clone();cert.load(&crate::retention::list_fetch(&store,&ns)).map_err(bad)?;}
        let successor=format!("{}recovery/commits/{}",cert.namespace,hex::encode(cert.commit));
        let bytes=read_optional(root,&successor)?.ok_or_else(||bad("shared successor absent"))?;
        cert.verify_for_envelope(&bytes).map_err(bad)?;
        let envelope=crate::shared_recovery::Envelope::parse(&bytes).map_err(bad)?;
        (cert.owner(),successor,envelope.sequence,format!("{}recovery/commits/",cert.namespace),envelope.predecessors,true)
    } else {
        let cert:crate::recovery_certificate::Certificate=serde_json::from_slice(&bytes).map_err(bad)?;
        let relative=cert.name().map_err(bad)?;
        let namespace=name.strip_suffix(&relative).ok_or_else(||bad("certificate namespace mismatch"))?;
        if !namespace.is_empty() && namespace!=format!("o/{}/",hex::encode(cert.owner)){return Err(bad("certificate owner namespace mismatch"));}
        let successor=format!("{namespace}recovery/commits/{}",hex::encode(cert.commit));
        let bytes=read_optional(root,&successor)?.ok_or_else(||bad("successor commit absent"))?;
        let store=crate::boxes::DirStore::reading_local(root)?;
        cert.verify_for_envelope_with(&bytes,&crate::retention::list_fetch(&store,namespace)).map_err(bad)?;
        let (envelope,_)=crate::recovery::Envelope::parse(&bytes).map_err(bad)?;
        (cert.owner,successor,envelope.sequence,format!("{namespace}recovery/commits/"),
            envelope.predecessors.iter().map(|p|format!("{namespace}{p}")).collect(),false)
    };
    for predecessor in &predecessors {
        let digest=predecessor.strip_prefix(&prefix).ok_or_else(||bad("invalid predecessor namespace"))?;
        validate_digest(digest)?;
    }
    Ok(Transition{owner,successor,sequence,predecessors,shared})
}

/// An independently validating custodian may anchor this accepted transition
/// in its own state before the daemon completes expiry. This returns no claim
/// about elapsed time; the custodian must authenticate the predecessor against
/// its own receipt ledger and apply its own post-acceptance challenge policy.
pub fn validated_pending_retirement(root:&Path,name:&str)->io::Result<Option<(Vec<u8>,String)>> {
    let identity=Record::Commit{predecessor:name.into(),successor:String::new(),certificate:String::new(),pins_digest:String::new()};
    let Some(bytes)=read_optional(root,&slot(&identity))? else{return Ok(None)};
    let task:Task=serde_json::from_slice(&bytes).map_err(bad)?;
    let Record::Commit{predecessor,successor,certificate,pins_digest}=&task.record else{return Err(bad("invalid pending commit retirement"))};
    if predecessor!=name {return Err(bad("pending retirement identity mismatch"));}
    let transition=admitted_certificate(root,certificate)?;
    if transition.successor!=*successor || !transition.predecessors.contains(predecessor) {return Err(bad("pending successor mismatch"));}
    let Some(pins)=retention::open_ledger(root,predecessor)? else{return Ok(None)};
    if !pins.named_by(pins_digest) {return Err(bad("pending pin ledger changed"));}
    let old=read_optional(root,predecessor)?.ok_or_else(||bad("pending predecessor missing"))?;
    let (owner,sequence)=if transition.shared {
        let old=crate::shared_recovery::Envelope::parse(&old).map_err(bad)?;
        let next=read_optional(root,successor)?.ok_or_else(||bad("pending successor missing"))?;
        let next=crate::shared_recovery::Envelope::parse(&next).map_err(bad)?;
        if !next.verify_successor(&old) {return Err(bad("pending shared key discontinuity"));}
        (old.owner(),old.sequence)
    } else {
        let (old,account)=crate::recovery::Envelope::parse(&old).map_err(bad)?;
        (account.owner,old.sequence)
    };
    if owner!=transition.owner || sequence>=transition.sequence {return Err(bad("invalid pending predecessor"));}
    Ok(Some((encoded(&task.record)?,successor.clone())))
}

/// Only an admitted certificate may retire an immutable commit. Bootstrap
/// certificates cannot weaken an established namespace's protection policy.
/// Signed successors name predecessors; ordinary blob deletion cannot unpin them.
pub fn observe_certificate(root:&Path,name:&str,policy:&time::Policy)->io::Result<()> {
    let transition=admitted_certificate(root,name)?;
    for predecessor in &transition.predecessors {
        if commit_retired(root,predecessor)? {continue;}
        let Some(bytes)=read_optional(root,predecessor)? else {continue};
        let (owner,sequence)=if transition.shared {
            let old=crate::shared_recovery::Envelope::parse(&bytes).map_err(bad)?;
            let successor=read_optional(root,&transition.successor)?.ok_or_else(||bad("shared successor disappeared"))?;
            let next=crate::shared_recovery::Envelope::parse(&successor).map_err(bad)?;
            if !next.verify_successor(&old) {return Err(bad("shared successor lacks writer continuity"));}
            if crate::shared_recovery::name(&bytes).map_err(bad)?!=*predecessor {return Err(bad("predecessor identity changed"));}
            (old.owner(),old.sequence)
        } else {
            let (old,account)=crate::recovery::Envelope::parse(&bytes).map_err(bad)?;
            if !predecessor.ends_with(&crate::recovery::name(&bytes)) {return Err(bad("predecessor identity changed"));}
            (account.owner,old.sequence)
        };
        if owner!=transition.owner || sequence>=transition.sequence {return Err(bad("invalid predecessor owner or sequence"));}
        let Some(pins)=retention::open_ledger(root,predecessor)? else {return Err(bad("predecessor has no pin ledger"))};
        start(root,Record::Version{name:predecessor.clone(),digest:key_bytes(&bytes)},policy)?;
        start(root,Record::Commit{predecessor:predecessor.clone(),successor:transition.successor.clone(),certificate:name.into(),pins_digest:pins.identity().to_string()},policy)?;
    }
    Ok(())
}
fn key_bytes(bytes:&[u8])->String {blake3::hash(bytes).to_hex().to_string()}

#[derive(Clone,Debug,Default,Serialize,Deserialize)]
pub struct Status {pub pending:usize,pub reclaimed:usize,pub warnings:Vec<String>,#[serde(default)]pub pending_is_lower_bound:bool,#[serde(default)]pub reconciliation_pending:bool}
fn read_task(path:&Path)->io::Result<Task>{serde_json::from_slice(&read_bounded(path)?).map_err(bad)}
fn tasks(root:&Path)->io::Result<Vec<Task>> {
    let entries=match crate::nofollow::read_dir(retention::checked(root,TASKS)?){Ok(e)=>e,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(vec![]),Err(e)=>return Err(e)};
    let mut out=Vec::new();
    for entry in entries{let entry=entry?;if !entry.file_type()?.is_file(){return Err(bad("invalid lifecycle journal entry"));}let task=read_task(&entry.path())?;if entry.path()!=root.join(slot(&task.record)){return Err(bad("lifecycle identity mismatch"));}out.push(task);}
    Ok(out)
}
/// This local clock only suppresses early/repeated polling. It never supplies
/// evidence or authorizes deletion; corrupt scheduling can only delay cleanup.
pub fn retry_due(root:&Path,id:&str)->bool {
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let until=read_string(root.join(format!(".retained-v1/retirements/{id}/retry-after"))).ok().and_then(|s|s.parse::<u64>().ok()).unwrap_or(0);
    until<=now || until.saturating_sub(now)>86400
}
pub fn defer_retry(root:&Path,id:&str,seconds:u64)->io::Result<()> {
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    atomic_write(root,&format!(".retained-v1/retirements/{id}/retry-after"),now.saturating_add(seconds.min(86400)).to_string().as_bytes(),None)
}
fn write_status(store:&DirStore,status:&Status)->io::Result<()> {
    store.with_authority_lock(|s|{let bytes=encoded(status)?;if read_bounded(s.root().join(".retained-v1/lifecycle-status")).is_ok_and(|old|old==bytes){return Ok(());}atomic_write(s.root(),".retained-v1/lifecycle-status",&bytes,None)})
}
/// Under the authority lock, once signed time may allow it: reclaim what
/// `task` retires and drop it. None: republished or replaced meanwhile.
/// Some(false): not yet, by signed time or a reference.
fn finish(store:&DirStore,task:&Task,r:&time::Retirement,evidence:&time::Evidence,nonce:&[u8;32],pins:&mut retention::PinEvidence,read:&mut usize)->io::Result<Option<bool>> {
    store.with_authority_lock(|s| {
        let root=s.root();
        // A concurrent republish/delete may have replaced this task.
        let Some(now)=read_optional(root,&slot(&task.record))? else{return Ok(None)};
        let now:Task=serde_json::from_slice(&now).map_err(bad)?;
        if now.retirement!=task.retirement || now.record!=task.record{return Ok(None);}
        if !time::authorize(root,&r.id,evidence)? {return Ok(Some(false));}
        let anchor=r.start.as_ref().ok_or_else(||bad("missing time anchor"))?;
        let before=time::verify(&r.policy,&r.nonce,anchor)?;
        let after=time::verify(&r.policy,nonce,evidence)?;
        // what saves have pinned since the audit
        *read+=pins.catch_up(root,&mut |_|{})?;
        let done=reclaim(root,&task.record,&task.retirement,before.upper,after.lower,pins,&store.retention_policy)?;
        // the task first: a crash between leaves an index entry
        // naming no pending task, which lookups ignore
        if done {remove(root,&slot(&task.record))?;unindex_successor(root,&task.record)?;}
        Ok(Some(done))
    })
}
fn retirement_of(store:&DirStore,task:&Task)->io::Result<time::Retirement> {
    let r=store.with_authority_lock(|s|time::load(s.root(),&task.retirement))?;
    if r.record!=encoded(&task.record)? {return Err(bad("retirement record does not match lifecycle task"));}
    Ok(r)
}
/// Every pending retirement, at once. Safe with a caller-provided collector
/// because all returned evidence is independently authenticated using the
/// policy frozen at retirement. The daemon goes by `Cleaner` instead.
pub fn poll_with(store:&DirStore,mut collect:impl FnMut(&time::Policy,&[u8;32])->io::Result<time::Evidence>)->io::Result<Status> {
    let pending=store.with_authority_lock(|s|tasks(s.root()))?;
    let names=pending.iter().filter_map(|task|match &task.record{Record::Version{name,..}=>Some(name.clone()),_=>None}).collect();
    let mut audit=retention::PinAudit::begin(store.root(),names)?;
    let mut status=Status{pending:pending.len(),..Status::default()};
    // a purge a crash left part way finishes first
    if let Err(e)=store.with_authority_lock(|s|crate::purge::resume(s.root())) {status.warnings.push(format!("a public copy's purge did not finish: {e}"));}
    while !audit.advance(store.root(),&mut |_|{})? {}
    let mut pins=audit.finish()?;
    for task in pending {
        let result=(||->io::Result<bool>{
            let r=retirement_of(store,&task)?;
            if r.start.is_none() {
                let evidence=collect(&r.policy,&r.nonce)?;
                store.with_authority_lock(|s|time::anchor(s.root(),&r.id,evidence))?;
                return Ok(false);
            }
            let nonce=store.with_authority_lock(|s|time::new_expiry_challenge(s.root(),&r.id))?;
            let evidence=collect(&r.policy,&nonce)?;
            Ok(finish(store,&task,&r,&evidence,&nonce,&mut pins,&mut 0)?==Some(true))
        })();
        match result {Ok(true)=>{status.reclaimed+=1;status.pending-=1;},Ok(false)=>(),Err(e)=>{if e.kind()==io::ErrorKind::WouldBlock{status.reconciliation_pending=true;}status.warnings.push(format!("retention held: {e}"));}}
    }
    write_status(store,&status)?;
    Ok(status)
}

fn local_time()->u64 {std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()}
/// Journal entries put back in the queue per round, and how often the whole
/// journal is gone through for them (and once after each start).
const SWEEP_STEP:usize=256;
const SWEEP_EVERY:std::time::Duration=std::time::Duration::from_secs(86400);
/// Longer than this waiting for an audit, an item makes room for others.
const HELD_IN_HAND:std::time::Duration=std::time::Duration::from_secs(3600);

/// The daemon's cleanup of one disk: rounds over the retirements that are due
/// (`retention_queue`), each bounded in time and bytes.
#[derive(Default)]
pub struct Cleaner {
    /// signed time less this box's clock, as last seen: the clock only says
    /// when to look, and a wrong one is corrected by what looking finds
    offset:i64,
    sweep:Option<crate::nofollow::ReadDir>,
    swept:Option<std::time::Instant>,
    pins:Option<retention::PinEvidence>,
    waiting:std::collections::BTreeMap<String,std::time::Instant>,
}
impl Cleaner {
    /// `clock` is this box's (Unix seconds); `between` runs after each item,
    /// for the caller to give way to people's requests.
    pub fn round(&mut self,store:&DirStore,budget:queue::Budget,collect:&mut dyn FnMut(&time::Policy,&[u8;32])->io::Result<time::Evidence>,clock:&dyn Fn()->u64,between:&mut dyn FnMut())->io::Result<(queue::Round,Status)> {
        let started=std::time::Instant::now();
        let mut status=Status{pending_is_lower_bound:true,..Status::default()};
        // a purge a crash left part way finishes first
        if let Err(e)=store.with_authority_lock(|s|crate::purge::resume(s.root())) {status.warnings.push(format!("a public copy's purge did not finish: {e}"));}
        let sweeping=self.sweep(store,clock)?;
        let mut run=Run{cleaner:self,store,budget,collect,clock,between,started,bytes:0,batch:Default::default(),status};
        let mut round=queue::round(&mut run)?;
        let mut status=run.status;
        if sweeping && round==queue::Round::Idle {round=queue::Round::More;}
        status.reconciliation_pending=round!=queue::Round::Idle;
        write_status(store,&status)?;
        Ok((round,status))
    }
    pub fn round_now(&mut self,store:&DirStore,between:&mut dyn FnMut())->io::Result<queue::Round> {
        Ok(self.round(store,queue::ROUND,&mut time::collect,&local_time,between)?.0)
    }
    fn now(&self,clock:&dyn Fn()->u64)->u64 {clock().saturating_add_signed(self.offset)}
    /// One step of putting back in the queue what the journal holds and the
    /// queue may not: after a crash, or from before there was a queue.
    fn sweep(&mut self,store:&DirStore,clock:&dyn Fn()->u64)->io::Result<bool> {
        if self.sweep.is_none() {
            if self.swept.is_some_and(|at|at.elapsed()<SWEEP_EVERY) {return Ok(false);}
            self.sweep=match crate::nofollow::read_dir(retention::checked(store.root(),TASKS)?){Ok(e)=>Some(e),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
        }
        for _ in 0..SWEEP_STEP {
            let Some(entry)=self.sweep.as_mut().and_then(|entries|entries.next()) else {self.sweep=None;self.swept=Some(std::time::Instant::now());return Ok(false);};
            let path=entry?.path();
            let now=self.now(clock);
            store.with_authority_lock(|s| {
                let task=match read_task(&path){Ok(t)=>t,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
                // a damaged retirement is queued too, to be reported
                let at=time::load(s.root(),&task.retirement).and_then(|r|look_at(s.root(),&r,now)).unwrap_or(0);
                queue::add(s.root(),&path.file_name().ok_or_else(||bad("unnamed task"))?.to_string_lossy(),at)
            })?;
        }
        Ok(true)
    }
}
/// The signed time from which `r` may go; None before it is anchored.
fn signed_due(r:&time::Retirement)->io::Result<Option<u64>> {
    let Some(start)=&r.start else{return Ok(None)};
    Ok(Some(time::verify(&r.policy,&r.nonce,start)?.upper.saturating_add(commonty_storage_core::retention::MINIMUM_SECONDS)))
}
/// When to look next: when due, or when last put off to, whichever is later.
fn look_at(root:&Path,r:&time::Retirement,now:u64)->io::Result<u64> {
    let put_off=read_string(root.join(format!(".retained-v1/retirements/{}/retry-after",r.id))).ok().and_then(|s|s.parse::<u64>().ok())
        // a time written by a clock far ahead must not hold anything for good
        .filter(|&at|at<=now.saturating_add(86400)).unwrap_or(0);
    Ok(signed_due(r)?.unwrap_or(0).max(put_off))
}

struct Item {bucket:u64,key:String,task:Task}
struct Run<'a> {
    cleaner:&'a mut Cleaner, store:&'a DirStore, budget:queue::Budget,
    collect:&'a mut dyn FnMut(&time::Policy,&[u8;32])->io::Result<time::Evidence>,
    clock:&'a dyn Fn()->u64, between:&'a mut dyn FnMut(),
    started:std::time::Instant, bytes:u64,
    /// the names of the versions in hand, audited together
    batch:std::collections::BTreeSet<String>,
    status:Status,
}
impl Run<'_> {
    fn now(&self)->u64 {self.cleaner.now(self.clock)}
    fn put_off(&self,item:&Item,at:u64)->io::Result<()> {
        self.store.with_authority_lock(|s| {
            let root=s.root();
            atomic_write(root,&format!(".retained-v1/retirements/{}/retry-after",item.task.retirement),at.to_string().as_bytes(),None)?;
            queue::add(root,&item.key,at)?;
            if queue::bucket(at)!=item.bucket {queue::remove(root,&item.key,item.bucket)?;}
            Ok(())
        })
    }
    /// Signed time as seen in evidence just collected.
    fn learn(&mut self,policy:&time::Policy,nonce:&[u8;32],evidence:&time::Evidence)->io::Result<()> {
        let signed=time::verify(policy,nonce,evidence)?.lower;
        self.cleaner.offset=(signed as i64).saturating_sub((self.clock)() as i64);
        Ok(())
    }
    /// The independent pin audit of the versions in hand, kept while no ledger
    /// changes.
    fn audit(&mut self,name:&str)->io::Result<()> {
        if self.cleaner.pins.as_ref().is_some_and(|p|p.covers(name)) {return Ok(());}
        self.cleaner.pins=None;
        let mut audit=retention::PinAudit::begin_following(self.store.root(),self.batch.clone())?;
        let mut pace=ReadPacer::new(10*1024*1024);
        let bytes=&mut self.bytes;
        while !audit.advance(self.store.root(),&mut |n|{*bytes+=n as u64;pace.charge(n)})? {(self.between)();}
        self.cleaner.pins=Some(audit.finish()?);
        Ok(())
    }
    /// Ok(None): signed time cannot be had.
    fn look(&mut self,item:&Item)->io::Result<Option<()>> {
        let r=retirement_of(self.store,&item.task)?;
        let now=self.now();
        let at=look_at(self.store.root(),&r,now)?;
        if at>now {self.put_off(item,at)?;return Ok(Some(()));}
        let Some(due)=signed_due(&r)? else {
            let evidence=match (self.collect)(&r.policy,&r.nonce){Ok(e)=>e,Err(e)=>return self.without_time(item,e)};
            let anchored=self.store.with_authority_lock(|s|time::anchor(s.root(),&r.id,evidence.clone()))?;
            self.learn(&r.policy,&r.nonce,&evidence)?;
            let due=signed_due(&anchored)?.ok_or_else(||bad("anchor not kept"))?;
            self.put_off(item,due)?;
            return Ok(Some(()));
        };
        // evidence that already showed the interval over still does: time
        // only goes on, so an item that waited asks nobody again
        let base=format!(".retained-v1/retirements/{}",r.id);
        let stored=(||->Option<([u8;32],time::Evidence)>{
            let nonce=read_bounded(self.store.root().join(format!("{base}/expiry-nonce"))).ok()?.try_into().ok()?;
            let evidence=serde_json::from_slice(&read_bounded(self.store.root().join(format!("{base}/expiry-evidence"))).ok()?).ok()?;
            time::expired(&r,&nonce,&evidence).ok()?.then_some((nonce,evidence))
        })();
        let (nonce,evidence)=match stored {Some(kept)=>kept,None=>{
            let nonce=self.store.with_authority_lock(|s|time::new_expiry_challenge(s.root(),&r.id))?;
            let evidence=match (self.collect)(&r.policy,&nonce){Ok(e)=>e,Err(e)=>return self.without_time(item,e)};
            self.learn(&r.policy,&nonce,&evidence)?;
            if !time::expired(&r,&nonce,&evidence)? {self.put_off(item,due.max(self.now().saturating_add(600)))?;return Ok(Some(()));}
            (nonce,evidence)
        }};
        if let Record::Version{name,..}=&item.task.record {
            self.audit(name)?;
            self.bytes+=std::fs::symlink_metadata(self.store.root().join(name)).map_or(0,|m|m.len());
        }
        // a commit's retirement asks nothing of the audit
        let mut none;
        let pins=match (&item.task.record,&mut self.cleaner.pins) {(Record::Version{..},Some(pins))=>pins,_=>{none=retention::PinAudit::begin(self.store.root(),Default::default())?.finish()?;&mut none}};
        let mut read=0;
        let done=finish(self.store,&item.task,&r,&evidence,&nonce,pins,&mut read)?;
        self.bytes+=read as u64;
        // a commit gone releases what it pinned: the next audit says so
        if done==Some(true) && matches!(item.task.record,Record::Commit{..}) {self.cleaner.pins=None;}
        match done {
            Some(true)=>{queue::remove(self.store.root(),&item.key,item.bucket)?;self.status.reclaimed+=1;},
            // replaced meanwhile: the new obligation has its own entry
            None=>self.put_off(item,self.now().saturating_add(600))?,
            // still referred to: looked at again the less often the longer it is
            Some(false)=>{let now=self.now();self.put_off(item,now.saturating_add((now.saturating_sub(due)/2).clamp(600,86400)))?;},
        }
        Ok(Some(()))
    }
    fn without_time(&mut self,item:&Item,e:io::Error)->io::Result<Option<()>> {
        self.warn(format!("retention held: {e}"));
        self.put_off(item,self.now().saturating_add(3600))?;
        Ok(None)
    }
    fn warn(&mut self,warning:String) {
        if self.status.warnings.len()<8 && !self.status.warnings.contains(&warning) {self.status.warnings.push(warning);}
    }
}
impl queue::Work for Run<'_> {
    type Item=Item;
    fn take(&mut self,max:usize)->io::Result<Vec<Item>> {
        let mut items=Vec::new();
        while items.is_empty() {
            let due=queue::due(self.store.root(),self.now(),max)?;
            if due.is_empty() {break;}
            for (bucket,key) in due {
                let path=retention::checked(self.store.root(),&format!("{TASKS}/{key}"))?;
                match self.store.with_authority_lock(|_|read_task(&path)) {
                    Ok(task)=>items.push(Item{bucket,key,task}),
                    Err(e) if e.kind()==io::ErrorKind::NotFound=>queue::remove(self.store.root(),&key,bucket)?,
                    Err(e)=>{self.warn(format!("retention held: {e}"));queue::remove(self.store.root(),&key,bucket)?;},
                }
            }
        }
        // commits first: retiring one releases the pins its versions wait for
        items.sort_by_key(|i|matches!(i.task.record,Record::Version{..}));
        self.batch=items.iter().filter_map(|i|match &i.task.record{Record::Version{name,..}=>Some(name.clone()),_=>None}).collect();
        let digests=items.iter().filter_map(|i|match &i.task.record{Record::Version{digest,..}=>Some(digest.clone()),_=>None}).collect();
        retention::keep_sweeps(self.store.root(),&digests);
        self.status.pending=self.status.pending.max(items.len());
        Ok(items)
    }
    fn step(&mut self,item:&Item)->queue::Step {
        // a commit goes only after the ones it replaced: those first, however
        // the queue has them
        match self.older_first(item) {
            Ok(Some(queue::Step::Stop))=>return queue::Step::Stop,
            Err(e)=>self.warn(format!("retention held: {e}")),
            _=>{}
        }
        self.one(item)
    }
    fn spent(&mut self)->bool {self.started.elapsed()>=self.budget.time || self.bytes>=self.budget.bytes}
}
impl Run<'_> {
    /// Everything pending that must go before `item`, oldest first, while the
    /// budget lasts.
    fn older_first(&mut self,item:&Item)->io::Result<Option<queue::Step>> {
        let name=match &item.task.record {
            Record::Commit{predecessor,..}=>predecessor,
            Record::Version{name,..} if retention::commit_namespace(name).is_some()=>name,
            _=>return Ok(None),
        };
        // each found names the one before it; the last found is the oldest
        let mut older=Vec::new();
        let mut seen=std::collections::BTreeSet::new();
        let mut names=vec![name.clone()];
        while let Some(name)=names.pop() {
            for (key,task) in self.store.with_authority_lock(|s|waiting_on(s.root(),&name))? {
                if !seen.insert(key.clone()) {continue;}
                if let Record::Commit{predecessor,..}=&task.record {names.push(predecessor.clone());}
                older.push((key,task));
            }
        }
        for (key,task) in older.into_iter().rev() {
            let r=retirement_of(self.store,&task)?;
            let at=look_at(self.store.root(),&r,self.now())?;
            // not due, or put off: what follows it waits too
            if at>self.now() {continue;}
            let step=self.one(&Item{bucket:queue::bucket(at),key,task});
            if matches!(step,queue::Step::Stop) || self.started.elapsed()>=self.budget.time {return Ok(Some(step));}
        }
        Ok(None)
    }
    fn one(&mut self,item:&Item)->queue::Step {
        let step=match self.look(item) {
            Ok(Some(()))=>{self.cleaner.waiting.remove(&item.key);queue::Step::Moved},
            Ok(None)=>queue::Step::Stop,
            Err(e) if e.kind()==io::ErrorKind::WouldBlock=>{
                self.warn(format!("retention held: {e}"));
                let since=*self.cleaner.waiting.entry(item.key.clone()).or_insert_with(std::time::Instant::now);
                if since.elapsed()<HELD_IN_HAND {queue::Step::Waiting} else {
                    self.cleaner.waiting.remove(&item.key);
                    let _=self.put_off(item,self.now().saturating_add(3600));
                    queue::Step::Moved
                }
            },
            Err(e)=>{
                self.warn(format!("retention held: {e}"));
                match self.put_off(item,self.now().saturating_add(3600)) {Ok(())=>queue::Step::Moved,Err(_)=>queue::Step::Stop}
            },
        };
        (self.between)();
        step
    }
}

// Whether a pending commit retirement names `name` as its successor
fn successor_pending(root:&Path,name:&str)->io::Result<bool> {
    Ok(!waiting_on(root,name)?.is_empty())
}
// The pending commit retirements that name `name` as their successor, so go
// before it: the index's entries for it, each checked against the task slot
// it names
fn waiting_on(root:&Path,name:&str)->io::Result<Vec<(String,Task)>> {
    ensure_successor_index(root)?;
    let dir=format!("{SUCCESSORS}/{}",key(name));
    let entries=match crate::nofollow::read_dir(retention::checked(root,&dir)?){Ok(e)=>e,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(vec![]),Err(e)=>return Err(e)};
    let mut out=Vec::new();
    for entry in entries {
        let entry=entry?;
        let predecessor=read_string(entry.path())?;
        let identity=Record::Commit{predecessor,successor:String::new(),certificate:String::new(),pins_digest:String::new()};
        let Some(bytes)=read_optional(root,&slot(&identity))? else {continue};
        let task:Task=serde_json::from_slice(&bytes).map_err(bad)?;
        if matches!(&task.record,Record::Commit{successor,..} if successor==name){
            let slot=slot(&task.record);
            out.push((slot[TASKS.len()+1..].to_string(),task));
        }
    }
    Ok(out)
}

// The certificates of a commit, by its name: what goes with it. One entry for
// each, holding the certificate's name.
const CERTIFIED: &str = ".retained-v1/certified";
// which certificates name a chunk of a list, so that one still read stays
pub(crate) fn cited(root:&Path)->std::path::PathBuf {root.join(".retained-v1/cited-reference-index")}
fn open_cited(root:&Path)->io::Result<crate::reference_index::ReferenceIndex> {
    use crate::reference_index::ReferenceIndex;
    let path=cited(root);
    if path.join("root").exists() {if let Ok(index)=ReferenceIndex::open(&path,true) {return Ok(index);}crate::nofollow::remove_file(path.join("root"))?;}
    // made again from the certificates themselves
    let mut index=ReferenceIndex::open(&path,true)?;index.begin_batch()?;
    match crate::nofollow::read_dir(retention::checked(root,".retained-v1/certificates")?) {
        Ok(entries)=>for entry in entries {
            let entry=entry?;
            // a shared space's is another kind, and its chunks stay
            if let Ok(cert)=serde_json::from_slice::<crate::recovery_certificate::Certificate>(&read_bounded(entry.path())?) {
                cite(&mut index,&entry.file_name().to_string_lossy(),&format!("o/{}",hex::encode(cert.owner)),&cert)?;
            }
        },
        Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
        Err(e)=>return Err(e),
    }
    index.commit_batch()?;Ok(index)
}
fn chunks_of(cert:&crate::recovery_certificate::Certificate)->Vec<String> {
    cert.requirement_list.iter().chain(&cert.group_list).chain(cert.receipts.iter().filter_map(|r|r.dependency_list.as_ref())).flat_map(|l|&l.chunks).map(|c|c.name()).collect()
}
// by the chunk's name without its account's prefix: chunks are named by their
// content, so another account's only keeps one longer
fn cite(index:&mut crate::reference_index::ReferenceIndex,id:&str,owner:&str,cert:&crate::recovery_certificate::Certificate)->io::Result<()> {
    index.replace(id,owner,&chunks_of(cert))
}
/// Certificates that are gone name nothing any more.
pub(crate) fn uncite(root:&Path,ids:&[String])->io::Result<()> {
    if ids.is_empty() || !cited(root).join("root").exists() {return Ok(());}
    let mut index=open_cited(root)?;
    for id in ids {index.remove(id)?;}
    Ok(())
}
pub(crate) fn note_certified(root:&Path,certificate:&str,bytes:&[u8])->io::Result<()> {
    if certificate.starts_with("s/") {return Ok(());}
    let cert:crate::recovery_certificate::Certificate=serde_json::from_slice(bytes).map_err(bad)?;
    let prefix=retention::certificate_namespace(certificate).filter(|n|!n.is_empty()).map_or(String::new(),|n|format!("{n}/"));
    let path=format!("{CERTIFIED}/{}/{}",key(&format!("{prefix}{}{}",crate::recovery::PREFIX,hex::encode(cert.commit))),key(certificate));
    if read_optional(root,&path)?.is_some() {return Ok(());}
    // the chunks first: an entry with no note keeps one longer, never less long
    cite(&mut open_cited(root)?,&key(certificate),&format!("o/{}",hex::encode(cert.owner)),&cert)?;
    atomic_write(root,&path,certificate.as_bytes(),None)?;
    retention::sync_parents(root,root.join(&path).parent().unwrap())
}
/// What only `commit`, about to go, had a use for: its certificates, which
/// prove nothing without it, and the chunks of its catalog and its lists that
/// no other commit or certificate names. No device deletes them, so they are
/// deleted here, with ninety days of their own. A shared space's stay: its
/// certificates read them.
fn let_go(root:&Path,commit:&str,pins:&crate::pin_ledger::Stored,policy:&time::Policy)->io::Result<()> {
    if commit.starts_with("s/") {return Ok(());}
    let account=commit.split_once(crate::recovery::PREFIX).map_or("",|(p,_)|p);
    let folder=format!("{CERTIFIED}/{}",key(commit));
    let mut certificates=Vec::new();
    match crate::nofollow::read_dir(retention::checked(root,&folder)?) {
        Ok(entries)=>for entry in entries {certificates.push(read_string(entry?.path())?);},
        Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
        Err(e)=>return Err(e),
    }
    let mut chunks=std::collections::BTreeSet::new();
    for name in &certificates {
        if let Some(bytes)=read_optional(root,&format!(".retained-v1/certificates/{}",key(name)))? {
            chunks.extend(chunks_of(&serde_json::from_slice(&bytes).map_err(bad)?));
        }
    }
    let prefix=format!("{account}{}",crate::recovery::METADATA_PREFIX);
    pins.each(&mut |d|{if d.0.starts_with(&prefix){chunks.insert(d.0[account.len()..].to_string());}Ok(())})?;
    let own=key(commit);let ids:Vec<String>=certificates.iter().map(|c|key(c)).collect();
    if !chunks.is_empty() {
        let pinned=crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(root),false)?;
        if !pinned.current(&root.join(".retained-v1/pins"))? {return Err(io::Error::new(io::ErrorKind::WouldBlock,"pin index reconciliation pending"));}
        let named=open_cited(root)?;
        for chunk in chunks {
            let mut other=false;
            pinned.each_reference(&format!("{account}{chunk}"),&mut |ledger|{other|=ledger!=own;Ok(!other)})?;
            if !other {named.each_reference(&chunk,&mut |id|{other|=!ids.iter().any(|i|i==id);Ok(!other)})?;}
            if !other {observe_delete(root,&format!("{account}{chunk}"),policy)?;}
        }
    }
    for name in &certificates {observe_delete(root,name,policy)?;}
    uncite(root,&ids)?;
    for id in &ids {remove(root,&format!("{folder}/{id}"))?;}
    if !ids.is_empty() {crate::nofollow::remove_dir(root.join(&folder))?;}
    Ok(())
}
// Whether a certificate still names this chunk of a list: one saved again after
// it was let go stays
fn still_cited(root:&Path,name:&str)->io::Result<bool> {
    let Some(at)=name.find(crate::recovery::METADATA_PREFIX).filter(|_|!name.starts_with("s/")) else {return Ok(false)};
    open_cited(root)?.referenced(&name[at..])
}
/// Called only after signed time authorization, under the authority lock.
fn reclaim(root:&Path,record:&Record,retirement_id:&str,retirement_upper:u64,current_lower:u64,pins:&retention::PinEvidence,policy:&time::Policy)->io::Result<bool> {
    match record {
        Record::Version{name,digest}=>{
            let bytes=validate_digest(digest)?;
            // A commit still named as the successor of a pending retirement
            // stays: that retirement verifies its certificate against it
            // (its own retirement, below, waits the same way)
            if retention::commit_namespace(name).is_some() && successor_pending(root,name)? {return Ok(false);}
            let pinned=pins.pinned(root,name,&bytes)? || still_cited(root,name)?;
            let live=read_optional(root,name)?.is_some_and(|v|key_bytes(&v)==*digest);
            let deleted=read_optional(root,&intent(name,digest))?.is_some_and(|v|v==name.as_bytes());
            if !commonty_storage_core::retention::reclaim(live&&!deleted,pinned,true,true,retirement_upper,current_lower) {return Ok(false);}
            // The independent snapshot manager accepts only this completed
            // generation, never an arbitrary older expiry journal for the same
            // bytes. Republish removes it before starting a later obligation.
            let completed=version_retired_path(name,digest);
            atomic_write(root,&completed,&encoded(&Task{record:record.clone(),retirement:retirement_id.into()})?,None)?;
            retention::sync_parents(root,root.join(&completed).parent().unwrap())?;
            if live {remove(root,name)?;}
            let path=format!(".retained-v1/names/{}/{digest}",key(name));
            remove(root,&path)?;
            remove(root,&intent(name,digest))?;
            if retention::certificate_namespace(name).is_some() {remove(root,&format!(".retained-v1/certificates/{}",key(name)))?;}
            retention::collect_object(root,digest)?;
            Ok(true)
        },
        Record::Commit{predecessor,successor,certificate,pins_digest}=>{
            if !commonty_storage_core::retention::reclaim(false,false,true,true,retirement_upper,current_lower) {return Ok(false);}
            // retiring it removes its envelope: not while an older retirement
            // still names it as successor and verifies against it
            if successor_pending(root,predecessor)? {return Ok(false);}
            let transition=admitted_certificate(root,certificate)?;
            if &transition.successor!=successor {return Err(bad("successor identity changed"));}
            if !transition.predecessors.contains(predecessor) {return Err(bad("successor no longer retires predecessor"));}
            let path=pins_path(predecessor);
            if let Some(pins)=retention::open_ledger(root,predecessor)? {
                if !pins.named_by(pins_digest) {return Err(bad("predecessor pin ledger changed; retention must restart"));}
                // before its pins go: cut short, the next try says the same again
                let_go(root,predecessor,&pins,policy)?;
                // Durable tombstone precedes pin release; replay cannot revive
                // an old commit and make its already-expired interval reusable.
                atomic_write(root,&retired_path(predecessor),&encoded(&Task{record:record.clone(),retirement:retirement_id.into()})?,None)?;
                retention::sync_parents(root,root.join(retired_path(predecessor)).parent().unwrap())?;
                let index_stamp=crate::reference_index::stamp(&root.join(".retained-v1/pins"))?;
                retention::pin_generation(root,false)?;
                remove(root,&path)?;
                retention::remove_pin_index(root,&path,&index_stamp)?;
                retention::pin_generation(root,true)?;
                crate::pin_ledger::collect(root,predecessor,None,usize::MAX)?;
            } else if !commit_retired(root,predecessor)? {return Err(bad("unexplained missing pin ledger"));}
            // Dependency version tasks hold their own intervals. No data is
            // removed here while another commit or live alias still needs it.
            remove(root,predecessor)?;
            Ok(true)
        }
    }
}

const EXPIRY_DOMAIN:&[u8]=b"commonty durable retirement expiry v1\0";
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpiryProof {
    pub authority:[u8;32],
    pub predecessor:String,
    pub successor:String,
    pub certificate:String,
    pub retirement:time::Retirement,
    pub expiry_nonce:[u8;32],
    pub expiry:time::Evidence,
    pub signature:Vec<u8>,
}
impl ExpiryProof {
    fn message(&self)->io::Result<Vec<u8>> {
        let mut unsigned=self.clone();unsigned.signature.clear();
        let mut message=EXPIRY_DOMAIN.to_vec();message.extend(encoded(&unsigned)?);Ok(message)
    }
    /// This proves one authority's assertion. A protected client must obtain
    /// matching assertions from at least two independently pinned homes.
    pub fn verify(&self,trusted_policy:&time::Policy)->io::Result<()> {
        use ed25519_dalek::{Signature,VerifyingKey};
        if &self.retirement.policy!=trusted_policy {return Err(bad("expiry uses untrusted time policy"));}
        let record:Record=serde_json::from_slice(&self.retirement.record).map_err(bad)?;
        match record {
            Record::Commit{predecessor,successor,certificate,..} if predecessor==self.predecessor && successor==self.successor && certificate==self.certificate=>(),
            _=>return Err(bad("expiry assertion does not match exact retirement")),
        }
        let key=VerifyingKey::from_bytes(&self.authority).map_err(bad)?;
        key.verify_strict(&self.message()?,&Signature::from_slice(&self.signature).map_err(bad)?).map_err(bad)?;
        if !time::expired(&self.retirement,&self.expiry_nonce,&self.expiry)? {return Err(bad("retirement interval has not elapsed"));}
        Ok(())
    }
}
/// Read under the authority lock. A proof is issued only after a durable
/// completed retirement tombstone, and contains independent signed time evidence.
pub fn retirement_proof(root:&Path,name:&str)->io::Result<ExpiryProof> {
    let key=retention::authority_key(root,false)?;
    retirement_proof_with_key(root,name,&key)
}
/// Root custodian entry point: independently revalidates the completed
/// transition before signing with a key unavailable to the retention daemon.
/// The caller must additionally pin the frozen time policy to its own config.
pub fn retirement_proof_with_key(root:&Path,name:&str,key:&ed25519_dalek::SigningKey)->io::Result<ExpiryProof> {
    use ed25519_dalek::Signer;
    let task:Task=serde_json::from_slice(&read_optional(root,&retired_path(name))?
        .ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"commit has not expired"))?).map_err(bad)?;
    let Record::Commit{predecessor,successor,certificate,..}=&task.record else{return Err(bad("not a commit retirement"))};
    if predecessor!=name {return Err(bad("retirement tombstone identity mismatch"));}
    let transition=admitted_certificate(root,certificate)?;
    if transition.successor!=*successor || !transition.predecessors.contains(predecessor)
        || crate::nofollow::exists(retention::checked(root,&pins_path(predecessor))?)? {
        return Err(bad("commit retirement is not complete or its successor changed"));
    }
    let retirement=time::load(root,&task.retirement)?;
    if retirement.record!=encoded(&task.record)? {return Err(bad("retirement tombstone mismatch"));}
    let base=format!(".retained-v1/retirements/{}",task.retirement);
    let expiry_nonce=read_bounded(retention::checked(root,&format!("{base}/expiry-nonce"))?)?.try_into().map_err(|_|bad("invalid expiry nonce"))?;
    let expiry=serde_json::from_slice(&read_bounded(retention::checked(root,&format!("{base}/expiry-evidence"))?)?).map_err(bad)?;
    let mut proof=ExpiryProof{authority:key.verifying_key().to_bytes(),predecessor:predecessor.clone(),successor:successor.clone(),certificate:certificate.clone(),retirement,expiry_nonce,expiry,signature:vec![]};
    proof.signature=key.sign(&proof.message()?).to_bytes().to_vec();
    proof.verify(&proof.retirement.policy)?;
    Ok(proof)
}

/// Snapshot replacement uses content coverage, not snapshot age. An old
/// immutable version must either exist byte-for-byte in the next held snapshot
/// or have independently valid expiry evidence plus no live reference or pin.
/// Both roots must be read-only snapshot views selected by the root-owned manager.
/// Token bucket with a bounded 8 MiB burst; time controls throughput only.
pub struct ReadPacer {rate:u64,tokens:f64,last:std::time::Instant}
impl ReadPacer {
    pub fn new(rate:u64)->Self{Self{rate,tokens:(8*1024*1024) as f64,last:std::time::Instant::now()}}
    pub fn charge(&mut self,bytes:usize){if self.rate==0{return;}let now=std::time::Instant::now();self.tokens=(self.tokens+now.duration_since(self.last).as_secs_f64()*self.rate as f64).min((8*1024*1024) as f64);if bytes as f64>self.tokens{std::thread::sleep(std::time::Duration::from_secs_f64((bytes as f64-self.tokens)/self.rate as f64));self.tokens=0.0;}else{self.tokens-=bytes as f64;}self.last=std::time::Instant::now();}
}

pub trait SnapshotMemo {
    /// Root implementations may resume authenticated source-ledger evidence.
    /// None requests a fresh independent audit; unsigned negative caches are
    /// never sufficient to implement this hook.
    fn audit_pins(&mut self,_root:&Path,_names:&std::collections::BTreeSet<String>,_pace:&mut dyn FnMut(usize))->io::Result<Option<retention::PinEvidence>>{Ok(None)}
    fn get(&mut self,path:&Path)->io::Result<Option<String>>;
    fn remember(&mut self,path:&Path,digest:&str)->io::Result<()>;
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
#[derive(Default)]
pub struct SnapshotVerifier {closed:std::collections::BTreeSet<[u8;32]>,verified:std::collections::BTreeSet<(std::path::PathBuf,String)>,bytes:usize,memo:Option<Box<dyn SnapshotMemo>>}
impl SnapshotVerifier {
    fn audit_pins(&mut self,root:&Path,names:&std::collections::BTreeSet<String>,pace:&mut dyn FnMut(usize))->io::Result<retention::PinEvidence>{if let Some(memo)=&mut self.memo{if let Some(evidence)=memo.audit_pins(root,names,pace)?{return Ok(evidence);}}retention::audit_pins(root,names,pace)}
    /// Accounts the caller itself saw end and wait out their 90 days: nothing of
    /// theirs holds a snapshot back.
    pub fn with_closed(mut self,closed:std::collections::BTreeSet<[u8;32]>)->Self {self.closed=closed;self}
    fn ended(&self,name:&str)->bool {self.closed.iter().any(|owner|crate::boxes::belongs(name,owner))}
    pub fn with_memo(memo:Box<dyn SnapshotMemo>)->Self{Self{memo:Some(memo),..Self::default()}}
    pub fn remember_verified(&mut self,path:&Path,digest:&str)->io::Result<()>{if let Some(memo)=&mut self.memo{memo.remember(path,digest)?;}Ok(())}
    pub fn flush(&mut self)->io::Result<()>{if let Some(memo)=&mut self.memo{memo.flush()?;}Ok(())}
    pub fn logical(&mut self,root:&Path,name:&str,digest:&str)->io::Result<()>{
        if self.file(&root.join(name),digest,&mut |_|{}).unwrap_or(false){return Ok(());}self.retained(root,name,digest,&mut |_|{})
    }
    fn digest(&mut self,path:&Path,pace:&mut dyn FnMut(usize))->io::Result<String>{
        if let Some(memo)=&mut self.memo{if let Some(digest)=memo.get(path)?{return Ok(digest);}}
        let digest=retention::digest_file_paced(path,pace)?;
        if let Some(memo)=&mut self.memo{memo.remember(path,&digest)?;}Ok(digest)
    }
    fn file(&mut self,path:&Path,digest:&str,pace:&mut dyn FnMut(usize))->io::Result<bool>{
        let key=(path.to_path_buf(),digest.to_string());if self.verified.contains(&key){return Ok(true);}
        if self.digest(path,pace)?!=digest{return Ok(false);}
        let cost=path.as_os_str().len()+digest.len()+128;if self.bytes.saturating_add(cost)>4*1024*1024{self.verified.clear();self.bytes=0;}
        self.bytes+=cost;self.verified.insert(key);Ok(true)
    }
    fn retained(&mut self,root:&Path,name:&str,digest:&str,pace:&mut dyn FnMut(usize))->io::Result<()> {
        let base=retention::checked(root,&format!(".retained-v1/names/{}",key(name)))?;
        if read_bounded(base.join("name"))?!=name.as_bytes(){return Err(bad("snapshot retained-name mismatch"));}
        if self.file(&base.join(digest),digest,pace)?{return Ok(());}
        let canonical=retention::checked(root,&format!(".retained-v1/objects/{digest}"))?;
        if self.file(&canonical,digest,pace)?{Ok(())}else{Err(bad("snapshot replacement payload corrupt"))}
    }
}
pub fn snapshot_release_safe(old:&Path,new:&Path,trusted_policies:&[time::Policy])->io::Result<bool> {
    snapshot_release_safe_paced(old,new,trusted_policies,&mut SnapshotVerifier::default(),&mut |_|{})
}
/// All byte reads are streaming and paced by the maintenance caller. Verified
/// replacement paths may be reused only within this immutable-snapshot pass.
pub fn snapshot_release_safe_paced(old:&Path,new:&Path,trusted_policies:&[time::Policy],verifier:&mut SnapshotVerifier,pace:&mut dyn FnMut(usize))->io::Result<bool> {
    let old_versions=retention::versions(old)?;
    let old_keys:std::collections::BTreeSet<_>=old_versions.iter().map(|v|(v.name.as_str(),v.digest.as_str())).collect();
    let old_names:std::collections::BTreeSet<_>=old_versions.iter().map(|v|v.name.as_str()).collect();
    // A missed capture callback must still prevent release. Stream live names
    // and hash bytes independently of the daemon's retained-name index.
    let old_store=DirStore::reading(old)?;let mut complete=true;
    old_store.visit_live_names(&mut |name|{
        if !complete || matches!(name.as_str(),"commonty-box"|".retention-isolated-v1"){return Ok(());}
        // Only root-private atomic-write staging files can be uncommitted.
        // Any explicitly captured old tmp value still follows normal coverage.
        if name.starts_with("tmp/") && !old_names.contains(name.as_str()){return Ok(());}
        let digest=verifier.digest(&old.join(&name),pace)?;
        if !old_keys.contains(&(name.as_str(),digest.as_str())){complete=false;}
        Ok(())
    })?;
    if !complete{return Ok(false);}
    let new_versions:std::collections::BTreeSet<_>=retention::versions(new)?.into_iter().map(|v|(v.name,v.digest)).collect();
    let mut expired=std::collections::BTreeSet::new();
    let dir=retention::checked(new,".retained-v1/retired-versions")?;
    if crate::nofollow::exists(&dir)? {
        for entry in crate::nofollow::read_dir(dir)? {
            let entry=entry?;if !entry.file_type()?.is_file(){return Err(bad("invalid snapshot completed retirement"));}
            let task:Task=serde_json::from_slice(&read_bounded(entry.path())?).map_err(bad)?;
            let Record::Version{name,digest}=&task.record else{return Err(bad("invalid completed version record"))};
            if entry.path()!=new.join(version_retired_path(name,digest)) {return Err(bad("completed version identity mismatch"));}
            let r=time::load(new,&task.retirement)?;
            if r.record!=encoded(&task.record)? || !trusted_policies.contains(&r.policy) {continue;}
            let base=format!(".retained-v1/retirements/{}",task.retirement);
            let Some(nonce)=read_optional(new,&format!("{base}/expiry-nonce"))? else {continue};
            let Some(evidence)=read_optional(new,&format!("{base}/expiry-evidence"))? else {continue};
            let nonce=nonce.try_into().map_err(|_|bad("invalid snapshot expiry nonce"))?;
            let evidence=serde_json::from_slice(&evidence).map_err(bad)?;
            if time::expired(&r,&nonce,&evidence)? {expired.insert((name.clone(),digest.clone()));}
        }
    }
    let missing_names=old_versions.iter().filter(|v|!verifier.ended(&v.name) && !new_versions.contains(&(v.name.clone(),v.digest.clone()))).map(|v|v.name.clone()).collect();
    let pins=verifier.audit_pins(new,&missing_names,pace)?;
    for v in old_versions {
        if verifier.ended(&v.name) {continue;}
        if new_versions.contains(&(v.name.clone(),v.digest.clone())) {
            // One valid immutable replacement is sufficient; rereading the
            // superseded archive cannot add protection once this is verified.
            verifier.retained(new,&v.name,&v.digest,pace)?;continue;
        }
        let digest=validate_digest(&v.digest)?;
        if !expired.contains(&(v.name.clone(),v.digest.clone()))
            || pins.pinned(new,&v.name,&digest)?
            || match retention::digest_file_paced(&new.join(&v.name),pace){Ok(digest)=>digest==v.digest,Err(e) if e.kind()==io::ErrorKind::NotFound=>false,Err(e)=>return Err(e)} {return Ok(false);}
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use crate::boxes::PieceStore;
    use crate::time_evidence::tests::{policy,evidence};
    fn cycle(store:&DirStore,mid:u64)->Status {
        poll_with(store,|p,n|Ok(evidence(p,n,mid))).unwrap()
    }
    // On a slow machine the count of the disk is left to the next call, which
    // says so; that one goes on with the same count, where it stopped
    fn until_counted<T>(store:&DirStore,mut call:impl FnMut()->Result<T,String>)->T {
        let mut before=(0,0);
        for _ in 0..1000 {
            let pending=match call() {Ok(done)=>return done,Err(e)=>e};
            let now=crate::usage_index::progress(store.root()).expect("the count was thrown away");
            assert!(before.0==0 || (now.0==before.0 && now.1>before.1),"no further, {before:?} then {now:?}: {pending}");
            before=now;
        }
        panic!("not counted in 1000 calls");
    }
    fn reclaims(store:&DirStore,mid:u64) {
        until_counted(store,||{
            let status=cycle(store,mid);
            if status.reclaimed==1 {return Ok(());}
            assert!(status.reclaimed==0 && status.reconciliation_pending,"{:?}",status.warnings);
            Err(status.warnings.join(", "))
        });
    }
    fn used(store:&DirStore)->std::collections::BTreeMap<String,crate::retention_rpc::Usage> {
        until_counted(store,||store.retained_usage().map_err(|e|{assert_eq!(e.kind(),io::ErrorKind::WouldBlock,"{e}");e.to_string()}))
    }
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn authorized_expiry_reclaims_canonical_only_after_last_name() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        let bytes=vec![9;256*1024];let digest=blake3::hash(&bytes).to_hex().to_string();let object=dir.path().join(format!(".retained-v1/objects/{digest}"));
        store.put("o/a/one",&bytes).unwrap();store.put("o/a/two",&bytes).unwrap();store.delete("o/a/one").unwrap();
        cycle(&store,1000);reclaims(&store,1002+commonty_storage_core::retention::MINIMUM_SECONDS);assert!(object.exists());assert_eq!(store.get("o/a/two").unwrap(),bytes);
        store.delete("o/a/two").unwrap();cycle(&store,20_000_000);reclaims(&store,20_000_002+commonty_storage_core::retention::MINIMUM_SECONDS);assert!(!object.exists());
        store.put("o/a/one",&bytes).unwrap();assert!(object.exists());assert_eq!(store.get("o/a/one").unwrap(),bytes);
    }
    // a pending task as the journal holds it, without the time machinery
    fn pending(root:&Path,record:Record) {
        if let Record::Commit{predecessor,successor,..}=&record {index_successor(root,successor,predecessor).unwrap();}
        atomic_write(root,&slot(&record),&encoded(&Task{record,retirement:"0".repeat(64)}).unwrap(),None).unwrap();
    }
    fn commit(predecessor:&str,successor:&str)->Record {
        Record::Commit{predecessor:predecessor.into(),successor:successor.into(),certificate:"c".into(),pins_digest:"d".into()}
    }
    // review: a successor lookup read every journal entry
    #[test]
    #[cfg(target_os="linux")]
    fn a_successor_lookup_reads_its_own_entries_however_long_the_journal() {
        let read=|tasks:usize|{
            let dir=tempfile::tempdir().unwrap();DirStore::create_local(dir.path()).unwrap();let root=dir.path();
            for i in 0..tasks {pending(root,Record::Version{name:format!("o/a/v{i}"),digest:"0".repeat(64)});}
            pending(root,commit("o/a/recovery/commits/one","o/a/recovery/commits/two"));
            assert!(successor_pending(root,"o/a/recovery/commits/two").unwrap());
            let before=thread_read_bytes();
            assert!(successor_pending(root,"o/a/recovery/commits/two").unwrap());
            assert!(!successor_pending(root,"o/a/recovery/commits/three").unwrap());
            thread_read_bytes()-before
        };
        let (few,many)=(read(3),read(3000));
        assert!(many<=few+1024,"a lookup read {many} bytes with 3000 tasks, {few} with 3");
    }
    // a crash between the index and the journal, either way, answers from the journal
    #[test]
    fn a_successor_index_entry_counts_only_with_its_task() {
        let dir=tempfile::tempdir().unwrap();DirStore::create_local(dir.path()).unwrap();let root=dir.path();
        let (one,two,three)=("o/a/recovery/commits/one","o/a/recovery/commits/two","o/a/recovery/commits/three");
        // the entry written, the task not
        index_successor(root,two,one).unwrap();
        assert!(!successor_pending(root,two).unwrap());
        // the task written
        pending(root,commit(one,two));
        assert!(successor_pending(root,two).unwrap());
        // the same predecessor retired again by a later successor: the old entry names a task that moved on
        pending(root,commit(one,three));
        assert!(!successor_pending(root,two).unwrap());
        assert!(successor_pending(root,three).unwrap());
        // the task done, its entry not yet removed
        remove(root,&slot(&commit(one,three))).unwrap();
        assert!(!successor_pending(root,three).unwrap());
        unindex_successor(root,&commit(one,three)).unwrap();
        assert!(!successor_pending(root,three).unwrap());
    }
    // a journal from before the index: built from it on the first lookup
    #[test]
    fn the_successor_index_is_built_from_an_older_journal() {
        let dir=tempfile::tempdir().unwrap();DirStore::create_local(dir.path()).unwrap();let root=dir.path();
        let record=commit("o/a/recovery/commits/one","o/a/recovery/commits/two");
        atomic_write(root,&slot(&record),&encoded(&Task{record,retirement:"0".repeat(64)}).unwrap(),None).unwrap();
        assert!(read_optional(root,SUCCESSORS_READY).unwrap().is_none());
        assert!(successor_pending(root,"o/a/recovery/commits/two").unwrap());
        assert!(read_optional(root,SUCCESSORS_READY).unwrap().is_some());
    }
    // bytes this thread has read through syscalls; per thread, so parallel tests do not disturb it
    #[cfg(target_os="linux")]
    fn thread_read_bytes()->u64 {
        fs::read_to_string("/proc/thread-self/io").unwrap().lines().find_map(|l|l.strip_prefix("rchar:")).unwrap().trim().parse().unwrap()
    }
    #[cfg(unix)]
    fn links_to(dir:&Path,inode:(u64,u64),found:&mut Vec<std::path::PathBuf>) {
        use std::os::unix::fs::MetadataExt;
        for entry in crate::nofollow::read_dir(dir).unwrap() {
            let path=entry.unwrap().path();let m=fs::symlink_metadata(&path).unwrap();
            if m.is_dir(){links_to(&path,inode,found);}else if (m.dev(),m.ino())==inode{found.push(path);}
        }
    }
    // audit-retention-hardware P1: expiry left the canonical link, so the inode was never freed
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    #[cfg(unix)]
    fn expiry_frees_the_payload_inode_and_its_charge() {
        use std::os::unix::fs::MetadataExt;
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        let bytes=vec![5;256*1024];store.put("o/a/one",&bytes).unwrap();
        // held open: its link count is exact, and its inode number cannot be
        // given to a file written after the reclaim (lifecycle-status was)
        let payload=fs::File::open(dir.path().join("o/a/one")).unwrap();
        let m=payload.metadata().unwrap();let inode=(m.dev(),m.ino());
        let charged=|store:&DirStore|used(store).get("o/a").map_or(0,|u|u.payload_bytes);
        assert!(charged(&store)>=bytes.len() as u64);
        store.delete("o/a/one").unwrap();cycle(&store,1000);
        reclaims(&store,1002+commonty_storage_core::retention::MINIMUM_SECONDS);
        let mut found=Vec::new();links_to(dir.path(),inode,&mut found);
        assert!(found.is_empty()&&payload.metadata().unwrap().nlink()==0,"expired payload still linked at {found:?}");
        assert_eq!(charged(&store),0);
        let system=used(&store).get("system").map_or(0,|u|u.payload_bytes+u.metadata_bytes);
        assert!(system<bytes.len() as u64,"expired payload moved into system accounting ({system} bytes)");
    }
    // audit-retention-hardware P2: an identical write read the payload six times
    #[test]
    #[cfg(target_os="linux")]
    fn identical_put_reads_the_payload_once() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        let bytes=vec![7;256*1024];store.put("o/a/piece",&bytes).unwrap();store.put("o/a/piece",&bytes).unwrap();
        let before=thread_read_bytes();store.put("o/a/piece",&bytes).unwrap();let read=thread_read_bytes()-before;
        assert!(read>=bytes.len() as u64,"the shared inode is still verified ({read} bytes)");
        assert!(read<bytes.len() as u64+64*1024,"identical put read {read} bytes for a {} byte payload",bytes.len());
    }
    // audit-retention-hardware P2: every pin lookup read every recovery pin ledger
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    #[cfg(target_os="linux")]
    fn pin_lookup_reads_do_not_grow_with_unrelated_ledgers() {
        let measure=|ledgers:usize|{
            let dir=tempfile::tempdir().unwrap();DirStore::create_local(dir.path()).unwrap();
            for i in 0..ledgers {
                let pins=retention::Pins{name:format!("o/a/recovery/commits/{i}"),digest:"00".repeat(32),dependencies:(0..10u8).map(|d|(format!("o/a/dep/{i}/{d}"),[d;32])).collect()};
                atomic_write(dir.path(),&format!(".retained-v1/pins/{i}"),&encoded(&pins).unwrap(),None).unwrap();
            }
            retention::bootstrap_pin_index(dir.path()).unwrap();
            assert!(retention::pins_for_name(dir.path(),"o/a/absent").unwrap().is_empty());
            let before=thread_read_bytes();assert!(retention::pins_for_name(dir.path(),"o/a/absent").unwrap().is_empty());
            let read=thread_read_bytes()-before;
            assert!(!retention::pins_for_name(dir.path(),&format!("o/a/dep/{}/3",ledgers.saturating_sub(1))).unwrap().is_empty()||ledgers==0);
            read
        };
        // a lookup reads a page per tree level of the index: bounded by a
        // few pages however many ledgers there are, never each ledger
        let (empty,some,many)=(measure(0),measure(300),measure(2000));
        let bound=empty+3*crate::paged::PAGE as u64;
        assert!(some<bound&&many<bound,"absent-name lookup read {empty} bytes with no ledgers, {some} with 300 unrelated, {many} with 2000");
    }
    // audit-retention-hardware P2: snapshot maintenance read whole payloads to learn their sizes
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    #[cfg(target_os="linux")]
    fn retained_sizes_come_from_metadata_not_payload_reads() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        store.put("o/a/x",&vec![1;1<<20]).unwrap();store.put("o/a/x",&vec![2;1<<20]).unwrap();
        let before=thread_read_bytes();let versions=store.retained_versions().unwrap();let read=thread_read_bytes()-before;
        assert_eq!(versions.iter().filter(|v|v.bytes==1<<20).count(),2);
        assert!(read<64*1024,"listing sizes read {read} bytes");
    }
    // audit-retention-hardware P2: every pass queried signed time for every pending obligation
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn scheduled_passes_bound_and_defer_signed_time_requests() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        for i in 0..5{let name=format!("o/a/{i}");store.put(&name,name.as_bytes()).unwrap();store.delete(&name).unwrap();}
        let mut cleaner=Cleaner::default();let mut calls=0usize;
        // a round with no time to spend looks at one item
        let none=queue::Budget{time:std::time::Duration::ZERO,bytes:u64::MAX};
        for pass in 0..9 {
            let before=calls;
            cleaner.round(&store,none,&mut |p,n|{calls+=1;Ok(evidence(p,n,1000))},&||1000,&mut ||{}).unwrap();
            assert_eq!(calls-before,usize::from(pass<5),"signed-time requests in pass {pass}");
        }
        assert_eq!(calls,5,"every obligation is anchored once, and not asked about again before it is due");
    }
    // rounds of `cleaner` at signed and box time `now` until `done` holds
    fn rounds(cleaner:&mut Cleaner,store:&DirStore,signed:u64,clock:u64,mut done:impl FnMut(&Status)->bool)->(usize,usize) {
        let mut asked=0;
        for round in 1..2000 {
            let (_,status)=cleaner.round(store,queue::ROUND,&mut |p,n|{asked+=1;Ok(evidence(p,n,signed))},&||clock,&mut ||{}).unwrap();
            if done(&status) {return (round,asked);}
        }
        panic!("cleanup did not get there: {:?}; anchored {}, pending {}",cleaner.round(store,queue::ROUND,&mut |p,n|Ok(evidence(p,n,signed)),&||clock,&mut ||{}).unwrap(),anchored(store.root()),tasks(store.root()).unwrap().len());
    }
    fn delete_some(store:&DirStore,names:std::ops::Range<usize>) {
        for i in names {let name=format!("o/a/{i}");store.put(&name,name.as_bytes()).unwrap();store.delete(&name).unwrap();}
    }
    fn anchored(root:&Path)->usize {
        tasks(root).unwrap().iter().filter(|t|time::load(root,&t.retirement).unwrap().start.is_some()).count()
    }
    fn gone(store:&DirStore,names:std::ops::Range<usize>)->bool {
        names.into_iter().all(|i|{let name=format!("o/a/{i}");store.retained_versions_for_name(&name).unwrap().is_empty()})
    }
    // signed 90 days after an anchor at 1000, and the hour the queue rounds up to
    const DUE:u64=1002+commonty_storage_core::retention::MINIMUM_SECONDS;
    const HOUR_LATER:u64=DUE+3600;

    // Three looks a minute, a task not yet due taking one as much as a due
    // one: 100 due among 1,000 waiting took 367 rounds, six hours, and past
    // some 200 saves a day space never caught up.
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn what_is_due_goes_at_once_however_much_is_waiting() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        let mut cleaner=Cleaner::default();
        delete_some(&store,0..40);
        rounds(&mut cleaner,&store,1000,1000,|_|anchored(dir.path())==40);
        delete_some(&store,40..440);
        rounds(&mut cleaner,&store,5_000_000,5_000_000,|_|anchored(dir.path())==440);
        let mut reclaimed=0;
        let (_,asked)=rounds(&mut cleaner,&store,HOUR_LATER,HOUR_LATER,|s|{reclaimed+=s.reclaimed;reclaimed==40});
        assert!(gone(&store,0..40));
        assert_eq!(asked,40,"signed time is asked for what is due, once each, and for nothing else");
        assert_eq!(tasks(dir.path()).unwrap().len(),400);
    }
    // the box's clock only says when to look
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn no_clock_of_the_boxes_lets_anything_go_early() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        let mut cleaner=Cleaner::default();
        delete_some(&store,0..3);
        rounds(&mut cleaner,&store,1000,1000,|_|anchored(dir.path())==3);
        // years ahead, while signed time is a second short of 90 days
        let early=DUE-2;
        for clock in [u64::MAX/2,DUE+400*86400,u64::MAX/2] {
            let mut cleaner=Cleaner::default();
            for _ in 0..3 {cleaner.round(&store,queue::ROUND,&mut |p,n|Ok(evidence(p,n,early)),&||clock,&mut ||{}).unwrap();}
        }
        for i in 0..3{assert!(store.get(&format!("o/a/{i}")).is_err());assert!(!store.retained_versions_for_name(&format!("o/a/{i}")).unwrap().is_empty(),"went before its 90 days");}
        // the clock right again, or far behind with the difference seen once
        let mut reclaimed=0;
        let mut cleaner=Cleaner{offset:(DUE+86400) as i64-5,..Cleaner::default()};
        rounds(&mut cleaner,&store,DUE+86400,5,|s|{reclaimed+=s.reclaimed;reclaimed==3});
    }
    // a crash, or a journal from before there was a queue
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn what_the_queue_lost_is_put_back_from_the_journal() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        delete_some(&store,0..300);
        rounds(&mut Cleaner::default(),&store,1000,1000,|_|anchored(dir.path())==300);
        fs::remove_dir_all(dir.path().join(".retained-v1/due")).unwrap();
        let mut reclaimed=0;
        rounds(&mut Cleaner::default(),&store,HOUR_LATER,HOUR_LATER,|s|{reclaimed+=s.reclaimed;reclaimed==300});
        assert!(gone(&store,0..300));
    }
    // saves go on while an object waits for its audit, and each changes what
    // the pin audit was taken against
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn saves_between_rounds_do_not_hold_cleanup_up() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        let mut cleaner=Cleaner::default();
        delete_some(&store,0..40);
        rounds(&mut cleaner,&store,1000,1000,|_|anchored(dir.path())==40);
        let (mut reclaimed,mut saved)=(0,0);
        rounds(&mut cleaner,&store,HOUR_LATER,HOUR_LATER,|s|{
            reclaimed+=s.reclaimed;
            retention::pin_generation(dir.path(),true).unwrap();
            saved+=1;store.put(&format!("o/b/{saved}"),b"new").unwrap();
            reclaimed==40
        });
    }
    // `n` replaced commits in a row, each naming the one before as the one it
    // follows, admitted and pending retirement as the authority leaves them
    fn chain(store:&DirStore,n:u64)->Vec<String> {
        use crate::{shared_recovery as shared,recovery_certificate::{Binding,Receipt}};
        use ed25519_dalek::SigningKey;
        let dir=store.root().to_path_buf();
        let writer=SigningKey::from_bytes(&[43;32]);let authority=SigningKey::from_bytes(&[44;32]);
        let binding=Binding{authority:authority.verifying_key().to_bytes(),place:1,home:1,region:1};
        let mut envelope=shared::Envelope{schema:1,namespace:"s/record/files/thing/".into(),
            signer:writer.verifying_key().to_bytes(),keyset:"epoch-keyset".into(),epoch:1,generation:1,
            sequence:0,assignment_epoch:1,protected:false,payload:b"sealed catalog".to_vec(),
            requirements:vec![],bindings:vec![binding.clone()],predecessors:vec![],continuity:vec![],retained_envelopes:vec![],bootstrap_anchors:vec![binding.clone()],protection_witnesses:vec![],signature:vec![],requirement_list:None,loaded:None};
        let mut names:Vec<String>=Vec::new();
        for i in 0..=n {
            envelope.sequence=i+1;envelope.predecessors=names.last().cloned().into_iter().collect();
            let bytes=envelope.sign(&writer).unwrap();let name=shared::name(&bytes).unwrap();
            let object=retention::capture(&dir,&name,&bytes,None).unwrap();
            retention::publish(&dir,&name,&object,None).unwrap();
            let pins=retention::Pins{name:name.clone(),digest:key_bytes(&bytes),dependencies:vec![]};
            atomic_write(&dir,&pins_path(&name),&encoded(&pins).unwrap(),None).unwrap();
            if i>0 {
                let digest=*blake3::hash(&bytes).as_bytes();
                let receipt=Receipt::issue(envelope.owner(),digest,1,vec![],&authority).unwrap();
                let mut cert=shared::Certificate{schema:1,namespace:envelope.namespace.clone(),commit:digest,
                    signer:envelope.signer,protected:false,upgrade:false,protection_witnesses:vec![],assignment_epoch:1,requirements:vec![],bindings:vec![binding.clone()],
                    placements:vec![],receipts:vec![receipt],signature:vec![],requirement_list:None,placement_list:None,loaded:None};
                let signed=cert.sign(&writer).unwrap();let cert_name=cert.name().unwrap();
                atomic_write(&dir,&format!(".retained-v1/certificates/{}",key(&cert_name)),&signed,None).unwrap();
                store.with_authority_lock(|s|observe_certificate(s.root(),&cert_name,&policy())).unwrap();
            }
            names.push(name);
        }
        names.pop();
        names
    }
    // Replaced commits go only oldest first, and a pass that took them in the
    // folder's order let one or two go each time round.
    #[test]
    fn replaced_commits_that_are_due_leave_together() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        let commits=chain(&store,40);
        let held=||commits.iter().filter(|name|read_optional(dir.path(),&pins_path(name)).unwrap().is_some()).count();
        let mut cleaner=Cleaner::default();
        rounds(&mut cleaner,&store,1000,1000,|_|anchored(dir.path())==tasks(dir.path()).unwrap().len());
        let due=2000+2*commonty_storage_core::retention::MINIMUM_SECONDS;
        // one round, however long it may take
        let all=queue::Budget{time:std::time::Duration::from_secs(600),bytes:u64::MAX};
        cleaner.round(&store,all,&mut |p,n|Ok(evidence(p,n,due)),&||due,&mut ||{}).unwrap();
        assert_eq!(held(),0,"{} of 40 commits long due still held after a round",held());
    }

    // The audit reads every commit's pin list, in slices; a save anywhere on
    // the disk between two of them started it again, so during an import it
    // never finished.
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn saves_do_not_keep_the_audit_from_ever_finishing() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        for i in 0..40 {
            let pins=retention::Pins{name:format!("o/a/recovery/commits/{i}"),digest:"00".repeat(32),dependencies:vec![]};
            atomic_write(dir.path(),&format!(".retained-v1/pins/{i}"),&encoded(&pins).unwrap(),None).unwrap();
        }
        retention::bootstrap_pin_index(dir.path()).unwrap();
        store.put("o/a/x",b"replaced").unwrap();store.delete("o/a/x").unwrap();
        let mut cleaner=Cleaner::default();
        rounds(&mut cleaner,&store,1000,1000,|_|anchored(dir.path())==1);
        let mut saves=0;
        // another member saves after every item and audit slice
        let mut save=||{saves+=1;retention::pin_generation(dir.path(),true).unwrap();};
        let mut reclaimed=0;
        for _ in 0..100 {
            reclaimed+=cleaner.round(&store,queue::ROUND,&mut |p,n|Ok(evidence(p,n,HOUR_LATER)),&||HOUR_LATER,&mut save).unwrap().1.reclaimed;
            if reclaimed>0 {break;}
        }
        assert_eq!(reclaimed,1);assert!(saves>4,"the audit was not interrupted");
    }
    // what a save pins while the audit runs is not lost on it
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn what_is_pinned_after_the_audit_read_the_ledgers_is_kept() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        store.put("o/a/x",b"wanted again").unwrap();store.delete("o/a/x").unwrap();
        let mut cleaner=Cleaner::default();
        rounds(&mut cleaner,&store,1000,1000,|_|anchored(dir.path())==1);
        retention::bootstrap_pin_index(dir.path()).unwrap();
        // after the audit's last slice, before the deletion
        let mut audit=retention::PinAudit::begin_following(dir.path(),["o/a/x".to_string()].into()).unwrap();
        while !audit.advance(dir.path(),&mut |_|{}).unwrap(){}
        let mut pins=audit.finish().unwrap();
        let digest=*blake3::hash(b"wanted again").as_bytes();
        assert!(!pins.pinned(dir.path(),"o/a/x",&digest).unwrap());
        let ledger=retention::Pins{name:"o/a/recovery/commits/new".into(),digest:"00".repeat(32),dependencies:vec![("o/a/x".into(),digest)]};
        atomic_write(dir.path(),".retained-v1/pins/new",&encoded(&ledger).unwrap(),None).unwrap();
        retention::pin_generation(dir.path(),true).unwrap();
        assert!(pins.pinned(dir.path(),"o/a/x",&digest).is_err(),"decided by evidence older than the ledgers");
        pins.catch_up(dir.path(),&mut |_|{}).unwrap();
        assert!(pins.pinned(dir.path(),"o/a/x",&digest).unwrap());
    }
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn omitted_accelerator_reference_cannot_authorize_deletion() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();let name="o/a/piece";let bytes=b"keep independently pinned";let digest=key_bytes(bytes);
        store.put(name,bytes).unwrap();let pins=retention::Pins{name:"o/a/recovery/commits/test".into(),digest:"00".repeat(32),dependencies:vec![(name.into(),blake3::hash(bytes).into())]};
        atomic_write(dir.path(),".retained-v1/pins/test",&encoded(&pins).unwrap(),None).unwrap();retention::bootstrap_pin_index(dir.path()).unwrap();
        crate::reference_index::ReferenceIndex::open(&crate::reference_index::path(dir.path()),true).unwrap().remove("test").unwrap();
        assert!(retention::pins_for_name(dir.path(),name).unwrap().is_empty());
        store.delete(name).unwrap();cycle(&store,1000);assert_eq!(cycle(&store,1002+commonty_storage_core::retention::MINIMUM_SECONDS).reclaimed,0);assert_eq!(store.read_retained(name,&digest).unwrap(),bytes);
    }
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn snapshot_validation_streams_and_reuses_only_immutable_replacement_checks() {
        let old=tempfile::tempdir().unwrap();let new=tempfile::tempdir().unwrap();let store=DirStore::create_local(old.path()).unwrap();let bytes=vec![4;256*1024];store.put("piece",&bytes).unwrap();copy_tree(old.path(),new.path());
        let mut verifier=SnapshotVerifier::default();let mut first=0;assert!(snapshot_release_safe_paced(old.path(),new.path(),&[policy()],&mut verifier,&mut |n|first+=n).unwrap());
        let mut second=0;assert!(snapshot_release_safe_paced(old.path(),new.path(),&[policy()],&mut verifier,&mut |n|second+=n).unwrap());assert_eq!(first,bytes.len()*2);assert_eq!(second,bytes.len());
        let digest=key_bytes(&bytes);fs::write(new.path().join(format!(".retained-v1/objects/{digest}")),b"corrupt").unwrap();fs::write(new.path().join(format!(".retained-v1/names/{}/{digest}",key("piece"))),b"corrupt").unwrap();assert!(snapshot_release_safe(old.path(),new.path(),&[policy()]).is_err());
    }
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn deletion_needs_real_ninety_days_and_survives_restart() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        store.put("o/owner/piece",b"only copy").unwrap();
        store.with_authority_lock(|s|observe_delete(s.root(),"o/owner/piece",&policy())).unwrap();
        assert_eq!(cycle(&store,1000).reclaimed,0);
        drop(store);
        let store=DirStore::open(dir.path()).unwrap();
        let boundary=1001+commonty_storage_core::retention::MINIMUM_SECONDS;
        assert_eq!(cycle(&store,boundary).reclaimed,0); // radius still overlaps boundary
        assert_eq!(store.get("o/owner/piece").unwrap(),b"only copy");
        reclaims(&store,boundary+1);
        assert!(store.get("o/owner/piece").is_err());
        assert!(store.retained_versions().unwrap().is_empty());
    }
    #[test]
    fn recovery_pin_independently_blocks_valid_expiry() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        let name="o/owner/piece";let bytes=b"retained history";
        store.put(name,bytes).unwrap();
        let pin=retention::Pins{name:"o/owner/recovery/commits/test".into(),digest:"a".repeat(64),dependencies:vec![(name.into(),*blake3::hash(bytes).as_bytes())]};
        store.with_authority_lock(|s| {
            atomic_write(s.root(),&pins_path(&pin.name),&encoded(&pin)?,None)?;
            observe_delete(s.root(),name,&policy())
        }).unwrap();
        cycle(&store,1000);
        assert_eq!(cycle(&store,1002+commonty_storage_core::retention::MINIMUM_SECONDS).reclaimed,0);
        assert_eq!(store.get(name).unwrap(),bytes);
    }
    #[test]
    fn republishing_invalidates_old_deletion_and_later_delete_restarts_interval() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        let name="o/owner/piece";let bytes=b"same bytes";let digest=key_bytes(bytes);
        store.put(name,bytes).unwrap();
        store.with_authority_lock(|s|observe_delete(s.root(),name,&policy())).unwrap();
        cycle(&store,1000);
        store.with_authority_lock(|s|observe_publish(s.root(),name,&digest)).unwrap();
        assert_eq!(cycle(&store,u64::MAX-10).reclaimed,0);
        assert_eq!(store.get(name).unwrap(),bytes);
        store.with_authority_lock(|s|observe_delete(s.root(),name,&policy())).unwrap();
        cycle(&store,1_000_000);
        assert_eq!(cycle(&store,1002+commonty_storage_core::retention::MINIMUM_SECONDS).reclaimed,0);
        assert_eq!(store.get(name).unwrap(),bytes);
    }
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn missing_or_tampered_time_keeps_data_and_reports_failure() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        store.put("piece",b"keep").unwrap();
        store.with_authority_lock(|s|observe_delete(s.root(),"piece",&policy())).unwrap();
        let status=poll_with(&store,|_,_|Err(io::Error::other("authorities unreachable"))).unwrap();
        assert_eq!(status.reclaimed,0);assert_eq!(status.warnings.len(),1);
        let status=poll_with(&store,|p,_|Ok(evidence(p,&[0;32],u64::MAX-10))).unwrap();
        assert_eq!(status.reclaimed,0);assert_eq!(status.warnings.len(),1);
        assert_eq!(store.get("piece").unwrap(),b"keep");
    }
    fn copy_tree(source:&Path,dest:&Path) {
        fs::create_dir_all(dest).unwrap();
        for e in crate::nofollow::read_dir(source).unwrap() {
            let e=e.unwrap();let to=dest.join(e.file_name());
            if e.file_type().unwrap().is_dir() {copy_tree(&e.path(),&to)} else {fs::copy(e.path(),to).unwrap();}
        }
    }
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn snapshots_require_complete_coverage_or_verified_object_expiry() {
        let dir=tempfile::tempdir().unwrap();let old=tempfile::tempdir().unwrap();
        let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy()).unwrap();
        store.put("piece",b"old recovery data").unwrap();
        copy_tree(dir.path(),old.path());
        assert!(snapshot_release_safe(old.path(),dir.path(),&[policy()]).unwrap());
        store.delete("piece").unwrap();
        cycle(&store,1000);
        assert!(snapshot_release_safe(old.path(),dir.path(),&[policy()]).unwrap()); // archived bytes still cover it
        cycle(&store,1002+commonty_storage_core::retention::MINIMUM_SECONDS);
        assert!(store.retained_versions().unwrap().is_empty());
        assert!(!snapshot_release_safe(old.path(),dir.path(),&[]).unwrap());
        assert!(snapshot_release_safe(old.path(),dir.path(),&[policy()]).unwrap());
        // A valid inventory must also cover live files whose capture failed.
        fs::write(old.path().join("uncaptured"),b"missed callback").unwrap();
        assert!(!snapshot_release_safe(old.path(),dir.path(),&[policy()]).unwrap());
    }
    #[test]
    fn snapshot_age_and_missing_indexes_never_authorize_release() {
        let old=tempfile::tempdir().unwrap();let new=tempfile::tempdir().unwrap();
        let store=DirStore::create_local(old.path()).unwrap();store.put("piece",b"keep").unwrap();
        DirStore::create_local(new.path()).unwrap();
        assert!(!snapshot_release_safe(old.path(),new.path(),&[policy()]).unwrap());
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn old_expiry_cannot_release_republished_snapshot_bytes() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        let name="o/owner/piece";let bytes=b"same bytes, new obligation";
        store.put(name,bytes).unwrap();
        store.with_authority_lock(|s|observe_delete(s.root(),name,&policy())).unwrap();
        cycle(&store,1000);
        let end=1002+commonty_storage_core::retention::MINIMUM_SECONDS;
        reclaims(&store,end);
        store.put(name,bytes).unwrap();
        let old=tempfile::tempdir().unwrap();copy_tree(dir.path(),old.path());
        store.with_authority_lock(|s|observe_delete(s.root(),name,&policy())).unwrap();
        cycle(&store,end+100);
        // Simulate a destructive daemon bug; the root snapshot manager must
        // retain the independent copy despite an earlier valid expiry journal.
        let digest=key_bytes(bytes);
        remove(dir.path(),name).unwrap();
        remove(dir.path(),&format!(".retained-v1/names/{}/{digest}",key(name))).unwrap();
        assert!(!snapshot_release_safe(old.path(),dir.path(),&[policy()]).unwrap());
    }

    #[test]
    fn anonymous_signed_successor_retires_only_after_authenticated_interval() {
        use crate::{shared_recovery as shared,recovery_certificate::{Binding,Receipt}};
        use ed25519_dalek::SigningKey;
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        let writer=SigningKey::from_bytes(&[43;32]);let authority=SigningKey::from_bytes(&[44;32]);
        let binding=Binding{authority:authority.verifying_key().to_bytes(),place:1,home:1,region:1};
        let mut envelope=shared::Envelope{schema:1,namespace:"s/record/files/thing/".into(),
            signer:writer.verifying_key().to_bytes(),keyset:"epoch-keyset".into(),epoch:1,generation:1,
            sequence:1,assignment_epoch:1,protected:false,payload:b"sealed catalog".to_vec(),
            requirements:vec![],bindings:vec![binding.clone()],predecessors:vec![],continuity:vec![],retained_envelopes:vec![],bootstrap_anchors:vec![binding.clone()],protection_witnesses:vec![],signature:vec![],requirement_list:None,loaded:None};
        let old=envelope.sign(&writer).unwrap();let old_name=shared::name(&old).unwrap();
        envelope.sequence=2;envelope.predecessors.push(old_name.clone());
        let next=envelope.sign(&writer).unwrap();let next_name=shared::name(&next).unwrap();
        let digest=*blake3::hash(&next).as_bytes();
        let receipt=Receipt::issue(envelope.owner(),digest,1,vec![],&authority).unwrap();
        let mut cert=shared::Certificate{schema:1,namespace:envelope.namespace.clone(),commit:digest,
            signer:envelope.signer,protected:false,upgrade:false,protection_witnesses:vec![],assignment_epoch:1,requirements:vec![],bindings:vec![binding],
            placements:vec![],receipts:vec![receipt],signature:vec![],requirement_list:None,placement_list:None,loaded:None};
        let cert_bytes=cert.sign(&writer).unwrap();let cert_name=cert.name().unwrap();
        // Fixture models the durable outputs of independent admission; this
        // test exercises lifecycle validation, not shared authorization itself.
        for (name,bytes) in [(&old_name,&old),(&next_name,&next)] {
            let object=retention::capture(dir.path(),name,bytes,None).unwrap();
            retention::publish(dir.path(),name,&object,None).unwrap();
            let pins=retention::Pins{name:name.clone(),digest:key_bytes(bytes),dependencies:vec![]};
            atomic_write(dir.path(),&pins_path(name),&encoded(&pins).unwrap(),None).unwrap();
        }
        atomic_write(dir.path(),&format!(".retained-v1/certificates/{}",key(&cert_name)),&cert_bytes,None).unwrap();
        store.with_authority_lock(|s|observe_certificate(s.root(),&cert_name,&policy())).unwrap();
        cycle(&store,1000);
        cycle(&store,1001+commonty_storage_core::retention::MINIMUM_SECONDS);
        assert!(read_optional(dir.path(),&pins_path(&old_name)).unwrap().is_some());
        cycle(&store,1002+commonty_storage_core::retention::MINIMUM_SECONDS);
        assert!(read_optional(dir.path(),&pins_path(&old_name)).unwrap().is_none());
        let proof=retirement_proof_with_key(dir.path(),&old_name,&authority).unwrap();
        proof.verify(&policy()).unwrap();assert_eq!(proof.successor,next_name);
        assert!(read_optional(dir.path(),&pins_path(&next_name)).unwrap().is_some());
    }

}
