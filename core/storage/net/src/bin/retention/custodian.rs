//! Root owns receipt keys, snapshots and the only durable signing boundary.
use commonty_storage::{boxes::{atomic_write,DirStore},coverage::{self,Operation,Request,Response},paged::{self,Cursor,PageDir,Tree},pin_ledger::Dep};
use commonty_storage_net::config::BoxConfig;
use ed25519_dalek::SigningKey;
use std::{fs,io,path::{Path,PathBuf},os::unix::{fs::PermissionsExt,net::UnixListener}};
use super::retention_rootfs as rootfs;
fn custody_dir()->PathBuf {
    #[cfg(not(test))] {PathBuf::from("/var/lib/commonty-retention-custodian")}
    #[cfg(test)] {std::env::temp_dir().join(format!("commonty-custodian-unit-{}",std::process::id()))}
}
fn bad(e:impl ToString)->io::Error{io::Error::other(e.to_string())}
fn checkpoint_json<T:serde::Serialize>(value:&T)->io::Result<Vec<u8>> {
    struct Bounded(Vec<u8>);
    impl io::Write for Bounded {
        fn write(&mut self,bytes:&[u8])->io::Result<usize>{if bytes.len()>64*1024*1024usize-self.0.len(){return Err(bad("root audit checkpoint exceeds 64 MiB resource budget"));}self.0.extend_from_slice(bytes);Ok(bytes.len())}
        fn flush(&mut self)->io::Result<()>{Ok(())}
    }
    let mut out=Bounded(Vec::new());serde_json::to_writer(&mut out,value).map_err(bad)?;Ok(out.0)
}
fn checkpoint_hash<T:serde::Serialize>(value:&T,secret:Option<&[u8;32]>)->io::Result<[u8;32]> {
    struct HashWriter(blake3::Hasher);
    impl io::Write for HashWriter{fn write(&mut self,bytes:&[u8])->io::Result<usize>{self.0.update(bytes);Ok(bytes.len())}fn flush(&mut self)->io::Result<()>{Ok(())}}
    let mut writer=HashWriter(secret.map(blake3::Hasher::new_keyed).unwrap_or_default());serde_json::to_writer(&mut writer,value).map_err(bad)?;Ok(*writer.0.finalize().as_bytes())
}
fn read_bounded(path:impl AsRef<Path>)->io::Result<Vec<u8>>{commonty_storage::retention::read_metadata_paced(path.as_ref(),&mut |_|{})}
pub fn lock()->io::Result<fs::File> {
    fs::create_dir_all(custody_dir())?;fs::set_permissions(custody_dir(),fs::Permissions::from_mode(0o700))?;
    commonty_storage::boxes::exclusive_file_lock(fs::OpenOptions::new().create(true).truncate(false).write(true).open(custody_dir().join("lock"))?)
}
fn id(root:&Path)->String{blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex().to_string()}
fn key(root:&Path)->io::Result<SigningKey>{
    let bytes:[u8;32]=read_bounded(custody_dir().join(id(root)))?.try_into().map_err(|_|bad("invalid root custody key"))?;
    Ok(SigningKey::from_bytes(&bytes))
}
pub fn prepare(cfg:&BoxConfig)->io::Result<()> {
    let _lock=lock()?;
    fs::create_dir_all(custody_dir())?;fs::set_permissions(custody_dir(),fs::Permissions::from_mode(0o700))?;
    for root in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {
        if !root.exists(){continue;}
        let root=fs::canonicalize(root)?;
        migrate_commitments(&root)?;
        let target=custody_dir().join(id(&root));
        let initialized=rootfs::is_file(&root,".retained-v1/root-custody")?;
        if initialized && (!target.is_file() || !journal(&root).join("initialized").is_file()) {return Err(bad("root custody state is missing; recovery must not reset protection"));}
        let existing=match rootfs::read(&root,".retained-v1/authority-key"){Ok(bytes)=>Some(bytes),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
        if target.exists(){
            let held=key(&root)?;
            if existing.as_ref().is_some_and(|bytes|bytes.as_slice()!=held.as_bytes()){return Err(bad("root and legacy retention identities differ"));}
        } else {
            let bytes=match existing {Some(ref bytes)=>bytes.clone(),None=>{let mut seed=[0;32];getrandom::getrandom(&mut seed).map_err(bad)?;seed.to_vec()}};
            if bytes.len()!=32{return Err(bad("invalid legacy retention identity"));}
            atomic_write(&custody_dir(),&id(&root),&bytes,None)?;
            fs::File::open(custody_dir())?.sync_all()?;
        }
        rootfs::remove(&root,".retained-v1/authority-key")?;
        // A public record makes read-only emergency recovery possible without
        // copying the custodian's private state onto recovery disks.
        rootfs::publish(&root,".retained-v1","authority-public",key(&root)?.verifying_key().as_bytes(),None,0o644)?;
        // Existing commitments remain pins across key-custody migration.
        if let Some(entries)=rootfs::names(&root,".retained-v1/pins")? {
            for entry in entries {
                let pin=commonty_storage::pin_ledger::open(&root,&root.join(".retained-v1/pins").join(&entry))?.ok_or_else(||bad("pin ledger vanished during custody migration"))?;
                if ended(&closed(&root)?,pin.name()){continue;}
                let digest:[u8;32]=hex::decode(pin.digest()).map_err(bad)?.try_into().map_err(|_|bad("invalid migrated commitment digest"))?;
                let envelope=commonty_storage::boxes::PieceStore::get(&DirStore::reading_local(&root)?,pin.name())?;
                if blake3::hash(&envelope).as_bytes()!=&digest{return Err(bad("migrated commitment bytes mismatch"));}
                let name=pin.name().to_string();
                save_live(&root,&name,digest,envelope,&mut |f|pin.each(f))?;
            }
        }
        migrate_namespaces(&root,cfg)?;
        if generation(&journal(&root)).is_err(){let mut nonce=[0u8;32];getrandom::getrandom(&mut nonce).map_err(bad)?;write_generation(&journal(&root),true,&nonce)?;}
        atomic_write(&journal(&root),"initialized",key(&root)?.verifying_key().as_bytes(),None)?;
        fs::File::open(journal(&root))?.sync_all()?;
        rootfs::publish(&root,".retained-v1","root-custody",key(&root)?.verifying_key().as_bytes(),None,0o644)?;
    }
    Ok(())
}
// A receipt can reuse immutable held coverage while still verifying every
// dependency before signing. The key includes the complete pin ledger, so
// extending a commitment's dependencies cannot reuse incomplete coverage.
fn receipt_snapshot(cfg:&BoxConfig,root:&Path,name:&str)->io::Result<(PathBuf,bool)> {
    let ledger=rootfs::read(root,&format!(".retained-v1/pins/{}",blake3::hash(name.as_bytes()).to_hex()))?;
    let mut identity=name.as_bytes().to_vec();identity.extend(&ledger);
    let relative=format!("coverage/{}",blake3::hash(&identity).to_hex());let state=journal(root);
    if let Ok(bytes)=read_bounded(state.join(&relative)) {
        let snapshot:PathBuf=serde_json::from_slice(&bytes).map_err(bad)?;
        if snapshot.is_dir(){return Ok((snapshot,true));}
    }
    let snapshot=super::retention_snapshots::cover(cfg,root)?;
    atomic_write(&state,&relative,&serde_json::to_vec(&snapshot).map_err(bad)?,None)?;
    fs::File::open(state.join("coverage"))?.sync_all()?;
    Ok((snapshot,false))
}

fn dispatch(cfg:&BoxConfig,request:Request)->io::Result<Vec<u8>> {
    let root=fs::canonicalize(&request.root)?;
    let allowed=std::iter::once(&cfg.data).chain(cfg.disks.iter()).any(|p|fs::canonicalize(p).is_ok_and(|p|p==root));
    if !allowed{return Err(bad("unregistered receipt custody root"));}
    let key=key(&root)?;
    if read_bounded(journal(&root).join("initialized"))?!=key.verifying_key().as_bytes(){return Err(bad("root custody initialization mismatch"));}
    if let Operation::Latch{namespace:name}|Operation::Protection{namespace:name}|Operation::Receipt{name,..}|Operation::Expiry{name}=&request.operation {
        if ended(&closed(&root)?,&format!("{name}/")){return Err(bad("the account is closed"));}
    }
    match request.operation {
        Operation::Identity=>Ok(key.verifying_key().to_bytes().to_vec()),
        Operation::Latch{namespace}=>{
            let snapshot=super::retention_snapshots::cover(cfg,&root)?;
            if !complete_inventory(cfg,&root,&snapshot,&namespace)? {return Err(bad("root retained inventory lacks home-safe coverage"));}
            set_latch(&root,&namespace)?;latch_receipt(&root,&namespace,&key)
        },
        Operation::Protection{namespace}=>latch_receipt(&root,&namespace,&key),
        Operation::Receipt{name,epoch}=>{
            if retired(cfg,&root,&name)? {return Err(bad("root custodian refuses a retired commitment"));}
            let (snapshot,reused)=receipt_snapshot(cfg,&root,&name)?;
            let binding=super::retention_snapshots::receipt_binding(&root,&snapshot)?;
            let mut verifier=snapshot_verifier(&root,vec![binding])?;
            let store=DirStore::reading(&snapshot)?;
            let bytes=if reused {
                // A cached held view is durable coverage, not permission to
                // acknowledge a presently missing/corrupt ordinary capture.
                let bytes=commonty_storage::retention::receipt_with_key(&DirStore::reading_local(&root)?,&name,epoch,&key)?;
                let receipt:commonty_storage::recovery_certificate::Receipt=serde_json::from_slice(&bytes).map_err(bad)?;
                // checked against the signed receipt before any dependency is read
                let ledger=receipted_ledger(&snapshot,&name,&receipt)?;
                verifier.logical(&snapshot,&name,&hex::encode(receipt.commit))?;
                ledger.each(&mut |Dep(dependency,digest)|verifier.logical(&snapshot,&dependency,&hex::encode(digest)))?;
                bytes
            }else{commonty_storage::retention::receipt_with_verified_paths(&store,&name,epoch,&key,&mut |path,digest|verifier.remember_verified(path,digest))?};
            verifier.flush()?;
            observe_receipt_coverage(&root,&snapshot,&name,&bytes)?;
            let envelope=commonty_storage::boxes::PieceStore::get(&store,&name)?;
            check_namespace(&root,&name,&envelope)?;
            remember_receipt(&root,&snapshot,&name,&bytes,envelope)?;
            Ok(bytes)
        },
        Operation::Expiry{name}=>{
            if retired(cfg,&root,&name)? {return read_bounded(journal(&root).join(expiry_path(&name)));}
            // A negative inventory query must not create a held snapshot. This
            // preflight is only an optimization; validate again in the held view.
            commonty_storage::retention_lifecycle::retirement_proof_with_key(&root,&name,&key)?;
            // Read a consistent held view, not mutable daemon state across
            // multiple reads while an expiry transition is being committed.
            let snapshot=super::retention_snapshots::cover(cfg,&root)?;
            let proof=commonty_storage::retention_lifecycle::retirement_proof_with_key(&snapshot,&name,&key)?;
            proof.verify(&cfg.retention_time_policy.clone().unwrap_or_else(commonty_storage::time_evidence::Policy::public_default))?;
            let bytes=root_expiry(cfg,&root,&snapshot,proof,&key)?;
            rootfs::publish(&root,".retained-v1/expiry-proofs",&blake3::hash(name.as_bytes()).to_hex(),&bytes,Some(0o755),0o644)?;
            Ok(bytes)
        },
    }
}
/// Only a successful mutation changes root journal bytes, so only it publishes
/// accounting; a publication failure never turns its durable answer into an
/// error, and the periodic worker publishes again. Root lock must be held.
fn answer(cfg:&BoxConfig,request:Request,dispatch:&dyn Fn(&BoxConfig,Request)->io::Result<Vec<u8>>,publish:&dyn Fn(&BoxConfig)->io::Result<()>)->io::Result<Vec<u8>> {
    let mutates=matches!(request.operation,Operation::Receipt{..}|Operation::Latch{..}|Operation::Expiry{..});
    let result=dispatch(cfg,request);
    if mutates && result.is_ok() {if let Err(error)=publish(cfg){eprintln!("custody accounting publication deferred: {error}");}}
    result
}
pub fn serve(cfg:&BoxConfig)->io::Result<()> {
    // records written in format 1 become format 2 before anything reads them
    {let _lock=lock()?;for root in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {if root.exists(){migrate_commitments(&fs::canonicalize(root)?)?;}}}
    let worker_cfg=cfg.clone();
    std::thread::spawn(move||loop{if let Err(error)=collect_time_requests(&worker_cfg){eprintln!("root time collection held: {error}");}
        if let Err(error)=lock().and_then(|_lock|publish_usage(&worker_cfg)){eprintln!("custody accounting publication held: {error}");}
        if let Err(error)=drain_checkpoint_gc(&worker_cfg){eprintln!("checkpoint compaction held: {error}");}std::thread::sleep(std::time::Duration::from_secs(60));});
    if let Some(log)=cfg.users_log_in(&custody_dir()).map_err(bad)? {
        let cfg=cfg.clone();
        commonty_storage_net::closed::watch(log,move|ended|if let Err(error)=close_ended(&cfg,ended,&||Box::new(commonty_storage_net::closed::Roughtime)){eprintln!("closed: {error}");});
    }
    let socket=cfg.retention_custodian_socket.as_ref().ok_or_else(||bad("custodian socket is required"))?;
    if socket.exists(){commonty_storage::nofollow::remove_file(socket)?;}
    let listener=UnixListener::bind(socket)?;fs::set_permissions(socket,fs::Permissions::from_mode(0o660))?;
    // Serial signing also bounds snapshot creation and shares the custodian
    // lock with periodic cleanup; no caller can supply a shell command/path.
    for stream in listener.incoming(){
        let mut stream=coverage::DeadlineStream::new(stream?,std::time::Duration::from_secs(60));
        let result=(||{let request:Request=serde_json::from_slice(&coverage::read_frame(&mut stream)?).map_err(bad)?;let _lock=lock()?;answer(cfg,request,&dispatch,&publish_usage)})();
        let response=match result{Ok(body)=>Response{error:None,body},Err(e)=>Response{error:Some(e.to_string()),body:vec![]}};
        let _=coverage::write_frame(&mut stream,&coverage::encode_frame(&response)?);
    }
    Ok(())
}

/// A commitment as callers hand it over, and as format 1 stored it whole.
#[derive(serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Commitment {name:String,digest:[u8;32],dependencies:Vec<(String,[u8;32])>,#[serde(default,skip_serializing_if="Option::is_none")] retired_membership:Option<Vec<String>>,#[serde(with="compact_envelope")] envelope:Vec<u8>}
fn dependency_member(name:&str,digest:&[u8;32])->String {
    let mut hash=blake3::Hasher::new();hash.update(b"commonty retired root dependency membership v1\0");hash.update(&(name.len() as u64).to_le_bytes());hash.update(name.as_bytes());hash.update(digest);hash.finalize().to_hex().to_string()
}
#[cfg(test)]
fn compact_membership(dependencies:&[(String,[u8;32])])->Vec<String>{let mut hashes:Vec<_>=dependencies.iter().map(|(n,d)|dependency_member(n,d)).collect();hashes.sort();hashes.dedup();hashes}
const RECORD_FORMAT:u32=2;
/// Format 2 of a root commitment: the identity and envelope, with the
/// dependency list (or, once retired, the membership hashes) as a paged tree
/// under `commit-pages/<key>/<generation>/`. The record's atomic write is the
/// commit point; its pages are flushed first.
#[derive(Clone,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {format:u32,name:String,digest:[u8;32],generation:String,dependencies:Tree<Dep>,#[serde(default,skip_serializing_if="Option::is_none")] retired_membership:Option<Tree<String>>,#[serde(with="compact_envelope")] envelope:Vec<u8>}
struct Held {record:Record,pages:PathBuf}
fn pages_of(state:&Path,name:&str)->PathBuf {state.join("commit-pages").join(blake3::hash(name.as_bytes()).to_hex().as_str())}
impl Held {
    fn retired(&self)->bool {self.record.retired_membership.is_some()}
    fn source(&self)->PageDir<'static> {PageDir::new(&self.pages,None)}
    fn count(&self)->u64 {self.record.dependencies.count+self.record.retired_membership.as_ref().map_or(0,|t|t.count)}
    fn each_dependency(&self,pace:&mut dyn FnMut(usize),f:&mut dyn FnMut(Dep)->io::Result<()>)->io::Result<()> {
        let dir=self.source();let src=paged::Paced{inner:&dir,pace:std::cell::RefCell::new(pace)};
        for d in Cursor::start(&src,&self.record.dependencies)? {f(d?)?;}Ok(())
    }
    /// Every membership hash this record holds an obligation for.
    fn each_member(&self,pace:&mut dyn FnMut(usize),f:&mut dyn FnMut(String)->io::Result<()>)->io::Result<()> {
        f(dependency_member(&self.record.name,&self.record.digest))?;
        self.each_dependency(&mut *pace,&mut |d|f(dependency_member(&d.0,&d.1)))?;
        if let Some(members)=&self.record.retired_membership {let dir=self.source();let src=paged::Paced{inner:&dir,pace:std::cell::RefCell::new(pace)};for m in Cursor::start(&src,members)? {f(m?)?;}}
        Ok(())
    }
    fn covers(&self,name:&str,digest:&[u8;32],pace:&mut dyn FnMut(usize))->io::Result<bool> {
        if self.record.name==name && &self.record.digest==digest {return Ok(true);}
        let dir=self.source();let src=paged::Paced{inner:&dir,pace:std::cell::RefCell::new(pace)};
        if paged::equal_range(&src,&self.record.dependencies,&|d:&Dep|d.0.as_str().cmp(name))?.iter().any(|d|&d.1==digest) {return Ok(true);}
        let member=dependency_member(name,digest);
        Ok(match &self.record.retired_membership {Some(t)=>!paged::equal_range(&src,t,&|m:&String|m.cmp(&member))?.is_empty(),None=>false})
    }
}
fn load(path:&Path)->io::Result<Held> {
    let bytes=read_bounded(path)?;
    if !bytes.starts_with(b"{\"format\":") {return Err(io::Error::new(io::ErrorKind::WouldBlock,"root commitment awaits format 2 migration"));}
    let record:Record=serde_json::from_slice(&bytes).map_err(bad)?;
    if record.format!=RECORD_FORMAT || record.generation.is_empty() || !record.generation.bytes().all(|b|b.is_ascii_hexdigit()) {return Err(bad("unsupported root commitment record"));}
    let state=path.parent().and_then(Path::parent).ok_or_else(||bad("root commitment path"))?;
    let pages=pages_of(state,&record.name).join(&record.generation);
    if path!=state.join(committed_path(&record.name)) {return Err(bad("root commitment ledger identity mismatch"));}
    Ok(Held{record,pages})
}
fn load_name(state:&Path,name:&str)->io::Result<Option<Held>> {
    match load(&state.join(committed_path(name))) {Ok(h)=>Ok(Some(h)),Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e)}
}
fn new_generation()->io::Result<String> {let mut g=[0u8;16];getrandom::getrandom(&mut g).map_err(bad)?;Ok(hex::encode(g))}
// the record becomes durable after its pages; older generations go after it
fn publish_record(state:&Path,record:&Record)->io::Result<()> {
    bootstrap_root_index(state)?;
    let held=Held{pages:pages_of(state,&record.name).join(&record.generation),record:record.clone()};
    index_held(&mut commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(state),true)?,&held)?;
    let mut nonce=[0u8;32];getrandom::getrandom(&mut nonce).map_err(bad)?;
    write_generation(state,false,&nonce)?;
    let bytes=serde_json::to_vec(record).map_err(bad)?;
    atomic_write(state,&committed_path(&record.name),&bytes,None)?;
    fs::File::open(state.join("commits"))?.sync_all()?;
    commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(state),true)?.mark_current(&state.join("commits"))?;
    write_generation(state,true,&nonce)?;
    paged::remove_other_generations(&pages_of(state,&record.name),Some(&record.generation),usize::MAX)?;Ok(())
}
/// Saves a live commitment: `each` gives its dependencies in increasing
/// order, merged with any already held. A retired record stays retired.
fn save_live(root:&Path,name:&str,digest:[u8;32],envelope:Vec<u8>,each:paged::Produce<'_,Dep>)->io::Result<()> {
    let state=journal(root);fs::create_dir_all(state.join("commits"))?;
    let old=load_name(&state,name)?;
    if let Some(old)=&old {
        if old.record.name!=name||old.record.digest!=digest{return Err(bad("root commitment identity collision"));}
        if old.retired(){return Err(bad("retired root commitment cannot be republished as live"));}
    }
    let generation=new_generation()?;
    let dir=pages_of(&state,name).join(&generation);
    let tree={
        let mut pages=PageDir::new(&dir,None);let mut builder=paged::Builder::new(&mut pages);
        let source=old.as_ref().map(|o|o.source());
        let mut previous:Box<dyn Iterator<Item=io::Result<Dep>>>=match (&old,&source) {(Some(o),Some(src))=>Box::new(Cursor::start(src,&o.record.dependencies)?),_=>Box::new(std::iter::empty())};
        let mut previous=previous.by_ref().peekable();
        let mut last:Option<Dep>=None;
        each(&mut |dep|{
            if last.as_ref().is_some_and(|l|*l>=dep){return Err(io::Error::new(io::ErrorKind::InvalidInput,"root commitment dependencies out of order"));}
            last=Some(dep.clone());
            loop {match previous.peek(){Some(Ok(p)) if *p<dep=>{let p=previous.next().unwrap()?;builder.push(p)?;},Some(Ok(p)) if *p==dep=>{previous.next();break;},Some(Err(_))=>return Err(previous.next().unwrap().unwrap_err()),_=>break}}
            builder.push(dep)
        })?;
        for p in previous {builder.push(p?)?;}
        let tree=builder.finish()?;pages.seal()?;tree
    };
    if let Some(old)=&old {
        if old.record.dependencies==tree && old.record.envelope==envelope {paged::remove_other_generations(&pages_of(&state,name),Some(&old.record.generation),usize::MAX)?;return Ok(());}
    }
    publish_record(&state,&Record{format:RECORD_FORMAT,name:name.into(),digest,generation,dependencies:tree,retired_membership:None,envelope})
}
/// Compacts a retired commitment to the sorted hashes of its dependency
/// memberships: the names and envelope go, every obligation stays checkable.
fn compact_commitment(root:&Path,name:&str)->io::Result<()> {
    let state=journal(root);
    let old=load_name(&state,name)?.ok_or_else(||bad("root never admitted the compacted commitment"))?;
    if old.retired(){return Ok(());}
    let generation=new_generation()?;let dir=pages_of(&state,name).join(&generation);
    let mut pages=PageDir::new(&dir,None);
    let members=paged::sort(&mut pages,&dir.join("scratch"),1<<16,&mut |f|old.each_dependency(&mut |_|{},&mut |d|f(dependency_member(&d.0,&d.1))))?;
    pages.seal()?;
    publish_record(&state,&Record{format:RECORD_FORMAT,name:name.into(),digest:old.record.digest,generation,dependencies:Tree::default(),retired_membership:Some(members),envelope:Vec::new()})
}
/// Tests: a whole commitment, live or compacted.
#[cfg(test)]
fn save_commitment(root:&Path,record:Commitment)->io::Result<()> {
    match record.retired_membership {
        None=>{let mut deps=record.dependencies;deps.sort();deps.dedup();save_live(root,&record.name,record.digest,record.envelope,&mut |f|{for (n,d) in &deps{f(Dep(n.clone(),*d))?;}Ok(())})},
        Some(members)=>{
            if !record.dependencies.is_empty() || !record.envelope.is_empty(){return Err(bad("root tombstone compaction changed a dependency obligation"));}
            let state=journal(root);
            if let Some(old)=load_name(&state,&record.name)? {
                if old.record.digest!=record.digest{return Err(bad("root commitment identity collision"));}
                let mut held=Vec::new();
                if old.retired(){old.each_member(&mut |_|{},&mut |m|{held.push(m);Ok(())})?;held.remove(0);}
                else {old.each_dependency(&mut |_|{},&mut |d|{held.push(dependency_member(&d.0,&d.1));Ok(())})?;held.sort();held.dedup();}
                if held!=members{return Err(bad(if old.retired(){"retired root commitment cannot be republished as live"}else{"root tombstone compaction changed a dependency obligation"}));}
                return compact_commitment(root,&record.name);
            }
            Err(bad("root never admitted the compacted commitment"))
        }
    }
}
/// Rewrites format 1 records (each held whole, within its read bound) as
/// format 2, one atomic record write each, then drops pages no record names.
/// Interrupted, a rerun converts the rest; converted records are skipped.
fn migrate_commitments(root:&Path)->io::Result<usize> {
    let state=journal(root);let mut converted=0;
    let entries=match fs::read_dir(state.join("commits")){Ok(v)=>Some(v),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    for entry in entries.into_iter().flatten() {
        let path=entry?.path();let bytes=read_bounded(&path)?;
        if bytes.starts_with(b"{\"format\":") {continue;}
        let old:Commitment=serde_json::from_slice(&bytes).map_err(bad)?;drop(bytes);
        if path!=state.join(committed_path(&old.name)){return Err(bad("root commitment ledger identity mismatch"));}
        let generation=new_generation()?;let dir=pages_of(&state,&old.name).join(&generation);
        let mut pages=PageDir::new(&dir,None);
        let mut deps=old.dependencies;deps.sort();deps.dedup();
        let dependencies=paged::build(&mut pages,deps.into_iter().map(|(n,d)|Ok(Dep(n,d))))?;
        let retired_membership=match old.retired_membership {Some(mut m)=>{m.sort();m.dedup();Some(paged::build(&mut pages,m.into_iter().map(Ok))?)},None=>None};
        pages.seal()?;
        // the index is rebuilt once every record is in format 2
        let record=Record{format:RECORD_FORMAT,name:old.name,digest:old.digest,generation,dependencies,retired_membership,envelope:old.envelope};
        let mut nonce=[0u8;32];getrandom::getrandom(&mut nonce).map_err(bad)?;
        write_generation(&state,false,&nonce)?;
        atomic_write(&state,&committed_path(&record.name),&serde_json::to_vec(&record).map_err(bad)?,None)?;
        fs::File::open(state.join("commits"))?.sync_all()?;
        write_generation(&state,true,&nonce)?;
        paged::remove_other_generations(&pages_of(&state,&record.name),Some(&record.generation),usize::MAX)?;
        converted+=1;
    }
    if converted>0 {
        let file=commonty_storage::reference_index::path(&state);
        match commonty_storage::nofollow::remove_file(file.join("root")){Ok(())=>{},Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e)}
    }
    let pages=state.join("commit-pages");
    let entries=match fs::read_dir(&pages){Ok(v)=>Some(v),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    for entry in entries.into_iter().flatten() {
        let entry=entry?;let key=entry.file_name().to_string_lossy().into_owned();
        match load(&state.join("commits").join(&key)) {
            Ok(held)=>{paged::remove_other_generations(&entry.path(),Some(&held.record.generation),usize::MAX)?;},
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{paged::remove_other_generations(&entry.path(),None,usize::MAX)?;commonty_storage::nofollow::remove_dir(entry.path())?;},
            Err(e)=>return Err(e),
        }
    }
    Ok(converted)
}
#[cfg(test)]
fn covers(record:&Held,name:&str,digest:&str,pace:&mut dyn FnMut(usize))->io::Result<bool>{
    let digest:[u8;32]=hex::decode(digest).map_err(bad)?.try_into().map_err(|_|bad("invalid retained version digest"))?;
    record.covers(name,&digest,pace)
}
// Root-private records are not signed as JSON. Preserve exact signed envelope
// bytes while avoiding numeric-array expansion; read older arrays for migration.
mod compact_envelope {
    use base64::Engine;use serde::{Deserialize,Serializer,Deserializer};
    pub fn serialize<S:Serializer>(bytes:&[u8],serializer:S)->Result<S::Ok,S::Error>{serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))}
    pub fn deserialize<'de,D:Deserializer<'de>>(deserializer:D)->Result<Vec<u8>,D::Error>{
        #[derive(Deserialize)]#[serde(untagged)]enum Form{Encoded(String),Legacy(Vec<u8>)}
        match Form::deserialize(deserializer)?{Form::Legacy(bytes)=>Ok(bytes),Form::Encoded(value)=>base64::engine::general_purpose::STANDARD.decode(value).map_err(serde::de::Error::custom)}
    }
}
fn journal(root:&Path)->PathBuf {custody_dir().join(format!("journal-{}",id(root)))}
fn committed_path(name:&str)->String {format!("commits/{}",blake3::hash(name.as_bytes()).to_hex())}
fn index_held(index:&mut commonty_storage::reference_index::ReferenceIndex,held:&Held)->io::Result<()> {
    index.replace_streamed(blake3::hash(held.record.name.as_bytes()).to_hex().as_str(),&commonty_storage::retention_rpc::namespace(&held.record.name),&mut |f|{
        f(&held.record.name)?;let mut last=String::new();held.each_dependency(&mut |_|{},&mut |d|{if d.0!=last{f(&d.0)?;last=d.0;}Ok(())})
    })
}
// A cache: rebuilt once per process from the records, and whenever stale.
fn bootstrap_root_index(state:&Path)->io::Result<()> {
    use commonty_storage::reference_index::{ReferenceIndex,path};let file=path(state);
    static REBUILT:std::sync::Mutex<std::collections::BTreeSet<PathBuf>>=std::sync::Mutex::new(std::collections::BTreeSet::new());
    let first=!REBUILT.lock().unwrap_or_else(|e|e.into_inner()).contains(state);
    // an unreadable cache is started again
    let mut index=match ReferenceIndex::open(&file,true){Ok(index)=>index,Err(_)=>{commonty_storage::nofollow::remove_file(file.join("root"))?;ReferenceIndex::open(&file,true)?}};
    let directory=state.join("commits");if !first && index.current(&directory)?{return Ok(());}
    index.begin_rebuild()?;
    match fs::read_dir(&directory){Ok(entries)=>for entry in entries{let held=load(&entry?.path())?;index_held(&mut index,&held)?;},Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}
    index.finish_rebuild(&directory)?;
    REBUILT.lock().unwrap_or_else(|e|e.into_inner()).insert(state.to_path_buf());Ok(())
}
fn generation(state:&Path)->io::Result<Vec<u8>> {
    let bytes=read_bounded(state.join("commit-generation"))?;
    if bytes.len()!=33 || bytes[0]!=1{return Err(io::Error::new(io::ErrorKind::WouldBlock,"root commitment publication is incomplete"));}Ok(bytes)
}
fn write_generation(state:&Path,complete:bool,nonce:&[u8;32])->io::Result<()> {
    let mut bytes=vec![u8::from(complete)];bytes.extend(nonce);atomic_write(state,"commit-generation",&bytes,None)?;fs::File::open(state)?.sync_all()
}
// a relative name with only plain parts: nothing absolute, empty, `.` or `..`
fn plain(relative:&str)->bool {
    !relative.is_empty() && relative.len()<=4096 && !relative.starts_with('/') && !relative.contains(['\\','\0'])
        && relative.split('/').all(|p|!p.is_empty() && p!="." && p!=".." && p.len()<=255)
}
/// The pin ledger a receipt was signed from, read from a snapshot the
/// unprivileged daemon wrote, so nothing in it is trusted: its identity must
/// be the commitment's, every dependency a plain name under the commitment's
/// prefix, and the prefix-stripped list must hash to the signed receipt's
/// manifest, all before any dependency is used.
fn receipted_ledger(snapshot:&Path,name:&str,receipt:&commonty_storage::recovery_certificate::Receipt)->io::Result<commonty_storage::pin_ledger::Stored> {
    let ledger=commonty_storage::retention::open_ledger(snapshot,name)?.ok_or_else(||bad("receipted commitment has no pin ledger"))?;
    if ledger.name()!=name || ledger.digest()!=hex::encode(receipt.commit){return Err(bad("receipted commitment ledger identity mismatch"));}
    let prefix=name.split_once("recovery/commits/").map(|(p,_)|p).ok_or_else(||bad("invalid receipt commit name"))?;
    let mut hash=blake3::Hasher::new();hash.update(b"[");let mut first=true;
    ledger.each(&mut |Dep(dependency,digest)|{
        let relative=dependency.strip_prefix(prefix).ok_or_else(||bad("ledger dependency outside the commitment's namespace"))?;
        if !plain(relative){return Err(bad("ledger dependency is not a plain name"));}
        if !first{hash.update(b",");}first=false;
        hash.update(&serde_json::to_vec(&(relative,digest)).map_err(bad)?);Ok(())
    })?;
    hash.update(b"]");
    if hash.finalize().as_bytes()!=&receipt.manifest{return Err(bad("pin ledger differs from the signed receipt"));}
    Ok(ledger)
}
fn remember_receipt(root:&Path,snapshot:&Path,name:&str,bytes:&[u8],envelope:Vec<u8>)->io::Result<()> {
    let receipt:commonty_storage::recovery_certificate::Receipt=serde_json::from_slice(bytes).map_err(bad)?;
    let ledger=receipted_ledger(snapshot,name,&receipt)?;
    save_live(root,name,receipt.commit,envelope,&mut |f|ledger.each(f))
}
fn expiry_path(name:&str)->String {format!("completed/{}",blake3::hash(name.as_bytes()).to_hex())}
fn retired(cfg:&BoxConfig,root:&Path,name:&str)->io::Result<bool> {
    match read_bounded(journal(root).join(expiry_path(name))) {
        Ok(bytes)=>{
            let proof:commonty_storage::retention_lifecycle::ExpiryProof=serde_json::from_slice(&bytes).map_err(bad)?;
            if proof.predecessor!=name || proof.authority!=key(root)?.verifying_key().to_bytes(){return Err(bad("root retirement identity mismatch"));}
            proof.verify(&cfg.retention_time_policy.clone().unwrap_or_else(commonty_storage::time_evidence::Policy::public_default))?;
            Ok(true)
        },Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(false),Err(e)=>Err(e),
    }
}
/// All challenges and accepted records live outside the retention UID. This
/// extra root interval is never inferred from a daemon's own clock journal.
type Elapsed=(commonty_storage::time_evidence::Retirement,[u8;32],commonty_storage::time_evidence::Evidence);
fn elapsed(cfg:&BoxConfig,root:&Path,record:&[u8])->io::Result<Option<Elapsed>> {
    let state=journal(root);let slot=state.join(format!("clocks/{}",blake3::hash(record).to_hex()));
    if let Ok(id)=fs::read_to_string(&slot){if !commonty_storage::retention_lifecycle::retry_due(&state,&id){return Ok(None);}}
    let result=elapsed_with(cfg,root,record,&|policy,nonce|cached_time(&state,policy,nonce));
    if matches!(&result,Ok(None)){if let Ok(id)=fs::read_to_string(slot){commonty_storage::retention_lifecycle::defer_retry(&state,&id,86400)?;}}
    result
}
#[derive(serde::Serialize,serde::Deserialize)]
struct TimeRequest {policy:commonty_storage::time_evidence::Policy,nonce:[u8;32]}
fn cached_time(state:&Path,policy:&commonty_storage::time_evidence::Policy,nonce:&[u8;32])->io::Result<commonty_storage::time_evidence::Evidence>{
    let id=hex::encode(nonce);let pending=format!("time-pending/{id}");let inbox=format!("time-inbox/{id}");
    match read_bounded(state.join(&inbox)) {
        Ok(bytes)=>{
            let evidence=serde_json::from_slice(&bytes).map_err(bad)?;commonty_storage::time_evidence::verify(policy,nonce,&evidence)?;
            // Consumption may be replayed after a crash; the authenticated
            // nonce stays bound to exactly this retirement generation.
            commonty_storage::nofollow::remove_file(state.join(&inbox))?;
            if state.join(&pending).exists(){commonty_storage::nofollow::remove_file(state.join(&pending))?;}
            return Ok(evidence);
        },Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e),
    }
    if !state.join(&pending).exists(){atomic_write(state,&pending,&serde_json::to_vec(&TimeRequest{policy:policy.clone(),nonce:*nonce}).map_err(bad)?,None)?;fs::File::open(state.join("time-pending"))?.sync_all()?;}
    Err(io::Error::new(io::ErrorKind::WouldBlock,"authenticated time collection queued outside custody lock"))
}
#[derive(serde::Serialize,serde::Deserialize)]
struct ScheduleCursor {identity:(u64,u64),generation:Vec<u8>,cookie:i64}
#[derive(serde::Serialize,serde::Deserialize)]
struct AuthenticatedCursor {cursor:ScheduleCursor,mac:[u8;32]}
fn schedule_mac(root:&Path,label:&str,cursor:&ScheduleCursor)->io::Result<[u8;32]>{
    let secret=blake3::derive_key("commonty root bounded directory schedule v1",key(root)?.as_bytes());
    checkpoint_hash(&(label,cursor),Some(&secret))
}
/// Scheduling only: cookies cycle at EOF; newly inserted entries are visited on
/// the next cycle. These cursors can never establish absence or authorize GC.
fn scheduled_names(root:&Path,directory:&Path,label:&str,limit:usize,publication:Vec<u8>)->io::Result<Vec<String>> {
    let Some(identity)=directory_identity(directory)? else{return Ok(vec![])};
    let state=journal(root);let slot=format!("schedule-cursors/{}",blake3::hash(label.as_bytes()).to_hex());
    let old=match read_bounded(state.join(&slot)){Ok(bytes)=>{let value:AuthenticatedCursor=serde_json::from_slice(&bytes).map_err(bad)?;if schedule_mac(root,label,&value.cursor)?!=value.mac{return Err(bad("root scheduling cursor authentication failed"));}Some(value.cursor)},Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    let mut cursor=old.filter(|c|c.identity==identity&&c.generation==publication).unwrap_or(ScheduleCursor{identity,generation:publication,cookie:0});
    let file=fs::File::open(directory)?;let mut entries=rustix::fs::Dir::read_from(&file)?;entries.seek(cursor.cookie)?;
    let mut names=Vec::new();
    while names.len()<limit {
        let Some(entry)=entries.next() else{cursor.cookie=0;break};let entry=entry?;let name=entry.file_name().to_str().map_err(bad)?;cursor.cookie=entry.offset();
        if name!="."&&name!=".."{names.push(name.to_string());}
    }
    let mac=schedule_mac(root,label,&cursor)?;
    atomic_write(&state,&slot,&checkpoint_json(&AuthenticatedCursor{cursor,mac})?,None)?;
    fs::File::open(state.join("schedule-cursors"))?.sync_all()?;Ok(names)
}

/// Only this worker contacts external clocks. It never holds the root lock
/// across network I/O; bounded jobs keep a large/offline queue from monopolizing
/// receipt issuance. Queue records contain no user payload.
pub fn collect_time_requests(cfg:&BoxConfig)->io::Result<()> {
    static NEXT_ROOT:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
    let mut remaining=3usize;
    let roots:Vec<_>=std::iter::once(&cfg.data).chain(cfg.disks.iter()).collect();
    let start=NEXT_ROOT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)%roots.len();
    for root in roots.iter().cycle().skip(start).take(roots.len()) {
        if remaining==0{break;}
        if !root.exists(){continue;}
        let root=fs::canonicalize(root)?;let state=journal(&root);
        let selected={let _lock=lock()?;scheduled_names(&root,&state.join("time-pending"),"time-pending",remaining,vec![])?};
        for id in selected {
            remaining-=1;if state.join(format!("time-inbox/{id}")).exists(){continue;}let path=state.join(format!("time-pending/{id}"));let request_bytes=match read_bounded(&path){Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::NotFound=>continue,Err(e)=>return Err(e)};
            let request:TimeRequest=serde_json::from_slice(&request_bytes).map_err(bad)?;
            if id!=hex::encode(request.nonce){return Err(bad("time request identity mismatch"));}
            let evidence=commonty_storage::time_evidence::collect(&request.policy,&request.nonce);
            let _lock=lock()?;
            if read_bounded(&path).is_ok_and(|now|now==request_bytes){if let Ok(evidence)=evidence{commonty_storage::time_evidence::verify(&request.policy,&request.nonce,&evidence)?;atomic_write(&state,&format!("time-inbox/{id}"),&serde_json::to_vec(&evidence).map_err(bad)?,None)?;}}
        }
    }Ok(())
}

