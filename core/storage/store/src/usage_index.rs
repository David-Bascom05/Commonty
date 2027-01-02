//! Reconstructible inode accounting. The store is the only writer of its
//! disks, so every write, rename and removal it performs notes the path here
//! (`note`), and the next slice re-examines just those paths. A slow, paged,
//! resumable walk of the whole tree catches anything else (an out-of-band
//! change) on its next pass; the first pass is the build, and no total is
//! exposed before it completes. No kernel watch is held per directory.
//! Entries and inode groups live in a disposable SQLite file in this
//! process's private cache directory, never in the store: resident memory is
//! SQLite's page cache and the queue, whatever the entry count. The file is
//! created empty by each index build and removed with the index.
use crate::{boxes::{DirStore},retention_rpc::{Usage,namespace,record_namespace}};
use std::{collections::{BTreeMap,BTreeSet},fs,io,path::{Path,PathBuf},sync::{Arc,Mutex,MutexGuard,OnceLock,atomic::{AtomicUsize,Ordering}},os::unix::{ffi::{OsStrExt,OsStringExt},fs::MetadataExt}};
const MAX_CACHES:usize=32;
const MAX_CACHE_BYTES:usize=128*1024*1024;
/// Walk entries per slice once the first pass is complete: slow on purpose.
const WALK_STEPS:usize=32;
type Inode=(u64,u64);
fn bad(s:impl ToString)->io::Error{io::Error::other(s.to_string())}
fn read_string(path:impl AsRef<Path>)->io::Result<String>{String::from_utf8(crate::boxes::read_blob(path.as_ref(),4096)?).map_err(|e|io::Error::new(io::ErrorKind::InvalidData,e))}