fn elapsed_with(cfg:&BoxConfig,root:&Path,record:&[u8],collect:&impl Fn(&commonty_storage::time_evidence::Policy,&[u8;32])->io::Result<commonty_storage::time_evidence::Evidence>)->io::Result<Option<Elapsed>> {
    use commonty_storage::time_evidence as time;
    let state=journal(root);fs::create_dir_all(&state)?;
    let slot=format!("clocks/{}",blake3::hash(record).to_hex());
    let retirement=match fs::read_to_string(state.join(&slot)) {
        Ok(id)=>time::load(&state,&id)?,
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{
            let r=time::begin(&state,record,&cfg.retention_time_policy.clone().unwrap_or_else(time::Policy::public_default))?;
            atomic_write(&state,&slot,r.id.as_bytes(),None)?;fs::File::open(state.join("clocks"))?.sync_all()?;r
        },Err(e)=>return Err(e),
    };
    if retirement.record!=record{return Err(bad("root retirement record mismatch"));}
    if retirement.start.is_none(){
        time::anchor(&state,&retirement.id,collect(&retirement.policy,&retirement.nonce)?)?;
        return Ok(None);
    }
    let base=state.join(format!(".retained-v1/retirements/{}",retirement.id));
    if let (Ok(nonce),Ok(evidence))=(read_bounded(base.join("expiry-nonce")),read_bounded(base.join("expiry-evidence"))) {
        let nonce:[u8;32]=nonce.try_into().map_err(|_|bad("invalid root expiry nonce"))?;
        let evidence:time::Evidence=serde_json::from_slice(&evidence).map_err(bad)?;
        if time::expired(&retirement,&nonce,&evidence)? {return Ok(Some((retirement,nonce,evidence)));}
    }
    let pending_nonce=read_bounded(base.join("expiry-nonce")).ok().and_then(|v|<[u8;32]>::try_from(v).ok()).filter(|n|state.join(format!("time-pending/{}",hex::encode(n))).exists());
    let nonce=match pending_nonce{Some(nonce)=>nonce,None=>time::new_expiry_challenge(&state,&retirement.id)?};
    let evidence=collect(&retirement.policy,&nonce)?;
    if time::authorize(&state,&retirement.id,&evidence)?{Ok(Some((retirement,nonce,evidence)))}else{Ok(None)}
}
fn root_expiry(cfg:&BoxConfig,root:&Path,snapshot:&Path,mut proof:commonty_storage::retention_lifecycle::ExpiryProof,key:&SigningKey)->io::Result<Vec<u8>> {
    use ed25519_dalek::Signer;
    let state=journal(root);
    let accepted=load_name(&state,&proof.predecessor)?.ok_or_else(||bad("root never admitted predecessor"))?.record;
    if accepted.name!=proof.predecessor{return Err(bad("root never admitted predecessor"));}
    let successor=rootfs::read(snapshot,&proof.successor)?;
    if proof.predecessor.starts_with("s/") {
        let before=commonty_storage::shared_recovery::Envelope::parse(&accepted.envelope).map_err(bad)?;
        let after=commonty_storage::shared_recovery::Envelope::parse(&successor).map_err(bad)?;
        if !after.verify_successor(&before) || before.protected && !after.protected {return Err(bad("root refuses unauthorized shared successor"));}
    } else {
        let (before,a)=commonty_storage::recovery::Envelope::parse(&accepted.envelope).map_err(bad)?;
        let (after,b)=commonty_storage::recovery::Envelope::parse(&successor).map_err(bad)?;
        if (a.encode()!=b.encode() && !b.replaces_valid(&a)) || before.protected && !after.protected {return Err(bad("root refuses protection downgrade"));}
    }
    let Some((retirement,nonce,evidence))=elapsed(cfg,root,&proof.retirement.record)? else{return Err(bad("root custody retirement interval is still pending"));};
    proof.retirement=retirement;proof.expiry_nonce=nonce;proof.expiry=evidence;proof.signature.clear();
    let mut message=b"commonty durable retirement expiry v1\0".to_vec();message.extend(serde_json::to_vec(&proof).map_err(bad)?);
    proof.signature=key.sign(&message).to_bytes().to_vec();
    proof.verify(&cfg.retention_time_policy.clone().unwrap_or_else(commonty_storage::time_evidence::Policy::public_default))?;
    let bytes=serde_json::to_vec(&proof).map_err(bad)?;
    atomic_write(&state,&expiry_path(&proof.predecessor),&bytes,None)?;fs::File::open(state.join("completed"))?.sync_all()?;
    // The signed proof and dependency/identity tombstone remain. The obsolete
    // encrypted envelope is no longer needed to revalidate a finalized expiry.
    compact_commitment(root,&accepted.name)?;
    Ok(bytes)
}
fn version_record(name:&str,digest:&str)->Vec<u8> {serde_json::to_vec(&serde_json::json!({"RootVersion":{"name":name,"digest":digest}})).unwrap()}
/// Reset independent missing-version intervals when a root-observed snapshot
/// covers that version again. Old signed time cannot authorize a later reuse.
fn observe_receipt_coverage(root:&Path,snapshot:&Path,name:&str,bytes:&[u8])->io::Result<()> {
    let receipt:commonty_storage::recovery_certificate::Receipt=serde_json::from_slice(bytes).map_err(bad)?;
    let ledger=receipted_ledger(snapshot,name,&receipt)?;
    let state=journal(root);let mut changed=false;
    let mut reset=|name:&str,digest:&[u8;32]|->io::Result<()>{
        let path=state.join(format!("clocks/{}",blake3::hash(&version_record(name,&hex::encode(digest))).to_hex()));
        match commonty_storage::nofollow::remove_file(path){Ok(())=>changed=true,Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}Ok(())
    };
    reset(name,&receipt.commit)?;
    ledger.each(&mut |Dep(n,d)|reset(&n,&d))?;
    if changed{fs::File::open(state.join("clocks"))?.sync_all()?;}Ok(())
}
#[derive(serde::Serialize,serde::Deserialize)]
struct CoverageAudit {binding:MemoBinding,directory:Option<(u64,u64)>,cookie:i64,complete:bool}
#[derive(serde::Serialize,serde::Deserialize)]
struct CoverageCheckpoint {audit:CoverageAudit,mac:[u8;32]}
/// Root lock must be held. Only clocks whose versions exist in this immutable
/// view are reset; a partial pass cannot authorize any snapshot release.
pub fn observe_coverage_resumable(root:&Path,binding:MemoBinding)->io::Result<bool>{
    let state=journal(root);let directory=state.join("clocks");let identity=directory_identity(&directory)?;
    let view_key=blake3::hash(binding.view.as_os_str().as_encoded_bytes()).to_hex().to_string();let slot=format!("coverage-audits/{view_key}/{view_key}");
    let secret=blake3::derive_key("commonty immutable snapshot clock reset v1",key(root)?.as_bytes());
    let old=match read_bounded(state.join(&slot)){Ok(bytes)=>serde_json::from_slice::<CoverageCheckpoint>(&bytes).ok().filter(|c|checkpoint_hash(&c.audit,Some(&secret)).ok()==Some(c.mac)),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    let mut audit=old.map(|c|c.audit).filter(|a|a.binding==binding&&a.directory==identity).unwrap_or(CoverageAudit{binding,directory:identity,cookie:0,complete:identity.is_none()});
    if !audit.complete {
        let file=fs::File::open(&directory)?;let mut entries=rustix::fs::Dir::read_from(&file)?;entries.seek(audit.cookie)?;let mut count=0usize;
        while count<32 {
            let Some(entry)=entries.next() else{audit.complete=true;break};let entry=entry?;let name=entry.file_name().to_str().map_err(bad)?;
            if name=="."||name==".."{audit.cookie=entry.offset();continue;}
            let path=directory.join(name);let raw=read_bounded(&path)?;if raw.len()!=64{return Err(bad("invalid root clock identity length"));}let id=std::str::from_utf8(&raw).map_err(bad)?;
            let retirement=commonty_storage::time_evidence::load(&state,id)?;let record:serde_json::Value=serde_json::from_slice(&retirement.record).map_err(bad)?;
            if let Some(version)=record.get("RootVersion") {
                let name=version.get("name").and_then(|v|v.as_str()).ok_or_else(||bad("invalid root version clock"))?;let digest=version.get("digest").and_then(|v|v.as_str()).ok_or_else(||bad("invalid root version digest"))?;
                if DirStore::reading(&audit.binding.view)?.retained_versions_for_name(name)?.iter().any(|v|v.digest==digest){commonty_storage::nofollow::remove_file(path)?;}
            }
            audit.cookie=entry.offset();count+=1;
        }
        fs::File::open(&directory)?.sync_all()?;
    }
    let complete=audit.complete;let immutable_view=audit.binding.view.clone();let mac=checkpoint_hash(&audit,Some(&secret))?;
    atomic_write(&state,&slot,&checkpoint_json(&CoverageCheckpoint{audit,mac})?,None)?;fs::File::open(state.join("coverage-audits").join(&view_key))?.sync_all()?;
    register_checkpoint(&state,"coverage",&view_key,&view_key,&[&immutable_view])?;
    Ok(complete)
}

#[cfg(test)]
pub fn observe_coverage(root:&Path,view:&Path)->io::Result<()> {
    // Only outstanding absence clocks can need resetting. Avoid traversing all
    // stored payloads for every snapshot when there are no missing versions.
    let state=journal(root);let entries=match fs::read_dir(state.join("clocks")){Ok(entries)=>entries,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
    let mut changed=false;
    for entry in entries {let entry=entry?;let id=fs::read_to_string(entry.path())?;let retirement=commonty_storage::time_evidence::load(&state,&id)?;
        let record:serde_json::Value=serde_json::from_slice(&retirement.record).map_err(bad)?;
        let Some(version)=record.get("RootVersion") else{continue};
        let name=version.get("name").and_then(|v|v.as_str()).ok_or_else(||bad("invalid root version clock"))?;
        let digest=version.get("digest").and_then(|v|v.as_str()).ok_or_else(||bad("invalid root version digest"))?;
        let covered=DirStore::reading(view)?.retained_versions_for_name(name)?.iter().any(|v|v.digest==digest);
        if covered{match commonty_storage::nofollow::remove_file(entry.path()){Ok(())=>changed=true,Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}
    }
    if changed{fs::File::open(state.join("clocks"))?.sync_all()?;}Ok(())
}

#[derive(Clone,serde::Serialize,serde::Deserialize)]
struct MissingVersion {name:String,digest:String,covered:Option<bool>}
#[derive(serde::Serialize,serde::Deserialize)]
struct SourceAudit {
    generation:Vec<u8>,bindings:Vec<MemoBinding>,directory:Option<(u64,u64)>,cookie:i64,complete:bool,
    missing:Vec<MissingVersion>,
}
#[derive(serde::Serialize,serde::Deserialize)]
struct AuthenticatedAudit {audit:SourceAudit,mac:[u8;32]}
fn checkpoint_view(view:&Path)->String{format!("snapshot-checkpoint:{}",blake3::hash(view.as_os_str().as_encoded_bytes()).to_hex())}
fn register_checkpoint(state:&Path,kind:&str,a:&str,b:&str,views:&[&Path])->io::Result<()> {
    let ledger=format!("checkpoint/{kind}/{a}/{b}");let names=views.iter().map(|view|checkpoint_view(view)).collect::<Vec<_>>();
    commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(state),true)?.replace(&ledger,"",&names)
}
fn remove_view_checkpoints(state:&Path,view:&Path,budget:&mut usize)->io::Result<()> {
    let mut index=commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(state),true)?;
    let mut records=Vec::new();let take=(*budget).min(64);
    index.each_reference(&checkpoint_view(view),&mut |ledger|{records.push(ledger.to_string());Ok(records.len()<take)})?;
    index.begin_batch()?;
    for ledger in records {
        let fields:Vec<_>=ledger.split('/').collect();
        if fields.len()!=4||fields[0]!="checkpoint"||!fields[2..].iter().all(|v|v.len()==64&&v.bytes().all(|b|b.is_ascii_hexdigit())){continue;}
        let directory=match fields[1]{"root"=>"source-audits","pins"=>"pin-audits","coverage"=>"coverage-audits",_=>continue};
        let path=state.join(directory).join(fields[2]).join(fields[3]);
        match commonty_storage::nofollow::remove_file(&path){Ok(())=>fs::File::open(path.parent().unwrap())?.sync_all()?,Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}
        index.remove(&ledger)?;*budget-=1;
    }
    index.commit_batch()?;Ok(())
}
fn audit_mac(root:&Path,audit:&SourceAudit)->io::Result<[u8;32]> {
    let secret=blake3::derive_key("commonty root source ledger progress v1",key(root)?.as_bytes());
    checkpoint_hash(audit,Some(&secret))
}
fn directory_identity(path:&Path)->io::Result<Option<(u64,u64)>> {
    use std::os::unix::fs::MetadataExt;
    match fs::metadata(path){Ok(m) if m.is_dir()=>Ok(Some((m.dev(),m.ino()))),Ok(_)=>Err(bad("source ledger directory replaced by non-directory")),Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e)}
}
/// A cookie is an opaque Linux directory position, never an ordinal or an
/// attacker-provided lexical cursor. Resume only for the same root publication
/// generation, directory inode, immutable views and root-authenticated state.
pub fn prepare_release_resumable(cfg:&BoxConfig,root:&Path,old:&Path,new:&Path,bindings:Vec<MemoBinding>,pace:&mut dyn FnMut(usize))->io::Result<ReleaseCheck>{
    let state=journal(root);let before=generation(&state)?;let directory=state.join("commits");let identity=directory_identity(&directory)?;
    if bindings.len()!=2 || bindings[0].view!=old || bindings[1].view!=new {return Err(bad("source audit immutable-view binding mismatch"));}
    let old_key=blake3::hash(old.as_os_str().as_encoded_bytes()).to_hex().to_string();let new_key=blake3::hash(new.as_os_str().as_encoded_bytes()).to_hex().to_string();
    let slot=format!("source-audits/{old_key}/{new_key}");
    let previous=match read_bounded(state.join(&slot)) {
        Ok(bytes)=>match serde_json::from_slice::<AuthenticatedAudit>(&bytes){Ok(checkpoint) if audit_mac(root,&checkpoint.audit)?==checkpoint.mac=>Some(checkpoint.audit),_=>{eprintln!("discarding unauthenticated root source checkpoint; authoritative audit restarts");None}},
        Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e),
    };
    let mut audit=match previous {
        Some(audit) if audit.generation==before && audit.bindings==bindings && audit.directory==identity=>audit,
        _=>{
            let present:std::collections::BTreeSet<_>=DirStore::reading(new)?.retained_versions()?.into_iter().map(|v|(v.name,v.digest)).collect();
            let mut missing=Vec::new();
            DirStore::reading(old)?.visit_retained_versions(&mut |v|{if !present.contains(&(v.name.clone(),v.digest.clone())){missing.push(MissingVersion{name:v.name,digest:v.digest,covered:None});}Ok(())})?;
            missing.sort_by(|a,b|(&a.name,&a.digest).cmp(&(&b.name,&b.digest)));missing.dedup_by(|a,b|a.name==b.name&&a.digest==b.digest);
            SourceAudit{generation:before.clone(),bindings,directory:identity,cookie:0,complete:missing.is_empty()||identity.is_none(),missing}
        }
    };
    if !audit.complete {
        let file=fs::File::open(&directory)?;let mut entries=rustix::fs::Dir::read_from(&file)?;
        entries.seek(audit.cookie)?;let mut scanned=0usize;let mut bytes=0usize;
        let mut lookup=std::collections::HashMap::new();
        for (index,version) in audit.missing.iter().enumerate(){let digest:[u8;32]=hex::decode(&version.digest).map_err(bad)?.try_into().map_err(|_|bad("invalid missing-version digest"))?;lookup.insert(dependency_member(&version.name,&digest),index);}
        while scanned<8 && bytes<4*1024*1024 {
            let Some(entry)=entries.next() else{audit.complete=true;break};let entry=entry?;
            let name=entry.file_name().to_str().map_err(bad)?;
            if name=="."||name==".."{audit.cookie=entry.offset();continue;}
            if name.len()!=64 || !name.bytes().all(|b|b.is_ascii_hexdigit()){return Err(bad("unexpected root ledger filename"));}
            let path=directory.join(name);let record=load(&path)?;
            let held=!retired(cfg,root,&record.record.name)?;
            let mut read=0usize;
            if (audit.missing.len() as u64).saturating_mul(64)<=record.count().max(64) {
                // few missing versions: a lookup each in this record's pages
                for missing in audit.missing.iter_mut() {
                    let digest:[u8;32]=hex::decode(&missing.digest).map_err(bad)?.try_into().map_err(|_|bad("invalid missing-version digest"))?;
                    if record.covers(&missing.name,&digest,&mut |n|{read+=n;pace(n)})? {missing.covered=Some(missing.covered.unwrap_or(false)||held);}
                }
            } else {
                record.each_member(&mut |n|{read+=n;pace(n)},&mut |member|{
                    if let Some(&index)=lookup.get(&member){let missing=&mut audit.missing[index];missing.covered=Some(missing.covered.unwrap_or(false)||held);}Ok(())
                })?;
            }
            bytes=bytes.saturating_add(read.max(1));
            audit.cookie=entry.offset();scanned+=1;
        }
    }
    if generation(&state)?!=before || directory_identity(&directory)?!=identity{return Err(io::Error::new(io::ErrorKind::WouldBlock,"root source ledger changed during bounded audit"));}
    let complete=audit.complete;let mac=audit_mac(root,&audit)?;
    let checkpoint=AuthenticatedAudit{audit,mac};
    atomic_write(&state,&slot,&checkpoint_json(&checkpoint)?,None)?;
    fs::File::open(state.join("source-audits").join(&old_key))?.sync_all()?;
    register_checkpoint(&state,"root",&old_key,&new_key,&[old,new])?;
    if !complete{return Err(io::Error::new(io::ErrorKind::WouldBlock,"root source ledger audit checkpointed; more bounded slices required"));}
    Ok(ReleaseCheck{generation:before,missing:checkpoint.audit.missing.into_iter().map(|v|((v.name,v.digest),v.covered)).collect()})
}

pub struct ReleaseCheck {generation:Vec<u8>,missing:std::collections::BTreeMap<(String,String),Option<bool>>}
/// Read root-owned source ledgers, not the accelerator, outside the signing
/// lock. A random publication generation is checked before/after scanning and
/// again at final release. No clock/mtime establishes completeness here.
#[cfg(test)]
pub fn prepare_release(cfg:&BoxConfig,root:&Path,old:&Path,new:&Path,pace:&mut dyn FnMut(usize))->io::Result<ReleaseCheck>{
    let state=journal(root);let before=generation(&state)?;
    let present:std::collections::BTreeSet<_>=DirStore::reading(new)?.retained_versions()?.into_iter().map(|v|(v.name,v.digest)).collect();
    let mut missing=std::collections::BTreeMap::new();
    DirStore::reading(old)?.visit_retained_versions(&mut |v|{if !present.contains(&(v.name.clone(),v.digest.clone())){missing.insert((v.name,v.digest),None);}Ok(())})?;
    if !missing.is_empty(){
        match fs::read_dir(state.join("commits")) {
            Ok(entries)=>for entry in entries {
                let entry=entry?;let commitment=load(&entry.path())?;
                let held=!retired(cfg,root,&commitment.record.name)?;
                for ((name,digest),covered) in &mut missing{if covers(&commitment,name,digest,pace)?{*covered=Some(covered.unwrap_or(false)||held);}}
            },Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e),
        }
    }
    if generation(&state)?!=before{return Err(io::Error::new(io::ErrorKind::WouldBlock,"root commitment generation changed during audit"));}
    Ok(ReleaseCheck{generation:before,missing})
}
pub fn release_prepared(cfg:&BoxConfig,root:&Path,check:&ReleaseCheck)->io::Result<bool>{
    if generation(&journal(root))?!=check.generation{return Err(io::Error::new(io::ErrorKind::WouldBlock,"root ledger generation changed before release"));}
    let closed=closed(root)?;
    for ((name,digest),covered) in &check.missing {
        if ended(&closed,name){continue;}
        match covered {Some(true)=>return Ok(false),Some(false)=>(),None=>if elapsed(cfg,root,&version_record(name,digest))?.is_none(){return Ok(false);}}
    }Ok(true)
}
#[cfg(test)]
pub fn release_safe(cfg:&BoxConfig,root:&Path,old:&Path,new:&Path)->io::Result<bool>{
    let check=prepare_release(cfg,root,old,new,&mut |_|{})?;release_prepared(cfg,root,&check)
}