fn read_bounded(path:impl AsRef<Path>)->io::Result<Vec<u8>>{crate::retention::read_metadata_paced(path.as_ref(),&mut |_|{})}
struct Entry {inode:Inode,owner:String,version:bool,ctime:i64}
struct Scan {dir:PathBuf,entries:crate::nofollow::ReadDir}
enum Report<'a>{All,Namespace(&'a str),None}
static NEXT_ID:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
/// Which count of `root` this is, and the entries it has looked at
#[cfg(test)]
pub(crate) fn progress(root:&Path)->Option<(u64,u64)> {
    let slot=CACHES.lock().unwrap_or_else(|e|e.into_inner()).get(root)?.clone();
    let held=slot.hold();held.index.as_ref().map(|i|(i.instance,i.steps))
}
struct Index {#[cfg(test)] updates:usize,#[cfg(test)] steps:u64,instance:u64,capture_targets:BTreeMap<String,(u64,u64)>,user_bytes:u64,pending:Vec<Scan>,walk:Vec<Scan>,pass:i64,passes:u64,sweeping:Option<(PathBuf,Vec<u8>)>,changes:BTreeSet<PathBuf>,queued_bytes:usize,root:PathBuf,custody:bool,byte_limit:usize,identity:Inode,db:Cache,rows:BTreeMap<String,Usage>}
/// Paths the store changed, per indexed root, until a slice takes them.
struct Noted {paths:BTreeSet<PathBuf>,bytes:usize,overflow:bool}
static NOTES:Mutex<BTreeMap<PathBuf,Noted>>=Mutex::new(BTreeMap::new());
const NOTE_BYTES:usize=4*1024*1024;
/// The store changed `path` (written, renamed to or from, removed). Cheap when
/// no index covers it. Past the queue's byte budget the index is rebuilt.
pub(crate) fn note(path:&Path) {
    let mut notes=NOTES.lock().unwrap_or_else(|e|e.into_inner());
    if notes.is_empty(){return;}
    for (root,noted) in notes.iter_mut() {
        if !path.starts_with(root){continue;}
        if noted.overflow{continue;}
        let cost=path.as_os_str().len()+64;
        if noted.bytes+cost>NOTE_BYTES{noted.overflow=true;noted.paths.clear();noted.bytes=0;continue;}
        if noted.paths.insert(path.to_path_buf()){noted.bytes+=cost;}
    }
}
fn take_notes(root:&Path)->io::Result<BTreeSet<PathBuf>> {
    let mut notes=NOTES.lock().unwrap_or_else(|e|e.into_inner());
    let Some(noted)=notes.get_mut(root) else{return Err(bad("accounting notes were dropped; full reconciliation required"))};
    if noted.overflow{noted.overflow=false;return Err(bad("accounting change backlog overflowed; full reconciliation required"));}
    noted.bytes=0;Ok(std::mem::take(&mut noted.paths))
}
/// A root's index, behind a lock of its own: what it reads of a disk that does
/// not answer holds up that disk alone. `CACHES` itself is never held while a
/// disk is read.
struct Slot {held:Mutex<Held>,queued:AtomicUsize}
/// `gone`: no longer in `CACHES`, looked up again by whoever waited for it
struct Held {index:Option<Index>,gone:bool}
struct Hold<'a> {held:MutexGuard<'a,Held>,queued:&'a AtomicUsize}
impl Drop for Hold<'_> {fn drop(&mut self){self.queued.store(self.held.index.as_ref().map_or(0,|i|i.queued_bytes),Ordering::Relaxed);}}
impl std::ops::Deref for Hold<'_> {type Target=Held;fn deref(&self)->&Held{&self.held}}
impl std::ops::DerefMut for Hold<'_> {fn deref_mut(&mut self)->&mut Held{&mut self.held}}
impl Slot {fn hold(&self)->Hold<'_>{Hold{held:self.held.lock().unwrap_or_else(|e|e.into_inner()),queued:&self.queued}}}
static CACHES:Mutex<BTreeMap<PathBuf,Arc<Slot>>>=Mutex::new(BTreeMap::new());
/// The root's slot, and the bytes queued for the others.
fn slot(root:&Path)->io::Result<(Arc<Slot>,usize)> {
    let mut caches=CACHES.lock().unwrap_or_else(|e|e.into_inner());
    if !caches.contains_key(root) {
        // Reclaim only abandoned roots, never evict active disks into repeated
        // cold scans. Capacity is explicit when the shared budget is full.
        if caches.len()>=MAX_CACHES {
            let others:Vec<_>=caches.iter().map(|(path,slot)|(path.clone(),slot.clone())).collect();
            drop(caches);
            let abandoned:Vec<_>=others.into_iter().filter(|(path,slot)|{
                // one in use is not abandoned, nor waited for
                let Ok(held)=slot.held.try_lock()else{return false};let identity=held.index.as_ref().map(|i|i.identity);drop(held);
                !fs::metadata(path).is_ok_and(|m|identity.is_none_or(|i|(m.dev(),m.ino())==i))
            }).collect();
            caches=CACHES.lock().unwrap_or_else(|e|e.into_inner());
            for (path,slot) in abandoned {
                let Ok(mut held)=slot.held.try_lock()else{continue};
                if caches.get(&path).is_some_and(|s|Arc::ptr_eq(s,&slot)){held.gone=true;held.index=None;caches.remove(&path);}
            }
            if caches.len()>=MAX_CACHES && !caches.contains_key(root){return Err(bad("accounting active-root capacity exhausted (32); admission held"));}
        }
    }
    let slot=caches.entry(root.to_path_buf()).or_insert_with(||Arc::new(Slot{held:Mutex::new(Held{index:None,gone:false}),queued:AtomicUsize::new(0)})).clone();
    let elsewhere=caches.iter().filter(|(path,_)|path.as_path()!=root).map(|(_,s)|s.queued.load(Ordering::Relaxed)).sum();
    Ok((slot,elsewhere))
}
/// Runs `f` with the root's index held, and the bytes queued for the others.
fn held<R>(root:&Path,f:impl FnOnce(&mut Hold<'_>,usize)->io::Result<R>)->io::Result<R> {
    loop {let (slot,elsewhere)=slot(root)?;let mut hold=slot.hold();if !hold.gone{return f(&mut hold,elsewhere);}}
}
/// The on-disk half of an index: one SQLite file, deleted when dropped.
struct Cache {db:rusqlite::Connection,path:PathBuf}
impl Drop for Cache {fn drop(&mut self){for suffix in ["","-journal"]{let _=fs::remove_file(format!("{}{suffix}",self.path.display()));}}}
fn sql(e:rusqlite::Error)->io::Error{bad(format!("accounting cache: {e}"))}
fn key(path:&Path)->&[u8]{path.as_os_str().as_bytes()}
fn signed(v:u64)->i64{v as i64}
/// This process's directory for accounting caches: `COMMONTY_USAGE_CACHE`
/// (the service's cache directory on the box), else the system temporary
/// directory. A fresh 0700 directory per process; ones left by processes that
/// are gone are removed first.
fn cache_dir()->io::Result<&'static Path> {
    static DIR:OnceLock<PathBuf>=OnceLock::new();
    if let Some(dir)=DIR.get(){return Ok(dir);}
    let base=std::env::var_os("COMMONTY_USAGE_CACHE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let random=hex::encode(crate::crypto::random_bytes::<8>().map_err(|_|bad("no randomness"))?);
    let dir=base.join(format!("commonty-usage-{}-{random}",std::process::id()));
    let mut builder=fs::DirBuilder::new();std::os::unix::fs::DirBuilderExt::mode(&mut builder,0o700);builder.create(&dir)?;
    let uid=fs::symlink_metadata(&dir)?.uid();
    if let Ok(entries)=fs::read_dir(&base) {for entry in entries.flatten() {
        let name=entry.file_name();let Some(name)=name.to_str()else{continue};
        let Some(pid)=name.strip_prefix("commonty-usage-").and_then(|r|r.split('-').next()).and_then(|p|p.parse::<u32>().ok())else{continue};
        if pid==std::process::id() || Path::new(&format!("/proc/{pid}")).exists(){continue;}
        if let Ok(m)=fs::symlink_metadata(entry.path()){if m.is_dir() && m.uid()==uid {let _=fs::remove_dir_all(entry.path());}}
    }}
    let _=DIR.set(dir);Ok(DIR.get().unwrap())
}
impl Cache {
    fn create(instance:u64)->io::Result<Self> {
        let path=cache_dir()?.join(format!("{instance}.sqlite"));
        let _=fs::remove_file(&path);
        let db=rusqlite::Connection::open(&path).map_err(sql)?;
        db.execute_batch("PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF; PRAGMA cache_size=-2048; PRAGMA temp_store=FILE; PRAGMA locking_mode=EXCLUSIVE; PRAGMA trusted_schema=OFF;
            CREATE TABLE entries(path BLOB PRIMARY KEY,parent BLOB NOT NULL,dev INTEGER NOT NULL,ino INTEGER NOT NULL,ctime INTEGER NOT NULL,owner TEXT NOT NULL,payload INTEGER NOT NULL,version INTEGER NOT NULL,directory INTEGER NOT NULL,pass INTEGER NOT NULL) WITHOUT ROWID;
            CREATE INDEX entries_by_inode ON entries(dev,ino,payload DESC,owner);
            CREATE INDEX entries_by_parent ON entries(parent,pass);
            CREATE TABLE inodes(dev INTEGER NOT NULL,ino INTEGER NOT NULL,size INTEGER NOT NULL,PRIMARY KEY(dev,ino)) WITHOUT ROWID;").map_err(sql)?;
        Ok(Self{db,path})
    }
    fn entry(&self,path:&Path)->io::Result<Option<Entry>> {
        use rusqlite::OptionalExtension;
        self.db.prepare_cached("SELECT dev,ino,owner,version,ctime FROM entries WHERE path=?1").map_err(sql)?
            .query_row([key(path)],|r|Ok(Entry{inode:(r.get::<_,i64>(0)? as u64,r.get::<_,i64>(1)? as u64),owner:r.get(2)?,version:r.get::<_,i64>(3)?!=0,ctime:r.get(4)?})).optional().map_err(sql)
    }
    fn size(&self,inode:Inode)->io::Result<Option<u64>> {
        use rusqlite::OptionalExtension;
        Ok(self.db.prepare_cached("SELECT size FROM inodes WHERE dev=?1 AND ino=?2").map_err(sql)?.query_row([signed(inode.0),signed(inode.1)],|r|r.get::<_,i64>(0)).optional().map_err(sql)?.map(|v|v as u64))
    }
    fn seen(&self,path:&Path,pass:i64)->io::Result<()> {self.db.prepare_cached("UPDATE entries SET pass=?2 WHERE path=?1").map_err(sql)?.execute(rusqlite::params![key(path),pass]).map_err(sql)?;Ok(())}
    fn begin(&self)->io::Result<()>{if self.db.is_autocommit(){self.db.execute_batch("BEGIN").map_err(sql)?;}Ok(())}
    fn commit(&self)->io::Result<()>{if !self.db.is_autocommit(){self.db.execute_batch("COMMIT").map_err(sql)?;}Ok(())}
}
fn metadata_owner(root:&Path,path:&Path,m:&fs::Metadata,custody:bool)->io::Result<(String,bool,bool)> {
    if custody {
        let relative=path.strip_prefix(root).map_err(bad)?.to_string_lossy();let mut owner="system".to_string();
        if m.is_file() && ["commits/","namespaces/","completed/"].iter().any(|p|relative.starts_with(p)){owner=record_namespace(&serde_json::from_slice(&read_bounded(path)?).map_err(bad)?).unwrap_or(owner);}
        else if let Some(rest)=relative.strip_prefix("commit-pages/") {if let Some(key)=rest.split('/').next(){match read_bounded(root.join("commits").join(key)){Ok(bytes)=>owner=record_namespace(&serde_json::from_slice(&bytes).map_err(bad)?).unwrap_or(owner),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}}
        else if let Some(rest)=relative.strip_prefix(".retained-v1/retirements/") {if let Some(id)=rest.split('/').next(){match read_bounded(root.join(format!(".retained-v1/retirements/{id}/record"))){Ok(bytes)=>owner=record_namespace(&serde_json::from_slice(&bytes).map_err(bad)?).unwrap_or(owner),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}}
        else if relative.starts_with("root-pins/") && m.is_file() && path.file_name().is_some_and(|n|n!="complete"){owner=namespace(&read_string(path)?);}
        else if relative.starts_with("clocks/") && m.is_file(){let retirement=crate::time_evidence::load(root,&read_string(path)?)?;owner=record_namespace(&serde_json::from_slice(&retirement.record).map_err(bad)?).unwrap_or(owner);}
        return Ok((owner,false,false));
    }
    let relative=path.strip_prefix(root).map_err(bad)?.to_string_lossy();let mut owner=namespace(&relative);let mut payload=false;
    if let Some(rest)=relative.strip_prefix(".retained-v1/names/").or_else(||relative.strip_prefix(".retained-v1/pins-by-name/")).or_else(||relative.strip_prefix(".retained-v1/delete-intents/")) {
        if let Some(key)=rest.split('/').next(){match read_string(root.join(format!(".retained-v1/names/{key}/name"))){Ok(name)=>owner=namespace(&name),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}
        payload=relative.starts_with(".retained-v1/names/") && m.is_file() && path.file_name().is_some_and(|n|n.len()==64);
    } else if (relative.starts_with(".retained-v1/pins/") || relative.starts_with(".retained-v1/pin-pages/")) && m.is_file() {
        if let Some(name)=crate::pin_ledger::commitment_of(root,&relative)?{owner=namespace(&name);}
    } else if relative.starts_with(".retained-v1/policies/") && m.is_file(){owner=namespace(&read_string(path)?);
    } else if let Some(rest)=relative.strip_prefix(".retained-v1/accounts/").or_else(||relative.strip_prefix(".retained-v1/assignments/")).or_else(||relative.strip_prefix(".retained-v1/bootstrap-anchors/")) {
        if let Some(account)=rest.split('/').next(){owner=format!("o/{account}");}
    } else if let Some(rest)=relative.strip_prefix(".retained-v1/retirements/") {
        if let Some(id)=rest.split('/').next(){match read_bounded(root.join(format!(".retained-v1/retirements/{id}/record"))){Ok(bytes)=>owner=record_namespace(&serde_json::from_slice(&bytes).map_err(bad)?).unwrap_or(owner),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}
    } else if m.is_file() && ["lifecycle/","retired-commits/","retired-versions/","expiry-proofs/","protection-proofs/"].iter().any(|prefix|relative.starts_with(&format!(".retained-v1/{prefix}"))) {
        owner=record_namespace(&serde_json::from_slice(&read_bounded(path)?).map_err(bad)?).unwrap_or(owner);
    } else if relative.starts_with(".retained-v1/certificates/") && m.is_file() {
        let bytes=read_bounded(path)?;
        if let Ok(c)=serde_json::from_slice::<crate::shared_recovery::Certificate>(&bytes){owner=namespace(&c.namespace);}else{let c:crate::recovery_certificate::Certificate=serde_json::from_slice(&bytes).map_err(bad)?;owner=format!("o/{}",hex::encode(c.owner));}
    } else if relative.starts_with(".retained-v1/shared-admissions/") || relative.starts_with(".retained-v1/shared-assignments/") {
        let parts:Vec<_>=relative.split('/').collect();if parts.len()>=3{if let Ok(scope)=read_string(root.join(parts[..3].join("/")).join("namespace")){owner=namespace(&scope);}}
    }
    Ok((owner,payload,payload))
}
fn ctime(m:&fs::Metadata)->i64 {m.ctime().saturating_mul(1_000_000_000).saturating_add(m.ctime_nsec())}
fn parent_key(path:&Path)->Vec<u8>{path.parent().map(|p|key(p).to_vec()).unwrap_or_default()}
impl Index {
    fn build(root:&Path,custody:bool,byte_limit:usize)->io::Result<Self>{
        let m=fs::metadata(root)?;
        let instance=NEXT_ID.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        // notes start before the first pass, so nothing written during it is lost
        NOTES.lock().unwrap_or_else(|e|e.into_inner()).insert(root.to_path_buf(),Noted{paths:BTreeSet::new(),bytes:0,overflow:false});
        let mut index=Self{#[cfg(test)] updates:0,#[cfg(test)] steps:0,instance,capture_targets:BTreeMap::new(),user_bytes:0,pending:Vec::new(),walk:Vec::new(),pass:0,passes:0,sweeping:None,changes:BTreeSet::new(),queued_bytes:0,root:root.into(),custody,byte_limit,identity:(m.dev(),m.ino()),db:Cache::create(instance)?,rows:BTreeMap::new()};
        match index.reconcile(){Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::WouldBlock=>(),Err(e)=>return Err(e)}Ok(index)
    }
    /// Whether the first full pass has completed.
    fn ready(&self)->bool {self.passes>0}
    // the owner an inode is charged to: a payload name first, then a named
    // owner before system, then the least owner
    fn contribution(&self,inode:Inode)->io::Result<Option<(String,bool,u64)>>{
        use rusqlite::OptionalExtension;
        let Some(size)=self.db.size(inode)? else{return Ok(None)};
        let selected=self.db.db.prepare_cached("SELECT owner,payload FROM entries WHERE dev=?1 AND ino=?2 ORDER BY payload DESC,owner='system',owner LIMIT 1").map_err(sql)?
            .query_row([signed(inode.0),signed(inode.1)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?!=0))).optional().map_err(sql)?;
        Ok(selected.map(|(owner,payload)|(owner,payload,size)))
    }
    fn adjust(&mut self,contribution:Option<(String,bool,u64)>,add:bool)->io::Result<()> {
        if let Some((owner,payload,size))=contribution {if owner!="system"{self.user_bytes=if add{self.user_bytes.checked_add(size)}else{self.user_bytes.checked_sub(size)}.ok_or_else(||bad("aggregate accounting arithmetic mismatch"))?;}let row=self.rows.entry(owner).or_default();let value=if payload{&mut row.payload_bytes}else{&mut row.metadata_bytes};*value=if add{value.checked_add(size)}else{value.checked_sub(size)}.ok_or_else(||bad("accounting arithmetic mismatch"))?;}Ok(())
    }
    fn remove(&mut self,path:&Path)->io::Result<()> {
        self.touch_capture(path)?;
        let Some(old)=self.db.entry(path)?else{return Ok(())};self.adjust(self.contribution(old.inode)?,false)?;
        let (dev,ino)=(signed(old.inode.0),signed(old.inode.1));
        self.db.db.prepare_cached("DELETE FROM entries WHERE path=?1").map_err(sql)?.execute([key(path)]).map_err(sql)?;
        self.db.db.prepare_cached("DELETE FROM inodes WHERE dev=?1 AND ino=?2 AND NOT EXISTS(SELECT 1 FROM entries WHERE dev=?1 AND ino=?2)").map_err(sql)?.execute([dev,ino]).map_err(sql)?;
        if old.version {let count=&mut self.rows.entry(old.owner).or_default().retained_versions;*count=count.checked_sub(1).ok_or_else(||bad("version accounting underflow"))?;}
        self.adjust(self.contribution(old.inode)?,true)
    }
    fn touch_capture(&mut self,path:&Path)->io::Result<()>{
        if path.starts_with(self.root.join(".retained-v1/names")){if let Some(name)=path.file_name().and_then(|name|name.to_str()){if let Some((_,epoch))=self.capture_targets.get_mut(name){*epoch=epoch.checked_add(1).ok_or_else(||bad("capture generation exhausted"))?;}}}Ok(())
    }
    fn update(&mut self,path:&Path,m:&fs::Metadata)->io::Result<()> {
        #[cfg(test)] {self.updates+=1;}
        self.touch_capture(path)?;
        self.remove(path)?;
        let inode=(m.dev(),m.ino());
        // gone between its stat and this read (a staged write renamed away): its
        // removal is noted too, so it is not counted
        let(owner,payload,version)=match metadata_owner(&self.root,path,m,self.custody){Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
        self.adjust(self.contribution(inode)?,false)?;
        let (dev,ino)=(signed(inode.0),signed(inode.1));
        self.db.db.prepare_cached("INSERT INTO entries(path,parent,dev,ino,ctime,owner,payload,version,directory,pass) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)").map_err(sql)?
            .execute(rusqlite::params![key(path),parent_key(path),dev,ino,ctime(m),owner,payload as i64,version as i64,m.is_dir() as i64,self.pass]).map_err(sql)?;
        self.db.db.prepare_cached("INSERT INTO inodes(dev,ino,size) VALUES(?1,?2,?3) ON CONFLICT(dev,ino) DO UPDATE SET size=excluded.size").map_err(sql)?.execute([dev,ino,signed(m.len())]).map_err(sql)?;
        if version {self.rows.entry(owner).or_default().retained_versions+=1;}
        self.adjust(self.contribution(inode)?,true)
    }
    // re-examine one path only if the file system says it changed
    fn refresh(&mut self,path:&Path,m:&fs::Metadata)->io::Result<bool> {
        if m.file_type().is_symlink(){return Err(bad("symlink in authoritative accounting"));}
        if let Some(old)=self.db.entry(path)? {
            if old.inode==(m.dev(),m.ino()) && old.ctime==ctime(m) && self.db.size(old.inode)?==Some(m.len()) {self.db.seen(path,self.pass)?;return Ok(false);}
        }
        self.update(path,m)?;Ok(true)
    }
    // a removed subtree goes 256 entries at a time; the rest is requeued
    fn remove_tree(&mut self,path:&Path)->io::Result<()> {
        let keys:Vec<PathBuf>={
            let mut upper=key(path).to_vec();upper.push(b'0');let mut lower=key(path).to_vec();lower.push(b'/');
            let mut q=self.db.db.prepare_cached("SELECT path FROM entries WHERE path=?1 OR (path>=?2 AND path<?3) LIMIT 257").map_err(sql)?;
            let rows=q.query_map(rusqlite::params![key(path),lower,upper],|r|r.get::<_,Vec<u8>>(0)).map_err(sql)?;
            rows.map(|r|r.map(|b|PathBuf::from(std::ffi::OsString::from_vec(b))).map_err(sql)).collect::<io::Result<_>>()?
        };
        let more=keys.len()>256;
        for p in keys.into_iter().take(256){self.remove(&p)?;}
        if more && self.changes.insert(path.to_path_buf()){self.queued_bytes+=path.as_os_str().len()+64;}
        Ok(())
    }
    fn enqueue(&mut self,changed:BTreeSet<PathBuf>)->io::Result<()> {
        for path in changed {let cost=path.as_os_str().len()+64;if self.changes.insert(path){self.queued_bytes+=cost;}}
        if self.queued_bytes>NOTE_BYTES || self.queued_bytes>self.byte_limit{return Err(bad("accounting change backlog exceeds resident byte budget; full reconciliation required"));}Ok(())
    }
    // A path the store changed: it, and the directories holding it (their
    // size, and their own entry when new) up to the first already known.
    fn changed(&mut self,path:&Path)->io::Result<()> {
        match fs::symlink_metadata(path){
            Ok(m) if m.is_dir() && self.db.entry(path)?.is_none()=>{self.refresh(path,&m)?;self.push(false,path)?;},
            Ok(m)=>{self.refresh(path,&m)?;
                if path.file_name().is_some_and(|n|n=="name"||n=="record"||n=="namespace") {if let Some(parent)=path.parent(){
                    // Scope files are small directories: their siblings' owner
                    // changes with them. Enumerated by the resumable scanner.
                    self.push(false,parent)?;
                }}
            },
            Err(e) if e.kind()==io::ErrorKind::NotFound=>self.remove_tree(path)?,Err(e)=>return Err(e),
        }
        let mut at=path.parent();
        while let Some(parent)=at {
            if !parent.starts_with(&self.root){break;}
            let existed=self.db.entry(parent)?.is_some();
            match fs::symlink_metadata(parent){Ok(m)=>{self.refresh(parent,&m)?;},Err(e) if e.kind()==io::ErrorKind::NotFound=>{self.remove_tree(parent)?;},Err(e)=>return Err(e)}
            if existed || parent==self.root{break;}
            at=parent.parent();
        }
        Ok(())
    }
    fn push(&mut self,walk:bool,dir:&Path)->io::Result<()> {
        let stack=if walk{&mut self.walk}else{&mut self.pending};
        if stack.len()>=64{return Err(bad("accounting directory depth exceeds 64"));}
        stack.push(Scan{dir:dir.to_path_buf(),entries:crate::nofollow::read_dir(dir)?});Ok(())
    }
    // One step of the walk: the next entry, or after a directory ends, a page
    // of its cached children this pass did not see, re-examined or removed.
    fn walk_step(&mut self)->io::Result<()> {
        #[cfg(test)] {self.steps+=1;}
        if let Some((dir,after))=self.sweeping.take() {
            let gone:Vec<Vec<u8>>={let mut q=self.db.db.prepare_cached("SELECT path FROM entries WHERE parent=?1 AND pass<>?2 AND path>?3 ORDER BY path LIMIT 64").map_err(sql)?;let rows=q.query_map(rusqlite::params![key(&dir),self.pass,after],|r|r.get(0)).map_err(sql)?.collect::<Result<_,_>>().map_err(sql)?;rows};
            let last=gone.last().cloned();
            for path in gone {let path=PathBuf::from(std::ffi::OsString::from_vec(path));match fs::symlink_metadata(&path){Ok(m)=>{self.refresh(&path,&m)?;},Err(e) if e.kind()==io::ErrorKind::NotFound=>self.remove_tree(&path)?,Err(e)=>return Err(e)}}
            if let Some(last)=last{self.sweeping=Some((dir,last));}
            else if self.walk.is_empty(){self.passes+=1;}
            return Ok(());
        }
        if self.walk.is_empty() {
            self.pass+=1;
            let root=self.root.clone();
            let m=fs::symlink_metadata(&root)?;self.refresh(&root,&m)?;
            return self.push(true,&root);
        }
        let next=self.walk.last_mut().unwrap().entries.next();
        match next {
            Some(entry)=>{
                let path=entry?.path();
                let m=match fs::symlink_metadata(&path){Ok(m)=>m,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
                self.refresh(&path,&m)?;
                if m.is_dir(){self.push(true,&path)?;}
            },
            None=>{let done=self.walk.pop().unwrap();self.sweeping=Some((done.dir,Vec::new()));},
        }
        Ok(())
    }
    // one slice is one transaction on the cache
    fn reconcile(&mut self)->io::Result<()> {
        self.db.begin()?;let result=self.reconcile_slice();self.db.commit()?;result
    }
    fn reconcile_slice(&mut self)->io::Result<()> {
        let noted=take_notes(&self.root)?;self.enqueue(noted)?;
        let deadline=std::time::Instant::now()+std::time::Duration::from_millis(25);let mut work=0usize;let mut walked=0usize;
        // every slice advances at least one entry, even if the thread was descheduled past its deadline
        while work<256 && (work==0 || std::time::Instant::now()<deadline) {
            if let Some(scan)=self.pending.last_mut(){
                match scan.entries.next(){Some(entry)=>{let path=entry?.path();work+=1;#[cfg(test)] {self.steps+=1;}
                    let m=match fs::symlink_metadata(&path){Ok(m)=>m,Err(e) if e.kind()==io::ErrorKind::NotFound=>continue,Err(e)=>return Err(e)};
                    let new=self.db.entry(&path)?.is_none();self.refresh(&path,&m)?;if m.is_dir() && new{self.push(false,&path)?;}
                },None=>{self.pending.pop();}}
                continue;
            }
            if let Some(path)=self.changes.pop_first(){self.queued_bytes=self.queued_bytes.saturating_sub(path.as_os_str().len()+64);work+=1;#[cfg(test)] {self.steps+=1;}self.changed(&path)?;continue;}
            // the walk: fast until the first pass completes, slow after
            if self.ready() && walked>=WALK_STEPS{break;}
            let before=self.passes;self.walk_step()?;work+=1;walked+=1;
            if before==0 && self.passes>0{break;}
        }
        if self.ready() && self.pending.is_empty() && self.changes.is_empty(){Ok(())}else{Err(io::Error::new(io::ErrorKind::WouldBlock,"accounting reconciliation pending (256-entry / 25 ms slice)"))}
    }
}
impl Drop for Index {fn drop(&mut self){let mut notes=NOTES.lock().unwrap_or_else(|e|e.into_inner());notes.remove(&self.root);}}
pub(crate) fn usage(store:&DirStore)->io::Result<BTreeMap<String,Usage>> {usage_root(store.root(),false)}
pub(crate) fn usage_root(root:&Path,custody:bool)->io::Result<BTreeMap<String,Usage>> {with_index(root,custody,Report::All,|_|()).map(|(rows,_)|rows)}
fn with_index<R>(root:&Path,custody:bool,report:Report<'_>,query:impl FnOnce(&Index)->R)->io::Result<(BTreeMap<String,Usage>,R)> {
    held(root,|held,bytes_elsewhere|{
    let cached=&mut held.index;
    let m=fs::metadata(root)?;if cached.as_ref().is_some_and(|i|i.identity!=(m.dev(),m.ino())){*cached=None;}
    let (ram,cgroup)=crate::retention_rpc::memory_limits();
    let byte_budget=(ram/32).min(cgroup.map_or(u64::MAX,|limit|limit/8)).min(MAX_CACHE_BYTES as u64) as usize;
    let available_bytes=byte_budget.saturating_sub(bytes_elsewhere);
    if let Some(index)=cached {index.byte_limit=available_bytes;if let Err(error)=index.reconcile(){if error.kind()!=io::ErrorKind::WouldBlock{*cached=None;}return Err(error);}}
    else {*cached=Some(Index::build(root,custody,available_bytes)?);}
    let index=cached.as_mut().unwrap();
    if !index.ready() || !index.pending.is_empty() || !index.changes.is_empty(){return Err(io::Error::new(io::ErrorKind::WouldBlock,"accounting initial reconciliation pending"));}
    let result=match report {
        Report::All=>attribute_index(root,index.rows.clone())?,
        Report::Namespace(namespace)=>{
            let mut row=index.rows.get(namespace).cloned().unwrap_or_default();
            for file in index_files(root){if file.join("root").exists(){let index=crate::reference_index::ReferenceIndex::open(&file,false)?;let(weight,total,_)=index.ownership_share(namespace)?;if total>0{row.metadata_bytes+=((index_size(&file)? as u128)*(weight as u128)/(total as u128)) as u64;}}}
            BTreeMap::from([(namespace.to_string(),row)])
        },Report::None=>BTreeMap::new(),
    };
    let queried=query(index);
    // Recheck the notes immediately before exposing totals. The normal disk
    // admission lock serializes publishers.
    match take_notes(root){Ok(noted) if noted.is_empty()=>(),Ok(noted)=>{if let Err(error)=index.enqueue(noted){*cached=None;return Err(error);}return Err(io::Error::new(io::ErrorKind::WouldBlock,"accounting changed before capacity decision"));},Err(error)=>{*cached=None;return Err(error);}}
    Ok((result,queried))
    })
}

/// Admission and listings wait for bounded reconciliation slices instead of
/// answering pending to a caller that cannot tell it from a failure. One caller
/// per root runs a slice at a time; the others sleep on a condvar until it ends,
/// so N waiters cost the reconciliation work, not N spinning threads. Past
/// two seconds (a cold store) the answer is still pending.
fn when_reconciled<R>(root:&Path,mut query:impl FnMut()->io::Result<R>)->io::Result<R> {
    static ADVANCING:OnceLock<(Mutex<BTreeSet<PathBuf>>,std::sync::Condvar)>=OnceLock::new();
    let (lock,wake)=ADVANCING.get_or_init(Default::default);
    let deadline=std::time::Instant::now()+ADMISSION_WAIT;
    loop {
        {
            let mut busy=lock.lock().unwrap_or_else(|e|e.into_inner());
            while busy.contains(root) {
                let now=std::time::Instant::now();
                if now>=deadline {return Err(io::Error::new(io::ErrorKind::WouldBlock,"accounting reconciliation pending"));}
                busy=wake.wait_timeout(busy,deadline-now).unwrap_or_else(|e|e.into_inner()).0;
            }
            busy.insert(root.to_path_buf());
        }
        let result=query();
        lock.lock().unwrap_or_else(|e|e.into_inner()).remove(root);
        wake.notify_all();
        match result {
            Err(e) if e.kind()==io::ErrorKind::WouldBlock && std::time::Instant::now()<deadline=>{},
            result=>return result,
        }
    }
}
const ADMISSION_WAIT:std::time::Duration=std::time::Duration::from_secs(2);
pub(crate) fn usage_namespace(store:&DirStore,namespace:&str)->io::Result<Usage>{when_reconciled(store.root(),||usage_namespace_slice(store,namespace))}
fn usage_namespace_slice(store:&DirStore,namespace:&str)->io::Result<Usage>{
    if namespace=="system"{return Ok(usage(store)?.remove(namespace).unwrap_or_default());}
    with_index(store.root(),false,Report::Namespace(namespace),|_|()).map(|(mut rows,_)|rows.remove(namespace).unwrap_or_default())
}
pub(crate) fn user_bytes(store:&DirStore)->io::Result<u64>{when_reconciled(store.root(),||user_bytes_slice(store))}
fn user_bytes_slice(store:&DirStore)->io::Result<u64>{
    let root=store.root();let (_,mut bytes)=with_index(root,false,Report::None,|index|index.user_bytes)?;
    for path in index_files(root){if path.join("root").exists(){let index=crate::reference_index::ReferenceIndex::open(&path,false)?;let(system,total,_)=index.ownership_share("system")?;if total>0{let physical=index_size(&path)?;let shared=((physical as u128)*(total.saturating_sub(system) as u128)/(total as u128)) as u64;bytes=bytes.checked_add(shared).ok_or_else(||bad("index aggregate charge overflow"))?;}}}
    Ok(bytes)
}

fn index_files(root:&Path)->[PathBuf;1]{[crate::reference_index::path(root)]}
fn index_size(path:&Path)->io::Result<u64>{crate::reference_index::size(path)}
fn attribute_index(root:&Path,mut rows:BTreeMap<String,Usage>)->io::Result<BTreeMap<String,Usage>> {
    for path in index_files(root){if !path.join("root").exists(){continue;}
        let index=crate::reference_index::ReferenceIndex::open(&path,false)?;let owners=index.ownership()?;
        let total=owners.values().try_fold(0u64,|sum,n|sum.checked_add(*n)).ok_or_else(||bad("reference index ownership overflow"))?;
        if total==0{continue;}let physical=index_size(&path)?;let mut attributed=0u64;
        for (owner,weight) in owners {if owner=="system"{continue;}let bytes=((physical as u128)*(weight as u128)/(total as u128)) as u64;rows.entry(owner).or_default().metadata_bytes+=bytes;attributed+=bytes;}
        let system=&mut rows.entry("system".into()).or_default().metadata_bytes;*system=system.checked_sub(attributed).ok_or_else(||io::Error::new(io::ErrorKind::WouldBlock,"reference index changed during accounting; retry"))?;
    }Ok(rows)
}

pub(crate) fn list_page(store:&DirStore,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>> {when_reconciled(store.root(),||list_page_slice(store,prefix,after,limit))}
// Names under `prefix` after `after`, in byte order of their paths, from the
// cache's ordered key: the retained tree is skipped by key range, never read.
fn list_page_slice(store:&DirStore,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>> {
    with_index(store.root(),false,Report::None,|index|->io::Result<Vec<String>>{
        let root=store.root();let base=root.join(prefix);let cursor=key(&root.join(after)).to_vec();
        // a prefix names whole path components, as `Path::starts_with` does
        let trimmed=|p:&Path|{let mut k=key(p).to_vec();while k.len()>1 && k.ends_with(b"/"){k.pop();}k};
        let base=PathBuf::from(std::ffi::OsString::from_vec(trimmed(&base)));
        let under=|p:&Path|{let mut lo=trimmed(p);let mut hi=lo.clone();lo.push(b'/');hi.push(b'0');(lo,hi)};
        let (lo,hi)=under(&base);let (skip_lo,skip_hi)=under(&root.join(crate::retention::DIRECTORY));
        let mut segments=vec![(key(&base).to_vec(),{let mut b=key(&base).to_vec();b.push(0);b})];
        if skip_lo>=hi || skip_hi<=lo {segments.push((lo,hi));}
        else {
            if lo<skip_lo{segments.push((lo.clone(),skip_lo.clone()));}
            if skip_hi<hi{segments.push((skip_hi.max(lo),hi));}
        }
        let mut out=Vec::new();
        let mut q=index.db.db.prepare_cached("SELECT path FROM entries WHERE path>=?1 AND path<?2 AND path>?3 AND directory=0 ORDER BY path LIMIT ?4").map_err(sql)?;
        for (from,to) in segments {
            if out.len()>=limit{break;}
            let rows=q.query_map(rusqlite::params![from,to,cursor,(limit-out.len()) as i64],|r|r.get::<_,Vec<u8>>(0)).map_err(sql)?;
            for row in rows {let path=PathBuf::from(std::ffi::OsString::from_vec(row.map_err(sql)?));if let Ok(relative)=path.strip_prefix(root){out.push(relative.to_string_lossy().into_owned());}}
        }
        Ok(out)
    }).and_then(|(_,page)|page)
}

/// Per-digest capture generation: a capture the store notes, or an alias
/// the walk finds, advances its target token. Unrelated writes cannot starve
/// an ongoing canonical sweep.
pub(crate) fn capture_epoch(root:&Path,digest:&str)->io::Result<(u64,u64,u64)>{
    let (_,found)=with_index(root,false,Report::None,|index|index.capture_targets.get(digest).map(|(id,epoch)|(index.instance,*id,*epoch)))?;
    if let Some(found)=found{return Ok(found);}
    held(root,|held,_|{
    let index=held.index.as_mut().ok_or_else(||io::Error::new(io::ErrorKind::WouldBlock,"capture observer rebuilding"))?;
    if index.capture_targets.len()>=64{let oldest=index.capture_targets.iter().min_by_key(|(_,value)|value.0).map(|(name,_)|name.clone()).unwrap();index.capture_targets.remove(&oldest);}
    let (id,epoch)=*index.capture_targets.entry(digest.to_string()).or_insert_with(||(NEXT_ID.fetch_add(1,std::sync::atomic::Ordering::Relaxed),0));Ok((index.instance,id,epoch))
    })
}

#[cfg(test)]
pub(crate) fn inject_queue_overflow(root:&Path){NOTES.lock().unwrap_or_else(|e|e.into_inner()).get_mut(root).unwrap().overflow=true;}

/// Full walk passes completed for `root` (none before the first finishes).
pub(crate) fn passes(root:&Path)->io::Result<u64>{with_index(root,false,Report::None,|index|index.passes).map(|(_,p)|p)}
/// Walk on until `target` passes have completed or `budget` entries are
/// visited, for work that waits on a pass (canonical collection). Returns
/// the passes completed.
pub(crate) fn drive(root:&Path,target:u64,budget:usize)->io::Result<u64>{
    passes(root)?;
    held(root,|held,_|{
    let index=held.index.as_mut().ok_or_else(||io::Error::new(io::ErrorKind::WouldBlock,"accounting rebuilding"))?;
    index.db.begin()?;
    let mut result=Ok(());
    for _ in 0..budget {
        if index.passes>=target{break;}
        if let Err(e)=index.walk_step(){result=Err(e);break;}
    }
    index.db.commit()?;
    let passes=index.passes;
    if let Err(e)=result{held.index=None;return Err(e);}
    Ok(passes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::PieceStore;
    fn actual_bytes(root:&Path)->u64 {
        fn walk(path:&Path,seen:&mut BTreeSet<Inode>)->u64{let m=fs::symlink_metadata(path).unwrap();if !seen.insert((m.dev(),m.ino())){return 0;}let mut n=m.len();if m.is_dir(){for e in crate::nofollow::read_dir(path).unwrap(){n+=walk(&e.unwrap().path(),seen);}}n}
        walk(root,&mut BTreeSet::new())
    }
    fn accounted(rows:&BTreeMap<String,Usage>)->u64{rows.values().map(|u|u.payload_bytes+u.metadata_bytes).sum()}
    #[test]
    fn cold_inventory_reconciliation_yields_and_resumes_without_exposing_partial_totals(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();for i in 0..700{fs::write(dir.path().join(format!("file-{i}")),b"data").unwrap();}
        let first=usage(&store).unwrap_err();assert_eq!(first.kind(),io::ErrorKind::WouldBlock);
        let mut ready=None;for _ in 0..100{match usage(&store){Ok(rows)=>{ready=Some(rows);break;},Err(e)=>assert_eq!(e.kind(),io::ErrorKind::WouldBlock)}}
        assert_eq!(accounted(&ready.expect("bounded scan makes progress")),actual_bytes(dir.path()));
        let mut names=Vec::new();let mut after=String::new();loop{let page=list_page(&store,"",&after,31).unwrap();if page.is_empty(){break;}after=page.last().unwrap().clone();names.extend(page);}
        assert_eq!(names.iter().filter(|n|n.starts_with("file-")).count(),700);
    }
    // net suite under load: admission answered "reconciliation pending" when a 25 ms slice ran out
    #[test]
    fn admission_waits_for_reconciliation_slices_instead_of_answering_pending(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("o/a")).unwrap();for i in 0..2000{fs::write(dir.path().join(format!("o/a/file-{i}")),b"data").unwrap();}
        assert_eq!(usage(&store).unwrap_err().kind(),io::ErrorKind::WouldBlock,"one slice cannot cover 2000 entries");
        usage_namespace(&store,"o/a").unwrap();
        assert!(user_bytes(&store).unwrap()>=8000);
        store.put("o/a/late",b"more").unwrap();
        assert!(user_bytes(&store).unwrap()>=8004);
        store.put("o/a/later",b"more").unwrap();
        assert!(list_page(&store,"o/a/","o/a/k",1024).unwrap().iter().any(|n|n=="o/a/later"),"a listing waits for the same slices");
    }
    // this thread's CPU time in clock ticks (utime + stime)
    fn thread_cpu()->u64{let stat=fs::read_to_string("/proc/thread-self/stat").unwrap();let fields:Vec<&str>=stat.rsplit_once(')').unwrap().1.split_whitespace().collect();fields[11].parse::<u64>().unwrap()+fields[12].parse::<u64>().unwrap()}
    fn cold_store(entries:usize)->(tempfile::TempDir,DirStore){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("o/a")).unwrap();for i in 0..entries{fs::write(dir.path().join(format!("o/a/file-{i:05}")),b"data").unwrap();}
        (dir,store)
    }
    // one lock over every disk's index: a read that never comes back, as of a
    // disk pulled out of its box, would have held up all the others
    #[cfg(unix)]
    #[test]
    fn a_disk_whose_read_hangs_holds_up_no_other(){
        let (stuck,well)=(cold_store(1),cold_store(8));
        // a read of this name waits until somebody writes to it
        let name=stuck.0.path().join(".retained-v1/names/aa/name");fs::create_dir_all(name.parent().unwrap()).unwrap();
        rustix::fs::mknodat(rustix::fs::CWD,&name,rustix::fs::FileType::Fifo,rustix::fs::Mode::from_raw_mode(0o600),0).unwrap();
        std::thread::scope(|s|{
            let (begun,on)=std::sync::mpsc::channel();
            s.spawn(||{let _=list_page(&stuck.1,"o/a/","",8);});
            // a writer gets in once the reader is there: only then is it stuck
            let writer=loop{use std::os::unix::fs::OpenOptionsExt;match fs::OpenOptions::new().write(true).custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32).open(&name){Ok(f)=>break f,Err(_)=>std::thread::sleep(std::time::Duration::from_millis(5))}};
            let well=&well.1;s.spawn(move||{let page=loop{match list_page(well,"o/a/","",8){Ok(page)=>break page,Err(e)=>assert_eq!(e.kind(),io::ErrorKind::WouldBlock)}};let _=begun.send(page.len());});
            let answered=on.recv_timeout(std::time::Duration::from_secs(1));
            // what is read next of that name is a file
            fs::write(stuck.0.path().join("aside"),b"o/a/x").unwrap();fs::rename(stuck.0.path().join("aside"),&name).unwrap();
            drop(writer);
            assert_eq!(answered,Ok(8),"the other disk waits for the one that hangs");
        });
    }
    // a custody journal file removed between its stat and its read dropped the whole cache
    #[test]
    fn a_file_gone_before_its_owner_is_read_is_not_an_error(){
        let dir=tempfile::tempdir().unwrap();let root=dir.path();fs::create_dir_all(root.join("commits")).unwrap();
        fs::write(root.join("commits/x"),br#"{"name":"o/a/recovery/commits/x"}"#).unwrap();
        let mut index=Index::build(root,true,1<<20).unwrap();while index.reconcile().is_err(){}
        let m=fs::metadata(root.join("commits/x")).unwrap();fs::remove_file(root.join("commits/x")).unwrap();
        index.update(&root.join("commits/x"),&m).unwrap();
        assert!(index.db.entry(&root.join("commits/x")).unwrap().is_none());
    }
    // review: N concurrent listings during reconciliation must not spin.
    // The bound is CPU time, never wall time: on a loaded machine a cold scan
    // can outlast ADMISSION_WAIT, and the answer is then "pending", which a
    // caller asks again (the suite under load, 2026-12-14)
    #[test]
    fn concurrent_waiters_take_turns_instead_of_spinning(){
        let listed=|store:&DirStore|loop{match list_page(store,"o/a/","",8){Ok(page)=>break page.len(),Err(e)=>assert_eq!(e.kind(),io::ErrorKind::WouldBlock)}};
        let (_one,alone)=cold_store(6000);
        let before=thread_cpu();assert_eq!(listed(&alone),8);let single=thread_cpu()-before;
        let (_many,shared)=cold_store(6000);
        let spent:u64=std::thread::scope(|s|{
            let handles:Vec<_>=(0..16).map(|_|s.spawn(||{let before=thread_cpu();assert_eq!(listed(&shared),8);thread_cpu()-before})).collect();
            handles.into_iter().map(|h|h.join().unwrap()).sum()
        });
        assert!(spent<=single*3+16,"16 waiters spent {spent} ticks; one alone spent {single}");
    }
    // audit-retention-hardware P1: write admission rescanned the whole store for every write
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn admission_after_a_small_write_does_not_rescan_history(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        for i in 0..40{store.put(&format!("o/a/version-{i}"),format!("history {i}").as_bytes()).unwrap();store.put(&format!("o/a/version-{i}"),b"replaced").unwrap();}
        for i in 0..600{fs::write(dir.path().join(format!("o/a/file-{i}")),b"data").unwrap();}
        let ready=|store:&DirStore|{for _ in 0..200{match usage_namespace(store,"o/a"){Ok(row)=>return row,Err(e)=>assert_eq!(e.kind(),io::ErrorKind::WouldBlock)}}panic!("accounting never became ready")};
        ready(&store);
        let updates=||held(store.root(),|held,_|Ok(held.index.as_ref().unwrap().updates)).unwrap();
        let before=updates();
        store.put("o/a/new","small".as_bytes()).unwrap();let row=ready(&store);
        assert!(updates()-before<64,"one small write re-examined {} accounting entries",updates()-before);
        assert_eq!(accounted(&settled(&store)),actual_bytes(dir.path()));
        assert!(row.payload_bytes>0);
    }
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn incremental_accounting_matches_inode_walk_after_alias_replacement_and_removal(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        store.put("o/a/pieces/one",&[1;1024]).unwrap();let first=settled(&store);assert_eq!(first["o/a"].payload_bytes,1024);assert_eq!(accounted(&first),actual_bytes(dir.path()));
        store.put("o/b/pieces/two",&[1;1024]).unwrap();let next=settled(&store);assert_eq!(next.values().map(|r|r.payload_bytes).sum::<u64>(),1024);assert_eq!(accounted(&next),actual_bytes(dir.path()));
        fs::write(dir.path().join("scratch"),[4;333]).unwrap();fs::rename(dir.path().join("scratch"),dir.path().join("renamed")).unwrap();let next=after_pass(&store);assert_eq!(accounted(&next),actual_bytes(dir.path()));
        fs::remove_file(dir.path().join("renamed")).unwrap();assert_eq!(accounted(&after_pass(&store)),actual_bytes(dir.path()));
        store.put("o/a/pieces/one",&[3;2048]).unwrap();assert_eq!(accounted(&settled(&store)),actual_bytes(dir.path()));
    }
    // the totals once reconciliation has finished: by its progress, not by how long a loaded
    // machine took (the two-second admission wait returns "pending" by design, and a test that
    // unwraps it fails when the runner is slow, not when the accounting is wrong)
    fn settled(store:&DirStore)->BTreeMap<String,Usage>{
        for _ in 0..100_000{match usage(store){Ok(rows)=>return rows,Err(e)=>assert_eq!(e.kind(),io::ErrorKind::WouldBlock)}}
        panic!("accounting never settled")
    }
    // a full pass begun after this call has completed, then the totals
    fn after_pass(store:&DirStore)->BTreeMap<String,Usage>{
        let start=loop{match passes(store.root()){Ok(p)=>break p,Err(e)=>assert_eq!(e.kind(),io::ErrorKind::WouldBlock)}};
        for _ in 0..100_000{if passes(store.root()).is_ok_and(|p|p>=start+2){return usage(store).unwrap();}}
        panic!("reconciliation passes stalled")
    }
    // the store's own writes are seen at once; anything else on the next pass
    #[test]
    fn an_out_of_band_change_is_picked_up_by_the_next_pass(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();store.put("o/a/pieces/one",b"old").unwrap();
        let first=after_pass(&store);assert_eq!(accounted(&first),actual_bytes(dir.path()));
        store.put("o/a/pieces/two",&[1;100]).unwrap();assert_eq!(accounted(&settled(&store)),actual_bytes(dir.path()),"a store write is noted, not waited for");
        fs::write(dir.path().join("external"),[8;777]).unwrap();
        assert_eq!(accounted(&after_pass(&store)),actual_bytes(dir.path()));
        fs::remove_file(dir.path().join("external")).unwrap();
        assert_eq!(accounted(&after_pass(&store)),actual_bytes(dir.path()));
    }
    #[test]
    fn a_change_backlog_overflow_rebuilds_from_the_files(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();store.put("o/a/pieces/one",b"old").unwrap();after_pass(&store);
        inject_queue_overflow(dir.path());assert!(usage(&store).is_err());
        assert_eq!(accounted(&after_pass(&store)),actual_bytes(dir.path()));
    }
    #[test]
    fn new_out_of_band_subdirectories_are_found_by_the_walk(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();after_pass(&store);
        fs::create_dir_all(dir.path().join("external/deep")).unwrap();fs::write(dir.path().join("external/deep/file"),[2;23]).unwrap();assert_eq!(accounted(&after_pass(&store)),actual_bytes(dir.path()));
        fs::write(dir.path().join("external/deep/file"),[2;99]).unwrap();assert_eq!(accounted(&after_pass(&store)),actual_bytes(dir.path()));
        fs::remove_dir_all(dir.path().join("external")).unwrap();assert_eq!(accounted(&after_pass(&store)),actual_bytes(dir.path()));
    }
}