/// Called under the root lock by the periodic custodian even with no client
/// connected. Offline signed-time services leave each obligation pending.
pub fn refresh_retirements(cfg:&BoxConfig)->io::Result<()> {
    for root in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {
        if !root.exists(){continue;}
        let root=fs::canonicalize(root)?;
        let state=journal(&root);
        let names=scheduled_names(&root,&state.join("commits"),"retirements",16,generation(&state)?)?;
        for name in names {
            let held=load(&state.join("commits").join(name))?;
            if retired(cfg,&root,&held.record.name)? {
                if !held.retired(){compact_commitment(&root,&held.record.name)?;}
                continue;
            }
            let commitment=held.record;
            if !rootfs::is_file(&root,&format!(".retained-v1/retired-commits/{}",blake3::hash(commitment.name.as_bytes()).to_hex()))?{
                if let Some((record,successor))=commonty_storage::retention_lifecycle::validated_pending_retirement(&root,&commitment.name)? {
                    let successor=rootfs::read(&root,&successor)?;
                    if commitment.name.starts_with("s/") {
                        let before=commonty_storage::shared_recovery::Envelope::parse(&commitment.envelope).map_err(bad)?;
                        let after=commonty_storage::shared_recovery::Envelope::parse(&successor).map_err(bad)?;
                        if !after.verify_successor(&before) || before.protected && !after.protected {return Err(bad("invalid root shared pending transition"));}
                    } else {
                        let (before,a)=commonty_storage::recovery::Envelope::parse(&commitment.envelope).map_err(bad)?;
                        let (after,b)=commonty_storage::recovery::Envelope::parse(&successor).map_err(bad)?;
                        if a.owner!=b.owner || (a.encode()!=b.encode() && !b.replaces_valid(&a)) || before.sequence>=after.sequence || before.protected && !after.protected {return Err(bad("invalid root pending transition"));}
                    }
                    if let Err(error)=elapsed(cfg,&root,&record){eprintln!("root pending interval remains protected: {error}");}
                }
                continue;
            }
            if let Err(error)=dispatch(cfg,Request{root:root.clone(),operation:Operation::Expiry{name:commitment.name}}) {
                eprintln!("root retirement remains protected: {error}");
            }
        }
    }
    Ok(())
}

#[derive(Clone,serde::Serialize,serde::Deserialize)]
struct NamespaceState {namespace:String,protected:bool,#[serde(default)] established:bool,signer:Option<[u8;32]>,epoch:u64,generation:u64,sequence:u64,#[serde(default)] anchors:Vec<commonty_storage::recovery_certificate::Binding>,#[serde(default)] witnesses:commonty_storage::recovery_certificate::Anchors,#[serde(default)] account:Option<Vec<u8>>,#[serde(default)] keyset:Option<String>,#[serde(default)] last_commit:String}
fn check_namespace(root:&Path,name:&str,bytes:&[u8])->io::Result<()> {
    let state=journal(root);
    let anchors=envelope_anchors(bytes)?;
    let mut shared=None;
    let mut next=if name.starts_with("s/") {
        let envelope=commonty_storage::shared_recovery::Envelope::parse(bytes).map_err(bad)?;
        let next=NamespaceState{namespace:envelope.namespace.clone(),protected:envelope.protected,established:false,signer:Some(envelope.signer),epoch:envelope.epoch,generation:envelope.generation,sequence:envelope.sequence,anchors:anchors.clone(),witnesses:Default::default(),account:None,keyset:Some(envelope.keyset.clone()),last_commit:name.into()};
        shared=Some(envelope);next
    } else {
        let (envelope,account)=commonty_storage::recovery::Envelope::parse(bytes).map_err(bad)?;
        NamespaceState{namespace:format!("o/{}/",hex::encode(account.owner)),protected:envelope.protected,established:false,signer:None,epoch:0,generation:0,sequence:envelope.sequence,anchors:vec![],witnesses:envelope.anchors(),account:Some(account.encode()),keyset:None,last_commit:name.into()}
    };
    let path=format!("namespaces/{}",blake3::hash(next.namespace.as_bytes()).to_hex());
    match read_bounded(state.join(&path)) {
        Ok(bytes)=>{
            let old:NamespaceState=serde_json::from_slice(&bytes).map_err(bad)?;
            if old.namespace!=next.namespace || old.protected && !next.protected || old.anchors.iter().any(|a|!next.anchors.contains(a)) {return Err(bad("root namespace protection cannot downgrade"));}
            // the boxes that witness it change as every box takes it (retention.rs);
            // one held here from before that change is receipted as it was
            if !old.witnesses.set.is_empty() && !next.witnesses.follows(&old.witnesses) {
                if next.witnesses.generation>=old.witnesses.generation || !state.join(committed_path(name)).is_file() {return Err(bad("root namespace protection cannot downgrade"));}
                next.witnesses=old.witnesses;
            }
            if let (Some(held),Some(incoming))=(&old.account,&next.account) {
                let held=commonty_storage::account::Account::decode(held).map_err(bad)?;
                let incoming=commonty_storage::account::Account::decode(incoming).map_err(bad)?;
                if incoming.encode()!=held.encode() && !incoming.replaces_valid(&held) {return Err(bad("root account anchor cannot roll back"));}
            }
            next.protected|=old.protected;next.established=old.established;
            if let Some(envelope)=shared {
                let continuity=old.signer.is_none_or(|signer|envelope.verify_continuity(signer));
                if !continuity || (next.keyset==old.keyset && (next.epoch,next.generation)<(old.epoch,old.generation)) {return Err(bad("root shared signer continuity or epoch rejected"));}
                if next.sequence<=old.sequence && old.last_commit!=name && !state.join(committed_path(name)).is_file(){return Err(bad("root shared sequence rollback"));}
                if next.sequence<old.sequence {return Ok(());}
            }
        },Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>return Err(e),
    }
    let bytes=serde_json::to_vec(&next).map_err(bad)?;
    if read_bounded(state.join(&path)).is_ok_and(|old|old==bytes){return Ok(());}
    atomic_write(&state,&path,&bytes,None)?;
    fs::File::open(state.join("namespaces"))?.sync_all()
}

fn migrate_namespaces(root:&Path,cfg:&BoxConfig)->io::Result<()> {
    let state=journal(root);
    let entries=match fs::read_dir(state.join("commits")){Ok(entries)=>entries,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
    let mut namespaces=std::collections::BTreeMap::<String,NamespaceState>::new();
    for entry in entries {
        let commitment=load(&entry?.path())?.record;
        if commitment.envelope.is_empty(){if retired(cfg,root,&commitment.name)?{continue;}return Err(bad("unexpired root commitment lacks its envelope"));}
        let anchors=envelope_anchors(&commitment.envelope)?;
        let next=if commitment.name.starts_with("s/") {
            let e=commonty_storage::shared_recovery::Envelope::parse(&commitment.envelope).map_err(bad)?;
            NamespaceState{namespace:e.namespace,protected:e.protected,established:false,signer:Some(e.signer),epoch:e.epoch,generation:e.generation,sequence:e.sequence,anchors:anchors.clone(),witnesses:Default::default(),account:None,keyset:Some(e.keyset),last_commit:commitment.name.clone()}
        } else {
            let (e,a)=commonty_storage::recovery::Envelope::parse(&commitment.envelope).map_err(bad)?;
            NamespaceState{namespace:format!("o/{}/",hex::encode(a.owner)),protected:e.protected,established:false,signer:None,epoch:0,generation:0,sequence:e.sequence,anchors:vec![],witnesses:e.anchors(),account:Some(a.encode()),keyset:None,last_commit:commitment.name.clone()}
        };
        namespaces.entry(next.namespace.clone()).and_modify(|old|{
            let protected=old.protected||next.protected;
            let mut anchors=old.anchors.clone();for anchor in &next.anchors {if !anchors.contains(anchor){anchors.push(anchor.clone());}}
            let witnesses=if next.witnesses.generation>old.witnesses.generation{next.witnesses.clone()}else{old.witnesses.clone()};
            if next.sequence>old.sequence{*old=next.clone();}
            old.protected=protected;old.anchors=anchors;old.witnesses=witnesses;
        }).or_insert(next);
    }
    for (_,mut namespace) in namespaces {
        if let Ok(bytes)=rootfs::read(root,&format!(".retained-v1/policies/{}",blake3::hash(namespace.namespace.trim_end_matches('/').as_bytes()).to_hex())) {
            if bytes!=namespace.namespace.trim_end_matches('/').as_bytes(){return Err(bad("corrupt migrated protection policy"));}
            namespace.protected=true;
        }
        let path=format!("namespaces/{}",blake3::hash(namespace.namespace.as_bytes()).to_hex());
        if !state.join(&path).exists(){atomic_write(&state,&path,&serde_json::to_vec(&namespace).map_err(bad)?,None)?;fs::File::open(state.join("namespaces"))?.sync_all()?;}
    }
    Ok(())
}

pub fn publish_usage(cfg:&BoxConfig)->io::Result<()> {
    let mut report=std::collections::BTreeMap::<PathBuf,std::collections::BTreeMap<String,u64>>::new();
    for root in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {
        if !root.exists(){continue;}
        let root=fs::canonicalize(root)?;let state=journal(&root);
        // a root the custodian has not journaled yet holds no custody bytes
        if !state.is_dir(){continue;}
        let mut rows=commonty_storage::retention_rpc::custody_usage(&state)?;
        if let Ok(metadata)=fs::metadata(custody_dir().join(id(&root))){*rows.entry("system".into()).or_default()+=metadata.len();}
        report.insert(root,rows);
    }
    let path=Path::new("/var/lib/commonty-retention-snapshots");
    fs::create_dir_all(path)?;fs::set_permissions(path,fs::Permissions::from_mode(0o755))?;
    let bytes=serde_json::to_vec(&report).map_err(bad)?;
    if read_bounded(path.join("custody-usage.json")).is_ok_and(|old|old==bytes){return Ok(());}
    atomic_write(path,"custody-usage.json",&bytes,None)?;
    fs::set_permissions(path.join("custody-usage.json"),fs::Permissions::from_mode(0o644))?;
    fs::File::open(path)?.sync_all()
}

fn set_latch(root:&Path,namespace:&str)->io::Result<()> {
    let namespace=namespace.trim_end_matches('/');
    if !(namespace.starts_with("o/") || namespace.starts_with("s/")) {return Err(bad("root latch requires explicit namespace"));}
    let namespace=format!("{namespace}/");let state=journal(root);
    let path=format!("namespaces/{}",blake3::hash(namespace.as_bytes()).to_hex());
    let mut value=match read_bounded(state.join(&path)) {
        Ok(bytes)=>serde_json::from_slice::<NamespaceState>(&bytes).map_err(bad)?,
        Err(e) if e.kind()==io::ErrorKind::NotFound=>NamespaceState{namespace:namespace.clone(),protected:true,established:true,signer:None,epoch:0,generation:0,sequence:0,anchors:vec![],witnesses:Default::default(),account:None,keyset:None,last_commit:String::new()},Err(e)=>return Err(e),
    };
    if value.namespace!=namespace{return Err(bad("root latch namespace mismatch"));}value.protected=true;value.established=true;
    atomic_write(&state,&path,&serde_json::to_vec(&value).map_err(bad)?,None)?;fs::File::open(state.join("namespaces"))?.sync_all()
}
fn latch_receipt(root:&Path,namespace:&str,key:&SigningKey)->io::Result<Vec<u8>> {
    let namespace=namespace.trim_end_matches('/');let state=journal(root);
    let value:NamespaceState=serde_json::from_slice(&read_bounded(state.join(format!("namespaces/{}",blake3::hash(format!("{namespace}/").as_bytes()).to_hex())))?).map_err(bad)?;
    if value.namespace!=format!("{namespace}/") || !value.established {return Err(bad("root protection not established"));}
    let proof=commonty_storage::recovery_certificate::ProtectionLatchReceipt::issue(namespace,key).map_err(bad)?;
    let bytes=serde_json::to_vec(&proof).map_err(bad)?;
    let file=blake3::hash(namespace.as_bytes()).to_hex();
    if rootfs::read(root,&format!(".retained-v1/protection-proofs/{file}")).is_ok_and(|old|old==bytes){return Ok(bytes);}
    rootfs::publish(root,".retained-v1/protection-proofs",&file,&bytes,Some(0o755),0o644)?;
    Ok(bytes)
}

fn envelope_anchors(bytes:&[u8])->io::Result<Vec<commonty_storage::recovery_certificate::Binding>> {
    let value:serde_json::Value=serde_json::from_slice(bytes).map_err(bad)?;
    match value.get("bootstrap_anchors") {Some(value)=>serde_json::from_value(value.clone()).map_err(bad),None=>Ok(vec![])}
}

fn complete_inventory(cfg:&BoxConfig,root:&Path,snapshot:&Path,namespace:&str)->io::Result<bool> {
    let namespace=namespace.trim_end_matches('/');
    let prefix=format!("{namespace}/recovery/commits/");
    let entries=match fs::read_dir(journal(root).join("commits")){Ok(entries)=>entries,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(true),Err(e)=>return Err(e)};
    let coverage=commonty_storage::retention::protection_coverage(snapshot,namespace)?;
    for entry in entries {
        let commitment=load(&entry?.path())?.record;
        if commitment.name.starts_with(&prefix) && !retired(cfg,root,&commitment.name)? && !coverage.covers(&commitment.envelope){return Ok(false);}
    }
    Ok(true)
}

/// Immutable view identity and publication generations covered by a private
/// verification checkpoint. Neither the daemon nor a wall clock can forge it.
#[derive(Clone,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
pub struct MemoBinding {pub view:PathBuf,pub dataset_guid:u64,pub snapshot_guid:u64,pub ledger_generation:Vec<u8>,pub capture_generation:Vec<u8>}
pub fn root_generation(root:&Path)->io::Result<Vec<u8>>{generation(&journal(root))}
#[derive(serde::Serialize,serde::Deserialize)]
struct PinCheckpointBody {binding:MemoBinding,names:[u8;32],progress:commonty_storage::retention::PinAuditCheckpoint}
#[derive(serde::Serialize,serde::Deserialize)]
struct PinCheckpoint {body:PinCheckpointBody,mac:[u8;32]}
fn pin_checkpoint_mac(secret:&[u8;32],body:&PinCheckpointBody)->io::Result<[u8;32]>{
    checkpoint_hash(&("commonty immutable source pin audit v1",body),Some(secret))
}
struct RootMemo {state:PathBuf,key:[u8;32],bindings:Vec<MemoBinding>,pending:Vec<(String,String,String)>,verified_bytes:u64}
impl RootMemo {
    fn context(&self,path:&Path,digest:&str)->io::Result<(String,Vec<u8>)>{
        let binding=self.bindings.iter().find(|b|path.starts_with(&b.view)).ok_or_else(||bad("verification path outside held views"))?;
        let relative=path.strip_prefix(&binding.view).map_err(bad)?;
        let name=relative.to_str().ok_or_else(||bad("non-UTF8 verification name"))?;
        let owner=commonty_storage::retention_rpc::namespace(name);
        Ok((owner,serde_json::to_vec(&("commonty immutable snapshot verification v1",binding,name,digest)).map_err(bad)?))
    }
}
impl commonty_storage::retention_lifecycle::SnapshotMemo for RootMemo {
    fn audit_pins(&mut self,root:&Path,names:&std::collections::BTreeSet<String>,pace:&mut dyn FnMut(usize))->io::Result<Option<commonty_storage::retention::PinEvidence>> {
        let binding=self.bindings.iter().find(|b|b.view==root).ok_or_else(||bad("pin audit is outside held immutable view"))?.clone();
        let names_hash=checkpoint_hash(names,None)?;
        let view_key=blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex();
        let slot=format!("pin-audits/{view_key}/{}",hex::encode(names_hash));
        let previous=match read_bounded(self.state.join(&slot)) {
            Ok(bytes)=>match serde_json::from_slice::<PinCheckpoint>(&bytes) {
                Ok(checkpoint) if pin_checkpoint_mac(&self.key,&checkpoint.body)?==checkpoint.mac && checkpoint.body.binding==binding && checkpoint.body.names==names_hash=>Some(checkpoint.body.progress),
                _=>{eprintln!("discarding unauthenticated or stale immutable pin checkpoint; source audit restarts");None},
            },Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e),
        };
        let mut audit=match previous {Some(progress)=>commonty_storage::retention::PinAudit::resume_authenticated(root,names,progress).or_else(|_|commonty_storage::retention::PinAudit::begin(root,names.clone()))?,None=>commonty_storage::retention::PinAudit::begin(root,names.clone())?};
        let complete=audit.advance(root,pace)?;
        let body=PinCheckpointBody{binding,names:names_hash,progress:audit.checkpoint()?};let mac=pin_checkpoint_mac(&self.key,&body)?;
        atomic_write(&self.state,&slot,&checkpoint_json(&PinCheckpoint{body,mac})?,None)?;
        fs::File::open(self.state.join(format!("pin-audits/{view_key}")))?.sync_all()?;
        register_checkpoint(&self.state,"pins",view_key.as_str(),&hex::encode(names_hash),&[root])?;
        if !complete{return Err(io::Error::new(io::ErrorKind::WouldBlock,"immutable pin source audit checkpointed; more bounded slices required"));}
        Ok(Some(audit.finish()?))
    }
    fn get(&mut self,path:&Path)->io::Result<Option<String>>{
        let name=path.to_str().ok_or_else(||bad("non-UTF8 verification path"))?;
        let index=match commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(&self.state),false){Ok(index)=>index,Err(_)=>return Ok(None)};
        // the first memo whose MAC checks, read one ledger at a time
        let mut found=None;let mut failed=None;
        if index.each_reference(name,&mut |row|{
            let fields:Vec<_>=row.split('/').collect();if fields.len()!=3 || fields[0]!="memo" || fields[1].len()!=64{return Ok(true);}
            let message=match self.context(path,fields[1]){Ok((_,message))=>message,Err(e)=>{failed=Some(e);return Ok(false);}};
            let expected=blake3::keyed_hash(&self.key,&message).to_hex().to_string();
            if expected.as_bytes().iter().zip(fields[2].as_bytes()).fold(expected.len()^fields[2].len(),|diff,(a,b)|diff|usize::from(a^b))==0{found=Some(fields[1].to_string());return Ok(false);}
            Ok(true)
        }).is_err(){return Ok(None);}
        if let Some(e)=failed{return Err(e);}
        Ok(found)
    }
    fn remember(&mut self,path:&Path,digest:&str)->io::Result<()>{
        let (owner,message)=self.context(path,digest)?;let mac=blake3::keyed_hash(&self.key,&message).to_hex();
        let ledger=format!("memo/{digest}/{mac}");let name=path.to_str().ok_or_else(||bad("non-UTF8 verification path"))?.to_string();
        self.pending.push((ledger,owner,name));self.verified_bytes=self.verified_bytes.saturating_add(fs::metadata(path)?.len());
        if self.pending.len()>=64 || self.verified_bytes>=128*1024*1024{self.flush()?;}Ok(())
    }
    fn flush(&mut self)->io::Result<()>{
        if self.pending.is_empty(){return Ok(());}
        let mut index=commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(&self.state),true)?;index.begin_batch()?;
        for (ledger,owner,name) in &self.pending{index.replace(ledger,owner,std::slice::from_ref(name))?;}
        index.commit_batch()?;self.pending.clear();self.verified_bytes=0;Ok(())
    }
}
pub fn snapshot_verifier(root:&Path,bindings:Vec<MemoBinding>)->io::Result<commonty_storage::retention_lifecycle::SnapshotVerifier>{
    let key=blake3::derive_key("commonty private immutable snapshot checkpoint key v1",key(root)?.as_bytes());
    Ok(commonty_storage::retention_lifecycle::SnapshotVerifier::with_memo(Box::new(RootMemo{state:journal(root),key,bindings,pending:vec![],verified_bytes:0})).with_closed(closed(root)?))
}

pub fn queue_checkpoint_gc(root:&Path,view:&Path)->io::Result<()> {
    let state=journal(root);let name=format!("verification-gc/{}",blake3::hash(view.as_os_str().as_encoded_bytes()).to_hex());
    atomic_write(&state,&name,&serde_json::to_vec(view).map_err(bad)?,None)?;fs::File::open(state.join("verification-gc"))?.sync_all()
}
pub fn drain_checkpoint_gc(cfg:&BoxConfig)->io::Result<()> {
    let mut budget=2048usize;
    for root in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {
        if budget==0{break;}
        if !root.exists(){continue;}let root=fs::canonicalize(root)?;let state=journal(&root);
        let entries=match fs::read_dir(state.join("verification-gc")){Ok(entries)=>entries,Err(e) if e.kind()==io::ErrorKind::NotFound=>continue,Err(e)=>return Err(e)};
        for entry in entries.take(8){
            if budget==0{break;}let entry=entry?;let view:PathBuf=serde_json::from_slice(&read_bounded(entry.path())?).map_err(bad)?;
            if view.exists(){continue;}
            remove_view_checkpoints(&state,&view,&mut budget)?;
            let prefix=format!("{}/",view.to_str().ok_or_else(||bad("non-UTF8 checkpoint scope"))?.trim_end_matches('/'));
            let mut index=commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(&state),true)?;
            while budget>0 {let count=index.remove_memos(&prefix,budget.min(128))?;budget-=count;
                if count==0{if index.referenced(&checkpoint_view(&view))?{break;}commonty_storage::nofollow::remove_file(entry.path())?;fs::File::open(state.join("verification-gc"))?.sync_all()?;break;}
            }
        }
    }Ok(())
}

/// Accounts whose end this root checked itself: the users log, and its own 90
/// days of signed time (net's closed.rs), never the daemon's word.
fn closed(root:&Path)->io::Result<std::collections::BTreeSet<[u8;32]>> {
    let entries=match fs::read_dir(journal(root).join("closed")){Ok(e)=>e,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Default::default()),Err(e)=>return Err(e)};
    let mut all=std::collections::BTreeSet::new();
    // a write cut short left another name: no account's, and nothing goes by it
    for entry in entries {if let Some(owner)=hex::decode(entry?.file_name().to_string_lossy().as_ref()).ok().and_then(|k|k.try_into().ok()){all.insert(owner);}}
    Ok(all)
}
fn ended(closed:&std::collections::BTreeSet<[u8;32]>,name:&str)->bool {closed.iter().any(|owner|commonty_storage::boxes::belongs(name,owner))}
/// One that ended: written down first, and then what this root holds for it
/// goes. Root lock must be held. Called again after a cut, it finishes.
fn close(root:&Path,owner:&[u8;32])->io::Result<usize> {
    use commonty_storage::{nofollow,reference_index::{path,ReferenceIndex}};
    let state=journal(root);
    atomic_write(&state,&format!("closed/{}",hex::encode(owner)),b"",None)?;
    fs::File::open(state.join("closed"))?.sync_all()?;fs::File::open(&state)?.sync_all()?;
    let space=commonty_storage::boxes::owner_prefix(owner);let mut gone=0;
    let mut commits=Vec::new();
    for name in rootfs::names(&state,"commits")?.unwrap_or_default() {
        let record=load(&state.join("commits").join(name))?.record;
        if record.name.starts_with(&space){commits.push(record.name);}
    }
    // a cut between the two generations leaves the first: nothing is released until the second
    if !commits.is_empty() || state.join("commit-generation").exists() && generation(&state).is_err() {
        bootstrap_root_index(&state)?;
        let mut nonce=[0u8;32];getrandom::getrandom(&mut nonce).map_err(bad)?;write_generation(&state,false,&nonce)?;
        for name in &commits {
            let key=blake3::hash(name.as_bytes()).to_hex().to_string();
            for name in [format!(".retained-v1/expiry-proofs/{key}"),format!(".retained-v1/protection-proofs/{key}")] {rootfs::remove(root,&name)?;}
            match fs::remove_dir_all(pages_of(&state,name)){Err(e) if e.kind()!=io::ErrorKind::NotFound=>return Err(e),_=>()}
            for name in [expiry_path(name),committed_path(name)] {match nofollow::remove_file(state.join(name)){Ok(())=>gone+=1,Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}
            ReferenceIndex::open(&path(&state),true)?.remove(&key)?;
        }
        if state.join("commits").is_dir(){fs::File::open(state.join("commits"))?.sync_all()?;ReferenceIndex::open(&path(&state),true)?.mark_current(&state.join("commits"))?;}
        write_generation(&state,true,&nonce)?;
    }
    let latch=blake3::hash(space.trim_end_matches('/').as_bytes()).to_hex().to_string();
    rootfs::remove(root,&format!(".retained-v1/protection-proofs/{latch}"))?;
    match nofollow::remove_file(state.join(format!("namespaces/{}",blake3::hash(space.as_bytes()).to_hex()))){Ok(())=>gone+=1,Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}
    // and the 90 days counted for what of it was replaced or deleted
    for slot in rootfs::names(&state,"clocks")?.unwrap_or_default() {
        let slot=state.join("clocks").join(slot);let id=String::from_utf8(read_bounded(&slot)?).map_err(bad)?;
        let record:serde_json::Value=serde_json::from_slice(&commonty_storage::time_evidence::load(&state,&id)?.record).map_err(bad)?;
        if commonty_storage::retention_rpc::record_namespace(&record).is_none_or(|n|n!=space.trim_end_matches('/')){continue;}
        nofollow::remove_file(slot)?;gone+=1;
        match fs::remove_dir_all(state.join(format!(".retained-v1/retirements/{id}"))){Err(e) if e.kind()!=io::ErrorKind::NotFound=>return Err(e),_=>()}
    }
    fs::File::open(&state)?.sync_all()?;
    Ok(gone)
}
/// What ended by the log, on every disk, as `time` says its 90 days are over
pub fn close_ended(cfg:&BoxConfig,ended:&[commonty_storage_net::closed::Closed],time:&dyn Fn()->Box<dyn commonty_storage_net::closed::TimeSource>)->io::Result<()> {
    for root in std::iter::once(&cfg.data).chain(cfg.disks.iter()) {
        if !root.exists(){continue;}
        let root=fs::canonicalize(root)?;
        let closures=commonty_storage_net::closed::Closures::load(&journal(&root),cfg.retention_time_policy.clone().unwrap_or_else(commonty_storage::time_evidence::Policy::public_default),time())?;
        closures.pass_with(ended,&mut |owner|{let _lock=lock()?;close(&root,owner)})?;
    }Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::{boxes::PieceStore,shared_recovery::Envelope};
    fn config(root:&Path)->BoxConfig {serde_json::from_value(serde_json::json!({"listen":"127.0.0.1:0","data":root,"key_file":root.join("key"),"name":"test"})).unwrap()}
    fn envelope(key:&SigningKey,protected:bool,sequence:u64)->Envelope {
        Envelope{schema:1,namespace:"s/record/service/thing/".into(),signer:key.verifying_key().to_bytes(),keyset:"test".into(),epoch:1,generation:1,sequence,assignment_epoch:1,protected,payload:vec![],requirements:vec![],bindings:vec![],bootstrap_anchors:vec![],protection_witnesses:vec![],retained_envelopes:vec![],predecessors:vec![],continuity:vec![],signature:vec![],requirement_list:None,loaded:None}
    }
    #[test]
    fn immutable_checkpoint_resumes_and_rejects_tamper_or_changed_binding() {
        use commonty_storage::retention_lifecycle::SnapshotMemo;
        let dir=tempfile::tempdir().unwrap();let view=dir.path().join("view");fs::create_dir(&view).unwrap();
        let path=view.join("piece");fs::write(&path,b"immutable payload").unwrap();
        let digest=blake3::hash(b"immutable payload").to_hex().to_string();
        let binding=MemoBinding{view,dataset_guid:10,snapshot_guid:11,ledger_generation:vec![12],capture_generation:vec![13]};
        let make=|binding:MemoBinding,key:[u8;32]|RootMemo{state:dir.path().join("state"),key,bindings:vec![binding],pending:vec![],verified_bytes:0};
        let mut first=make(binding.clone(),[7;32]);first.remember(&path,&digest).unwrap();
        assert!(make(binding.clone(),[7;32]).get(&path).unwrap().is_none());
        first.flush().unwrap();drop(first);
        assert_eq!(make(binding.clone(),[7;32]).get(&path).unwrap(),Some(digest.clone()));
        assert!(make(binding.clone(),[8;32]).get(&path).unwrap().is_none());
        for field in 0..4 {let mut changed=binding.clone();match field{0=>changed.dataset_guid+=1,1=>changed.snapshot_guid+=1,2=>changed.ledger_generation.push(99),_=>changed.capture_generation.push(99)};assert!(make(changed,[7;32]).get(&path).unwrap().is_none());}
        let mut index=commonty_storage::reference_index::ReferenceIndex::open(&commonty_storage::reference_index::path(&dir.path().join("state")),true).unwrap();
        let mut rows=Vec::new();index.each_reference(path.to_str().unwrap(),&mut |row|{rows.push(row.to_string());Ok(true)}).unwrap();
        for row in rows{index.remove(&row).unwrap();}
        index.replace(&format!("memo/{digest}/{}","00".repeat(32)),"",&[path.to_str().unwrap().into()]).unwrap();
        assert!(make(binding,[7;32]).get(&path).unwrap().is_none());
    }
    #[test]
    fn custody_migration_preserves_identity_removes_private_key_and_rejects_replacement() {
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        let identity=store.authority_key().unwrap();let cfg=config(dir.path());
        prepare(&cfg).unwrap();
        assert_eq!(key(dir.path()).unwrap().verifying_key().to_bytes(),identity);
        assert!(!dir.path().join(".retained-v1/authority-key").exists());
        assert_eq!(DirStore::reading(dir.path()).unwrap().authority_key().unwrap(),identity);
        prepare(&cfg).unwrap();
        fs::write(dir.path().join(".retained-v1/authority-key"),[99;32]).unwrap();
        assert!(prepare(&cfg).is_err());
        assert_eq!(key(dir.path()).unwrap().verifying_key().to_bytes(),identity);
    }
    #[test]
    fn root_namespace_latch_and_signer_are_independent_of_daemon_state() {
        let dir=tempfile::tempdir().unwrap();let first=SigningKey::from_bytes(&[21;32]);let next=SigningKey::from_bytes(&[22;32]);
        let mut original=envelope(&first,true,1);let bytes=original.sign(&first).unwrap();
        let name=commonty_storage::shared_recovery::name(&bytes).unwrap();check_namespace(dir.path(),&name,&bytes).unwrap();
        let mut downgrade=envelope(&first,false,2);let bytes=downgrade.sign(&first).unwrap();assert!(check_namespace(dir.path(),&commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes).is_err());
        let mut forged=envelope(&next,true,2);let bytes=forged.sign(&next).unwrap();assert!(check_namespace(dir.path(),&commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes).is_err());
        let mut rotated=envelope(&next,true,2);rotated.sign_continuity(&first).unwrap();let bytes=rotated.sign(&next).unwrap();check_namespace(dir.path(),&commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes).unwrap();
    }
    // audit-retention-hardware P1: every root request rescanned and rewrote global accounting, even failed ones
    #[test]
    fn only_successful_mutations_publish_accounting_and_publication_never_fails_them() {
        let dir=tempfile::tempdir().unwrap();let cfg=config(dir.path());let calls=std::cell::Cell::new(0);
        let publish=|_:&BoxConfig|{calls.set(calls.get()+1);Err(bad("accounting unavailable"))};
        let ok=|_:&BoxConfig,_:Request|Ok(b"answer".to_vec());let fails=|_:&BoxConfig,_:Request|Err(bad("no proof"));
        let request=|operation|Request{root:dir.path().into(),operation};
        for operation in [Operation::Identity,Operation::Protection{namespace:"o/a".into()}] {assert_eq!(answer(&cfg,request(operation),&ok,&publish).unwrap(),b"answer");}
        assert!(answer(&cfg,request(Operation::Expiry{name:"o/a/recovery/commits/x".into()}),&fails,&publish).is_err());
        assert_eq!(calls.get(),0,"read-only and failed requests publish nothing");
        assert_eq!(answer(&cfg,request(Operation::Receipt{name:"o/a/recovery/commits/x".into(),epoch:1}),&ok,&publish).unwrap(),b"answer");
        assert_eq!(calls.get(),1);
    }
    // audit-retention-hardware P1: the root lock spanned signed-time network waits
    #[test]
    fn time_needed_under_the_root_lock_is_queued_not_collected() {
        let dir=tempfile::tempdir().unwrap();let state=dir.path().join("state");
        let policy=commonty_storage::time_evidence::Policy::public_default();let nonce=[3;32];
        let start=std::time::Instant::now();
        for _ in 0..2 {assert_eq!(cached_time(&state,&policy,&nonce).unwrap_err().kind(),io::ErrorKind::WouldBlock);}
        assert!(start.elapsed()<std::time::Duration::from_secs(2),"no network wait under the lock");
        assert_eq!(fs::read_dir(state.join("time-pending")).unwrap().count(),1);
        assert!(state.join(format!("time-pending/{}",hex::encode(nonce))).is_file());
    }
    #[test]
    fn planted_symlinks_in_the_daemon_tree_never_redirect_root_proofs() {
        use std::os::unix::fs::symlink;
        let dir=tempfile::tempdir().unwrap();let outside=tempfile::tempdir().unwrap();
        DirStore::create_local(dir.path()).unwrap();let cfg=config(dir.path());prepare(&cfg).unwrap();
        let outside_mode=fs::metadata(outside.path()).unwrap().permissions().mode();let victim=outside.path().join("victim");fs::write(&victim,b"secret").unwrap();fs::set_permissions(&victim,fs::Permissions::from_mode(0o600)).unwrap();
        let namespace="o/victim";let state=journal(dir.path());
        let value=NamespaceState{namespace:format!("{namespace}/"),protected:true,established:true,signer:None,epoch:0,generation:0,sequence:0,anchors:vec![],witnesses:Default::default(),account:None,keyset:None,last_commit:String::new()};
        atomic_write(&state,&format!("namespaces/{}",blake3::hash(format!("{namespace}/").as_bytes()).to_hex()),&serde_json::to_vec(&value).unwrap(),None).unwrap();
        let proofs=dir.path().join(".retained-v1/protection-proofs");let file=blake3::hash(namespace.as_bytes()).to_hex().to_string();
        // the proof directory as a symlink out of the store
        symlink(outside.path(),&proofs).unwrap();fs::rename(&victim,outside.path().join(&file)).unwrap();
        assert!(latch_receipt(dir.path(),namespace,&key(dir.path()).unwrap()).is_err());
        assert_eq!(fs::read(outside.path().join(&file)).unwrap(),b"secret");
        assert_eq!(fs::metadata(outside.path().join(&file)).unwrap().permissions().mode()&0o777,0o600);
        assert_eq!(fs::metadata(outside.path()).unwrap().permissions().mode(),outside_mode);
        // the proof file itself as a symlink: replaced, the target untouched
        commonty_storage::nofollow::remove_file(&proofs).unwrap();fs::create_dir(&proofs).unwrap();symlink(outside.path().join(&file),proofs.join(&file)).unwrap();
        let bytes=latch_receipt(dir.path(),namespace,&key(dir.path()).unwrap()).unwrap();
        assert_eq!(fs::read(outside.path().join(&file)).unwrap(),b"secret");
        assert_eq!(fs::metadata(outside.path().join(&file)).unwrap().permissions().mode()&0o777,0o600);
        assert!(!fs::symlink_metadata(proofs.join(&file)).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(proofs.join(&file)).unwrap(),bytes);
        // migration's legacy key removal and public records refuse a symlinked .retained-v1
        let moved=dir.path().join("retained-real");fs::rename(dir.path().join(".retained-v1"),&moved).unwrap();
        symlink(&moved,dir.path().join(".retained-v1")).unwrap();
        fs::write(moved.join("authority-key"),[1;32]).unwrap();
        assert!(prepare(&cfg).is_err());
        assert!(moved.join("authority-key").exists());
    }
    #[test]
    fn root_rejects_signed_protected_preparation_that_drops_original_anchor() {
        let root=tempfile::tempdir().unwrap();let signer=SigningKey::from_bytes(&[25;32]);
        let mut old=envelope(&signer,false,1);
        old.bootstrap_anchors=vec![commonty_storage::recovery_certificate::Binding{authority:[26;32],place:1,home:1,region:1}];
        let bytes=old.sign(&signer).unwrap();
        check_namespace(root.path(),&commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes).unwrap();
        let mut dropped=envelope(&signer,true,2);let bytes=dropped.sign(&signer).unwrap();
        assert!(check_namespace(root.path(),&commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes).is_err());
        dropped.bootstrap_anchors=old.bootstrap_anchors;
        let bytes=dropped.sign(&signer).unwrap();check_namespace(root.path(),&commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes).unwrap();
    }
    // A witness lost for good is replaced (recovery_certificate.rs, Anchors):
    // the root takes what every box takes, and still no set that skips the old
    #[test]
    fn root_follows_the_boxes_that_witness_an_account_and_refuses_a_set_that_skips_them() {
        use commonty_storage::recovery_certificate::{Anchors,Binding};
        let root=tempfile::tempdir().unwrap();let dev=tempfile::tempdir().unwrap();
        let (client,_)=commonty_storage::Client::init(&dev.path().join("laptop"),"laptop").unwrap();
        let on=|n:&[u8]|->Vec<Binding>{n.iter().map(|n|Binding{authority:[*n;32],place:*n as u64,home:1,region:1}).collect()};
        let take=|anchors:&Anchors,sequence:u64|{
            let bytes=commonty_storage::recovery::Envelope::create_retaining_chunked(&client.cat,client.ring(),client.account(),client.device_key().as_ref(),false,vec![],vec![],sequence,vec![],&std::collections::BTreeMap::new(),anchors,&[],vec![],&mut |_,_|Ok(())).unwrap();
            let name=commonty_storage::recovery::name(&bytes);
            (name.clone(),bytes.clone(),check_namespace(root.path(),&name,&bytes).is_ok())
        };
        let first=Anchors::first(&on(&[1,2,3]));let second=first.next(on(&[1,2,4]));
        let (name,bytes,taken)=take(&first,1);assert!(taken);
        assert!(!take(&Anchors::first(&on(&[1,2,4])),2).2,"a witness dropped without a word");
        assert!(!take(&Anchors::default(),2).2,"all of them dropped");
        assert!(take(&second,2).2,"replaced in order");
        assert!(!take(&first,3).2,"back to the old set");
        // a commit the root holds from before the change is receipted again,
        // and takes nothing back
        assert!(check_namespace(root.path(),&name,&bytes).is_err());
        atomic_write(&journal(root.path()),&committed_path(&name),b"held",None).unwrap();
        check_namespace(root.path(),&name,&bytes).unwrap();
        assert!(!take(&first,4).2,"and the newer set still stands");
    }
    // A closed account's snapshots and the root's own records of it go, by the
    // log and the signed time this root checked; nobody else's do
    #[test]
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    fn a_closed_account_holds_no_snapshot_back_once_its_end_and_ninety_days_are_seen() {
        use commonty_storage::time_evidence::{fake,Evidence,Policy};
        use commonty_storage_net::closed::{Closed,TimeSource,CLOSE_SECONDS};
        struct Clock(u64);
        impl TimeSource for Clock {fn evidence(&self,_:&Policy,nonce:&[u8;32])->io::Result<Evidence>{Ok(fake::evidence(61,nonce,self.0))}}
        let root=tempfile::tempdir().unwrap();let old=tempfile::tempdir().unwrap();let new=tempfile::tempdir().unwrap();
        let mut cfg=config(root.path());cfg.retention_time_policy=Some(fake::policy(61));
        DirStore::create_local(root.path()).unwrap();prepare(&cfg).unwrap();
        let old_store=DirStore::create_local(old.path()).unwrap();DirStore::create_local(new.path()).unwrap();
        let (gone,stays)=([7u8;32],[8u8;32]);
        let held=|owner:&[u8;32]|{
            let space=commonty_storage::boxes::owner_prefix(owner);let piece=format!("{space}pieces/ab/x");
            old_store.put(&piece,&[owner[0];100]).unwrap();
            let commit=format!("{space}recovery/commits/{}",hex::encode([owner[0];32]));
            save_commitment(root.path(),Commitment{name:commit.clone(),digest:[owner[0];32],dependencies:vec![(piece,*blake3::hash(&[owner[0];100]).as_bytes())],retired_membership:None,envelope:b"sealed".to_vec()}).unwrap();
            set_latch(root.path(),&space).unwrap();commit
        };
        let views=||[old.path(),new.path()].into_iter().zip(1..).map(|(view,guid)|MemoBinding{view:view.into(),dataset_guid:1,snapshot_guid:guid,ledger_generation:vec![],capture_generation:vec![]}).collect();
        let commit=held(&gone);
        let safe=||release_safe(&cfg,root.path(),old.path(),new.path()).unwrap();
        let pass=|expired:bool,at:u64|close_ended(&cfg,&[Closed{storage:gone,index:4,expired}],&||Box::new(Clock(at))).unwrap();
        assert!(!safe());
        pass(false,1_000_000);
        pass(false,2_000_000+CLOSE_SECONDS);assert!(!safe(),"closed, and may still be restored");
        pass(true,1_000_000+CLOSE_SECONDS);assert!(!safe(),"ended, and ninety days not over");
        pass(true,1_000_002+CLOSE_SECONDS);assert!(safe());
        assert!(commonty_storage::retention_lifecycle::snapshot_release_safe_paced(old.path(),new.path(),&[fake::policy(61)],&mut snapshot_verifier(root.path(),views()).unwrap(),&mut |_|{}).unwrap());
        // nothing of it left here, and nothing taken for it again
        let state=journal(root.path());
        for dir in ["commits","commit-pages","namespaces","clocks"] {assert_eq!(fs::read_dir(state.join(dir)).map_or(0,Iterator::count),0,"{dir}");}
        let asked=dispatch(&cfg,Request{root:root.path().into(),operation:Operation::Receipt{name:commit,epoch:1}}).unwrap_err();
        assert!(asked.to_string().contains("closed"),"{asked}");
        // another account's stay, and so does the snapshot that alone has them
        held(&stays);
        pass(true,9_000_000+CLOSE_SECONDS);assert!(!safe());
        assert!(!commonty_storage::retention_lifecycle::snapshot_release_safe_paced(old.path(),new.path(),&[fake::policy(61)],&mut snapshot_verifier(root.path(),views()).unwrap(),&mut |_|{}).unwrap());
    }
    #[test]
    fn root_latch_receipt_survives_daemon_policy_loss_and_is_namespace_bound() {
        let root=tempfile::tempdir().unwrap();DirStore::create_local(root.path()).unwrap();prepare(&config(root.path())).unwrap();
        let namespace="s/record/service/thing/";set_latch(root.path(),namespace).unwrap();
        let bytes=latch_receipt(root.path(),namespace,&key(root.path()).unwrap()).unwrap();
        let proof:commonty_storage::recovery_certificate::ProtectionLatchReceipt=serde_json::from_slice(&bytes).unwrap();
        proof.verify(namespace).unwrap();assert!(proof.verify("s/other/service/thing").is_err());
        assert!(!root.path().join(".retained-v1/policies").exists());
        let readonly=DirStore::reading(root.path()).unwrap();assert_eq!(readonly.protection_receipt(namespace).unwrap(),bytes);
        let signer=SigningKey::from_bytes(&[24;32]);let mut false_commit=envelope(&signer,false,1);let bytes=false_commit.sign(&signer).unwrap();
        assert!(check_namespace(root.path(),&commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes).is_err());
    }
    #[test]
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    fn deleting_daemon_pins_never_releases_a_root_admitted_latest_commit() {
        let root=tempfile::tempdir().unwrap();let old=tempfile::tempdir().unwrap();let new=tempfile::tempdir().unwrap();
        let old_store=DirStore::create_local(old.path()).unwrap();DirStore::create_local(new.path()).unwrap();
        let name="s/record/service/thing/pieces/opaque";let payload=b"unrecoverable without this root-held copy";
        old_store.put(name,payload).unwrap();
        let signer=SigningKey::from_bytes(&[23;32]);let mut e=envelope(&signer,true,1);let envelope=e.sign(&signer).unwrap();
        let commitment=commonty_storage::shared_recovery::name(&envelope).unwrap();
        save_commitment(root.path(),Commitment{name:commitment,digest:*blake3::hash(&envelope).as_bytes(),dependencies:vec![(name.into(),*blake3::hash(payload).as_bytes())],retired_membership:None,envelope}).unwrap();
        assert!(!release_safe(&config(root.path()),root.path(),old.path(),new.path()).unwrap());
    }
    #[test]
    fn hidden_root_inventory_blocks_upgrade_until_exact_old_ciphertext_is_covered() {
        use commonty_storage::{recovery_certificate::{Binding,Receipt},shared_recovery::{Certificate,Placement,RequiredGroup}};
        let root=tempfile::tempdir().unwrap();let view=tempfile::tempdir().unwrap();
        DirStore::create_local(root.path()).unwrap();prepare(&config(root.path())).unwrap();
        DirStore::create_local(view.path()).unwrap();let signer=SigningKey::from_bytes(&[61;32]);
        let authorities:Vec<_>=(62..65).map(|n|SigningKey::from_bytes(&[n;32])).collect();
        let bindings:Vec<_>=authorities.iter().enumerate().map(|(i,k)|Binding{authority:k.verifying_key().to_bytes(),place:i as u64+1,home:i as u64+1,region:i as u64+1}).collect();
        let group=RequiredGroup{k:2,m:1,pieces:(0..3).map(|i|(format!("pieces/old-{i}"),[i as u8;32])).collect()};
        let mut old=envelope(&signer,false,1);old.requirements=vec![group.clone()];old.bootstrap_anchors=vec![bindings[0].clone()];
        let old_bytes=old.sign(&signer).unwrap();let old_name=commonty_storage::shared_recovery::name(&old_bytes).unwrap();
        save_commitment(root.path(),Commitment{name:old_name.clone(),digest:*blake3::hash(&old_bytes).as_bytes(),dependencies:vec![],retired_membership:None,envelope:old_bytes.clone()}).unwrap();
        let mut candidate=envelope(&signer,true,2);candidate.requirements=vec![group];candidate.bindings=bindings.clone();candidate.bootstrap_anchors=old.bootstrap_anchors.clone();candidate.predecessors=vec![old_name];
        let write_stage=|candidate:&mut Envelope| {
            let bytes=candidate.sign(&signer).unwrap();let name=commonty_storage::shared_recovery::name(&bytes).unwrap();atomic_write(view.path(),&name,&bytes,None).unwrap();
            let receipts=authorities.iter().enumerate().map(|(i,k)|Receipt::issue(candidate.owner(),*blake3::hash(&bytes).as_bytes(),1,vec![candidate.requirements[0].pieces[i].clone()],k).unwrap()).collect();
            let mut certificate=Certificate{schema:1,namespace:candidate.namespace.clone(),commit:*blake3::hash(&bytes).as_bytes(),signer:signer.verifying_key().to_bytes(),protected:true,upgrade:true,protection_witnesses:vec![],assignment_epoch:1,requirements:candidate.requirements.clone(),bindings:bindings.clone(),placements:authorities.iter().enumerate().map(|(i,k)|Placement{group:0,piece:i,authority:k.verifying_key().to_bytes()}).collect(),receipts,signature:vec![],requirement_list:None,placement_list:None,loaded:None};
            let encoded=certificate.sign(&signer).unwrap();certificate.verify_placement_for_envelope(&bytes).unwrap();assert!(certificate.verify_for_envelope(&bytes).is_err());
            atomic_write(view.path(),&format!(".retained-v1/certificates/{}",blake3::hash(&encoded).to_hex()),&encoded,None).unwrap();bytes
        };
        let staged=write_stage(&mut candidate);check_namespace(root.path(),&commonty_storage::shared_recovery::name(&staged).unwrap(),&staged).unwrap();
        assert!(latch_receipt(root.path(),&candidate.namespace,&key(root.path()).unwrap()).is_err(),"protected intent is not established coverage");
        assert!(!complete_inventory(&config(root.path()),root.path(),view.path(),&candidate.namespace).unwrap(),"daemon inventory is empty but root still remembers hidden old bytes");
        candidate.sequence=3;candidate.retained_envelopes=vec![old_bytes];write_stage(&mut candidate);
        assert!(complete_inventory(&config(root.path()),root.path(),view.path(),&candidate.namespace).unwrap());
        set_latch(root.path(),&candidate.namespace).unwrap();assert!(latch_receipt(root.path(),&candidate.namespace,&key(root.path()).unwrap()).is_ok());
    }
    #[test]
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    fn renewed_snapshot_coverage_invalidates_prior_root_version_clock() {
        let root=tempfile::tempdir().unwrap();let view=tempfile::tempdir().unwrap();let store=DirStore::create_local(view.path()).unwrap();
        store.put("o/user/pieces/data",b"reintroduced").unwrap();let version=store.retained_versions().unwrap().pop().unwrap();
        let path=format!("clocks/{}",blake3::hash(&version_record(&version.name,&version.digest)).to_hex());
        let retirement=commonty_storage::time_evidence::begin(&journal(root.path()),&version_record(&version.name,&version.digest),&commonty_storage::time_evidence::Policy::public_default()).unwrap();
        atomic_write(&journal(root.path()),&path,retirement.id.as_bytes(),None).unwrap();
        observe_coverage(root.path(),view.path()).unwrap();
        assert!(!journal(root.path()).join(path).exists());
    }
    #[test]
    fn immutable_pin_audit_checkpoint_is_root_authenticated_and_resumes_after_restart() {
        use commonty_storage::retention_lifecycle::SnapshotMemo;
        let root=tempfile::tempdir().unwrap();let view=tempfile::tempdir().unwrap();DirStore::create_local(root.path()).unwrap();DirStore::create_local(view.path()).unwrap();prepare(&config(root.path())).unwrap();
        let pins=view.path().join(".retained-v1/pins");fs::create_dir_all(&pins).unwrap();
        for i in 0..17u8{let row=commonty_storage::retention::Pins{name:"target".into(),digest:hex::encode([i;32]),dependencies:vec![]};fs::write(pins.join(i.to_string()),serde_json::to_vec(&row).unwrap()).unwrap();}
        let binding=MemoBinding{view:view.path().into(),dataset_guid:19,snapshot_guid:20,ledger_generation:root_generation(root.path()).unwrap(),capture_generation:vec![]};
        let fresh=||RootMemo{state:journal(root.path()),key:[42;32],bindings:vec![binding.clone()],pending:vec![],verified_bytes:0};
        let names=std::collections::BTreeSet::from(["target".into()]);
        for _ in 0..2{assert_eq!(fresh().audit_pins(view.path(),&names,&mut |_|{}).err().unwrap().kind(),io::ErrorKind::WouldBlock);}
        let evidence=fresh().audit_pins(view.path(),&names,&mut |_|{}).unwrap().unwrap();for i in 0..17{assert!(evidence.pinned(view.path(),"target",&[i;32]).unwrap());}
        let mut bytes=0;fresh().audit_pins(view.path(),&names,&mut |n|bytes+=n).unwrap();assert_eq!(bytes,0,"complete checkpoint avoids another source-ledger pass");
        let directory=journal(root.path()).join("pin-audits").join(blake3::hash(view.path().as_os_str().as_encoded_bytes()).to_hex().as_str());
        let path=fs::read_dir(directory).unwrap().next().unwrap().unwrap().path();let mut checkpoint:PinCheckpoint=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();checkpoint.mac[0]^=1;fs::write(path,serde_json::to_vec(&checkpoint).unwrap()).unwrap();
        assert_eq!(fresh().audit_pins(view.path(),&names,&mut |_|{}).err().unwrap().kind(),io::ErrorKind::WouldBlock,"tampering restarts independent source work rather than supplying negative evidence");
    }
    #[test]
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    fn snapshot_clock_reset_resumes_bounded_pages_before_release() {
        let root=tempfile::tempdir().unwrap();let view=tempfile::tempdir().unwrap();DirStore::create_local(root.path()).unwrap();let store=DirStore::create_local(view.path()).unwrap();prepare(&config(root.path())).unwrap();
        let state=journal(root.path());let mut absent=std::collections::BTreeSet::new();
        for n in 0..70 {let name=format!("o/member/pieces/{n}");let digest=blake3::hash(b"version").to_hex().to_string();let record=version_record(&name,&digest);
            let retirement=commonty_storage::time_evidence::begin(&state,&record,&commonty_storage::time_evidence::Policy::public_default()).unwrap();let slot=blake3::hash(&record).to_hex().to_string();atomic_write(&state,&format!("clocks/{slot}"),retirement.id.as_bytes(),None).unwrap();
            if n%2==0{store.put(&name,b"version").unwrap();}else{absent.insert(slot);}
        }
        let binding=MemoBinding{view:view.path().into(),dataset_guid:31,snapshot_guid:32,ledger_generation:root_generation(root.path()).unwrap(),capture_generation:vec![]};
        assert!(!observe_coverage_resumable(root.path(),binding.clone()).unwrap());assert!(!observe_coverage_resumable(root.path(),binding.clone()).unwrap());assert!(observe_coverage_resumable(root.path(),binding).unwrap());
        let remaining:std::collections::BTreeSet<_>=fs::read_dir(state.join("clocks")).unwrap().map(|entry|entry.unwrap().file_name().to_string_lossy().into_owned()).collect();assert_eq!(remaining,absent,"only newly covered versions reset their independent interval");
    }
    fn audit_bindings(root:&Path,old:&Path,new:&Path)->Vec<MemoBinding>{
        vec![MemoBinding{view:old.into(),dataset_guid:7,snapshot_guid:11,ledger_generation:root_generation(root).unwrap(),capture_generation:vec![1]},MemoBinding{view:new.into(),dataset_guid:7,snapshot_guid:12,ledger_generation:root_generation(root).unwrap(),capture_generation:vec![2]}]
    }
    #[test]
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    fn root_source_audit_resumes_authenticated_directory_cookie_after_restart() {
        let root=tempfile::tempdir().unwrap();let old=tempfile::tempdir().unwrap();let new=tempfile::tempdir().unwrap();
        DirStore::create_local(root.path()).unwrap();let old_store=DirStore::create_local(old.path()).unwrap();DirStore::create_local(new.path()).unwrap();let cfg=config(root.path());prepare(&cfg).unwrap();
        let name="o/member/pieces/value";let digest=*blake3::hash(b"retained").as_bytes();old_store.put(name,b"retained").unwrap();
        for n in 0..20{save_commitment(root.path(),Commitment{name:format!("o/member/recovery/commits/{n:064x}"),digest:[n as u8;32],dependencies:vec![(name.into(),digest)],retired_membership:None,envelope:vec![]}).unwrap();}
        let bindings=audit_bindings(root.path(),old.path(),new.path());
        for _ in 0..2 {let error=prepare_release_resumable(&cfg,root.path(),old.path(),new.path(),bindings.clone(),&mut |_|{}).err().unwrap();assert_eq!(error.kind(),io::ErrorKind::WouldBlock);}
        let completed=prepare_release_resumable(&cfg,root.path(),old.path(),new.path(),bindings.clone(),&mut |_|{}).unwrap();
        assert!(!release_prepared(&cfg,root.path(),&completed).unwrap(),"live source obligations remain held");
        let mut bytes_read=0;let cached=prepare_release_resumable(&cfg,root.path(),old.path(),new.path(),bindings,&mut |bytes|bytes_read+=bytes).unwrap();
        assert_eq!(bytes_read,0,"authenticated completed source audit survives invocation restart");assert!(!release_prepared(&cfg,root.path(),&cached).unwrap());
    }
    #[test]
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    fn root_source_audit_rejects_tampering_and_invalidates_changed_publication() {
        let root=tempfile::tempdir().unwrap();let old=tempfile::tempdir().unwrap();let new=tempfile::tempdir().unwrap();
        DirStore::create_local(root.path()).unwrap();let old_store=DirStore::create_local(old.path()).unwrap();DirStore::create_local(new.path()).unwrap();let cfg=config(root.path());prepare(&cfg).unwrap();old_store.put("o/member/pieces/value",b"held").unwrap();
        for n in 0..10 {save_commitment(root.path(),Commitment{name:format!("o/member/recovery/commits/{n:064x}"),digest:[n as u8;32],dependencies:vec![],retired_membership:None,envelope:vec![]}).unwrap();}
        let bindings=audit_bindings(root.path(),old.path(),new.path());
        assert_eq!(prepare_release_resumable(&cfg,root.path(),old.path(),new.path(),bindings.clone(),&mut |_|{}).err().unwrap().kind(),io::ErrorKind::WouldBlock);
        let directory=fs::read_dir(journal(root.path()).join("source-audits")).unwrap().next().unwrap().unwrap().path();
        let checkpoint=fs::read_dir(directory).unwrap().next().unwrap().unwrap().path();
        let previous:AuthenticatedAudit=serde_json::from_slice(&fs::read(&checkpoint).unwrap()).unwrap();
        save_commitment(root.path(),Commitment{name:format!("o/member/recovery/commits/{:064x}",99),digest:[99;32],dependencies:vec![],retired_membership:None,envelope:vec![]}).unwrap();
        assert_eq!(prepare_release_resumable(&cfg,root.path(),old.path(),new.path(),bindings.clone(),&mut |_|{}).err().unwrap().kind(),io::ErrorKind::WouldBlock);
        let mut updated:AuthenticatedAudit=serde_json::from_slice(&fs::read(&checkpoint).unwrap()).unwrap();assert_ne!(updated.audit.generation,previous.audit.generation);
        updated.audit.complete=true;fs::write(&checkpoint,serde_json::to_vec(&updated).unwrap()).unwrap();
        assert_eq!(prepare_release_resumable(&cfg,root.path(),old.path(),new.path(),bindings,&mut |_|{}).err().unwrap().kind(),io::ErrorKind::WouldBlock,"tampered completion cannot bypass the fresh source scan");
    }
    // regression: a chunked receipt (pins past the inline limit) carries no
    // inline pins, and the root's copy of the commitment was saved with none
    #[test]
    fn a_chunked_receipt_records_every_dependency_from_the_snapshot_ledger() {
        use commonty_storage::{pin_ledger,recovery_certificate::Receipt};
        let root=tempfile::tempdir().unwrap();let snapshot=tempfile::tempdir().unwrap();
        let prefix=format!("o/{}/","ab".repeat(32));let name=format!("{prefix}recovery/commits/{:064x}",5);
        let deps:Vec<Dep>=(0..12_000u32).map(|i|Dep(format!("{prefix}pieces/{i:08x}"),*blake3::hash(&i.to_le_bytes()).as_bytes())).collect();
        let commit=[5u8;32];
        let ledger=pin_ledger::stage(snapshot.path(),&name,&hex::encode(commit),deps.iter().cloned().map(Ok),None,None).unwrap();
        atomic_write(snapshot.path(),&pin_ledger::manifest_path(&name),&pin_ledger::encode(&ledger).unwrap(),None).unwrap();
        let relative:Vec<(String,[u8;32])>=deps.iter().map(|d|(d.0.strip_prefix(&prefix).unwrap().to_string(),d.1)).collect();
        let receipt=Receipt::issue([1;32],commit,1,relative,&SigningKey::from_bytes(&[3;32])).unwrap();
        assert!(receipt.dependencies.is_empty() && receipt.dependency_list.is_some(),"the receipt carries its pins as chunks");
        remember_receipt(root.path(),snapshot.path(),&name,&serde_json::to_vec(&receipt).unwrap(),vec![]).unwrap();
        let held=load_name(&journal(root.path()),&name).unwrap().unwrap();
        assert_eq!(held.record.dependencies.count,12_000);
        for d in deps.iter().step_by(997){assert!(held.covers(&d.0,&d.1,&mut |_|{}).unwrap());}
    }
    // the snapshot's ledger is the daemon's: a forged one is refused before use
    #[test]
    fn a_forged_snapshot_ledger_is_refused_before_any_dependency_is_used() {
        use commonty_storage::{pin_ledger,recovery_certificate::Receipt};
        let prefix=format!("o/{}/","ab".repeat(32));let name=format!("{prefix}recovery/commits/{:064x}",6);let commit=[6u8;32];
        let honest:Vec<Dep>=(0..10u32).map(|i|Dep(format!("{prefix}pieces/{i:02}"),[i as u8;32])).collect();
        let receipt=Receipt::issue([1;32],commit,1,honest.iter().map(|d|(d.0.strip_prefix(&prefix).unwrap().to_string(),d.1)).collect(),&SigningKey::from_bytes(&[3;32])).unwrap();
        let write=|ledger_name:&str,digest:[u8;32],deps:Vec<Dep>|{
            let snapshot=tempfile::tempdir().unwrap();let mut deps=deps;deps.sort();
            let ledger=pin_ledger::stage(snapshot.path(),ledger_name,&hex::encode(digest),deps.into_iter().map(Ok),None,None).unwrap();
            atomic_write(snapshot.path(),&pin_ledger::manifest_path(&name),&pin_ledger::encode(&ledger).unwrap(),None).unwrap();snapshot
        };
        let ok=write(&name,commit,honest.clone());receipted_ledger(ok.path(),&name,&receipt).unwrap();
        let other=format!("{prefix}recovery/commits/{:064x}",7);
        let mut outside=honest.clone();outside.push(Dep("o/someone-else/pieces/x".into(),[9;32]));
        let mut dotted=honest.clone();dotted.push(Dep(format!("{prefix}pieces/../../etc"),[9;32]));
        let mut extra=honest.clone();extra.push(Dep(format!("{prefix}pieces/zz"),[9;32]));
        for (why,snapshot) in [("wrong name",write(&other,commit,honest.clone())),("wrong digest",write(&name,[8;32],honest.clone())),("outside the prefix",write(&name,commit,outside)),("dot-dot",write(&name,commit,dotted)),("not what was signed",write(&name,commit,extra)),("short",write(&name,commit,honest[..9].to_vec()))] {
            assert!(receipted_ledger(snapshot.path(),&name,&receipt).is_err(),"{why} accepted");
            let root=tempfile::tempdir().unwrap();
            assert!(remember_receipt(root.path(),snapshot.path(),&name,&serde_json::to_vec(&receipt).unwrap(),vec![]).is_err(),"{why} remembered");
            assert!(load_name(&journal(root.path()),&name).unwrap().is_none(),"{why} left a record");
        }
    }
    #[test]
    fn format_one_root_commitments_migrate_once_and_keep_every_obligation() {
        let root=tempfile::tempdir().unwrap();let state=journal(root.path());fs::create_dir_all(state.join("commits")).unwrap();
        let deps=vec![("o/member/pieces/a".to_string(),[1;32]),("o/member/pieces/b".to_string(),[2;32])];
        let live=format!("o/member/recovery/commits/{:064x}",7);let gone=format!("o/member/recovery/commits/{:064x}",8);
        fs::write(state.join(committed_path(&live)),serde_json::to_vec(&Commitment{name:live.clone(),digest:[7;32],dependencies:deps.clone(),retired_membership:None,envelope:vec![9;64]}).unwrap()).unwrap();
        fs::write(state.join(committed_path(&gone)),serde_json::to_vec(&Commitment{name:gone.clone(),digest:[8;32],dependencies:vec![],retired_membership:Some(compact_membership(&deps)),envelope:vec![]}).unwrap()).unwrap();
        assert_eq!(migrate_commitments(root.path()).unwrap(),2);
        assert_eq!(migrate_commitments(root.path()).unwrap(),0,"a finished migration is a no-op");
        let held=load_name(&state,&live).unwrap().unwrap();assert_eq!(held.record.envelope,vec![9;64]);assert!(!held.retired());
        let retired=load_name(&state,&gone).unwrap().unwrap();assert!(retired.retired());
        for (name,digest) in &deps {assert!(held.covers(name,digest,&mut |_|{}).unwrap());assert!(retired.covers(name,digest,&mut |_|{}).unwrap());assert!(!retired.covers(name,&[6;32],&mut |_|{}).unwrap());}
    }
    #[test]
    fn retired_dependency_compaction_preserves_exact_membership_and_rejects_loss() {
        let root=tempfile::tempdir().unwrap();DirStore::create_local(root.path()).unwrap();prepare(&config(root.path())).unwrap();
        let deps=vec![("o/member/pieces/a".into(),[1;32]),("o/member/pieces/b".into(),[2;32])];let name=format!("o/member/recovery/commits/{:064x}",1);
        save_commitment(root.path(),Commitment{name:name.clone(),digest:[3;32],dependencies:deps.clone(),retired_membership:None,envelope:vec![4;1024]}).unwrap();
        let mut compact=Commitment{name:name.clone(),digest:[3;32],dependencies:vec![],retired_membership:Some(vec![]),envelope:vec![]};
        assert!(save_commitment(root.path(),compact).is_err(),"compaction may not omit any obligation");
        compact=Commitment{name:name.clone(),digest:[3;32],dependencies:vec![],retired_membership:Some(compact_membership(&deps)),envelope:vec![]};save_commitment(root.path(),compact).unwrap();
        let record=load_name(&journal(root.path()),&name).unwrap().unwrap();
        assert!(record.record.dependencies.count==0&&record.record.envelope.is_empty()&&record.retired());
        for (name,digest) in deps {assert!(covers(&record,&name,&hex::encode(digest),&mut |_|{}).unwrap());assert!(!covers(&record,&name,&hex::encode([8;32]),&mut |_|{}).unwrap());}
        assert!(covers(&record,&name,&hex::encode([3;32]),&mut |_|{}).unwrap(),"commit identity survives compaction");
    }
    #[test]
    fn root_scheduling_cookies_visit_bounded_pages_and_cycle_without_full_scan() {
        let root=tempfile::tempdir().unwrap();DirStore::create_local(root.path()).unwrap();prepare(&config(root.path())).unwrap();
        let directory=journal(root.path()).join("test-schedule");fs::create_dir(&directory).unwrap();for n in 0..20{fs::write(directory.join(format!("{n:064x}")),b"task").unwrap();}
        let mut seen=std::collections::BTreeSet::new();for _ in 0..7{let page=scheduled_names(root.path(),&directory,"test",3,vec![]).unwrap();assert!(page.len()<=3);for name in page{assert!(seen.insert(name));}}
        assert_eq!(seen.len(),20);assert_eq!(scheduled_names(root.path(),&directory,"test",3,vec![]).unwrap().len(),3);
    }

}

#[cfg(test)]
mod time_tests {
    use super::*;
    use commonty_storage::time_evidence as time;
    use ed25519_dalek::Signer;
    use sha2::{Digest,Sha512};
    fn encode(fields:Vec<([u8;4],Vec<u8>)>)->Vec<u8> {
        let fields:std::collections::BTreeMap<_,_>=fields.into_iter().map(|(k,v)|(u32::from_le_bytes(k),v)).collect();
        let mut out=(fields.len() as u32).to_le_bytes().to_vec();let mut offset=0u32;
        for (i,v) in fields.values().enumerate(){if i>0{out.extend(offset.to_le_bytes());}offset+=v.len() as u32;}
        for key in fields.keys(){out.extend(key.to_le_bytes());}for v in fields.values(){out.extend(v);}out
    }
    fn signed(key:&SigningKey,domain:&[u8],bytes:&[u8])->Vec<u8>{let mut message=domain.to_vec();message.extend(bytes);key.sign(&message).to_bytes().to_vec()}
    fn evidence(policy:&time::Policy,nonce:&[u8;32],mid:u64)->time::Evidence {
        let replies=policy.authorities.iter().enumerate().map(|(i,a)|{
            let root=SigningKey::from_bytes(&[i as u8+1;32]);let online=SigningKey::from_bytes(&[i as u8+21;32]);
            let delegation=encode(vec![(*b"PUBK",online.verifying_key().to_bytes().to_vec()),(*b"MINT",0u64.to_le_bytes().to_vec()),(*b"MAXT",u64::MAX.to_le_bytes().to_vec())]);
            let cert=encode(vec![(*b"SIG\0",signed(&root,b"Roughtime v1 delegation signature\0",&delegation)),(*b"DELE",delegation)]);
            let mut leaf=vec![0];leaf.extend(time::request(a,nonce));
            let response=encode(vec![(*b"VER\0",1u32.to_le_bytes().to_vec()),(*b"VERS",1u32.to_le_bytes().to_vec()),(*b"MIDP",mid.to_le_bytes().to_vec()),(*b"RADI",1u32.to_le_bytes().to_vec()),(*b"ROOT",Sha512::digest(&leaf)[..32].to_vec())]);
            let body=encode(vec![(*b"TYPE",1u32.to_le_bytes().to_vec()),(*b"NONC",nonce.to_vec()),(*b"CERT",cert),(*b"SIG\0",signed(&online,b"Roughtime v1 response signature\0",&response)),(*b"SREP",response),(*b"PATH",vec![]),(*b"INDX",0u32.to_le_bytes().to_vec())]);
            let mut packet=b"ROUGHTIM".to_vec();packet.extend((body.len() as u32).to_le_bytes());packet.extend(body);time::Reply{operator:a.operator.clone(),packet}
        }).collect();time::Evidence{replies}
    }
    #[test]
    fn independent_root_interval_survives_restart_and_requires_full_authenticated_ninety_days() {
        let root=tempfile::tempdir().unwrap();let mut cfg:BoxConfig=serde_json::from_value(serde_json::json!({"listen":"test","data":root.path(),"key_file":"unused","name":"test"})).unwrap();
        cfg.retention_time_policy=Some(time::Policy{authorities:(1u8..=3).map(|i|time::Authority{protocol:time::Protocol::Rfc10049,operator:format!("test-{i}"),public_key:SigningKey::from_bytes(&[i;32]).verifying_key().to_bytes(),address:"unused".into()}).collect(),quorum:3,max_faulty:1,max_radius_seconds:10});
        let now=std::cell::Cell::new(1000);
        let collect=|p:&time::Policy,n:&[u8;32]|Ok(evidence(p,n,now.get()));
        let record=version_record("o/test/pieces/version","abc");
        assert!(elapsed_with(&cfg,root.path(),&record,&collect).unwrap().is_none());
        // Daemon-controlled metadata cannot backdate the separate root clock.
        fs::create_dir_all(root.path().join(".retained-v1/retirements/forged")).unwrap();
        fs::write(root.path().join(".retained-v1/retirements/forged/state"),b"expired").unwrap();
        now.set(1001+commonty_storage_core::retention::MINIMUM_SECONDS);
        assert!(elapsed_with(&cfg,root.path(),&record,&collect).unwrap().is_none());
        now.set(1002+commonty_storage_core::retention::MINIMUM_SECONDS);
        let (retirement,nonce,current)=elapsed_with(&cfg,root.path(),&record,&collect).unwrap().unwrap();
        assert!(time::expired(&retirement,&nonce,&current).unwrap());
        // A subsequent process can use the persisted verified completion.
        let offline=|_:&time::Policy,_:&[u8;32]|Err(io::Error::other("offline"));
        assert!(elapsed_with(&cfg,root.path(),&record,&offline).unwrap().is_some());
        assert!(elapsed_with(&cfg,root.path(),b"different obligation",&offline).is_err());
    }
}
