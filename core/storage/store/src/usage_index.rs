//! Reconstructible inode accounting, incrementally reconciled using kernel
//! directory notifications. No counter is trusted across restart or overflow.
use crate::{boxes::{DirStore},retention_rpc::{Usage,namespace,record_namespace}};
use std::{collections::{BTreeMap,BTreeSet},fs,io,path::{Path,PathBuf},sync::{Mutex,OnceLock},mem::MaybeUninit,os::unix::{ffi::OsStrExt,fs::MetadataExt}};
use rustix::fs::inotify::{self,CreateFlags,ReadFlags,WatchFlags};
const MAX_ENTRIES:usize=100_000;
const MAX_CACHES:usize=32;
const MAX_CACHE_BYTES:usize=128*1024*1024;
const MAX_EVENTS:usize=16_384;
type Inode=(u64,u64);
fn bad(s:impl ToString)->io::Error{io::Error::other(s.to_string())}
fn read_string(path:impl AsRef<Path>)->io::Result<String>{String::from_utf8(crate::boxes::read_blob(path.as_ref(),4096)?).map_err(|e|io::Error::new(io::ErrorKind::InvalidData,e))}

fn read_bounded(path:impl AsRef<Path>)->io::Result<Vec<u8>>{crate::retention::read_metadata_paced(path.as_ref(),&mut |_|{})}
#[derive(Clone)]
struct Entry {inode:Inode,owner:String,payload:bool,version:bool,directory:bool,cost:usize}
struct Group {paths:BTreeSet<PathBuf>,size:u64}
struct Scan {entries:crate::nofollow::ReadDir}
enum Report<'a>{All,Namespace(&'a str),None}
static NEXT_ID:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
struct Index {#[cfg(test)] injected_flags:Option<ReadFlags>,#[cfg(test)] updates:usize,instance:u64,capture_targets:BTreeMap<String,(u64,u64)>,user_bytes:u64,pending:Vec<Scan>,changes:BTreeSet<PathBuf>,queued_bytes:usize,root:PathBuf,custody:bool,limit:usize,byte_limit:usize,bytes:usize,identity:Inode,fd:rustix::fd::OwnedFd,watches:BTreeMap<i32,PathBuf>,watched:BTreeSet<PathBuf>,entries:BTreeMap<PathBuf,Entry>,inodes:BTreeMap<Inode,Group>,rows:BTreeMap<String,Usage>}
static CACHES:OnceLock<Mutex<BTreeMap<PathBuf,Index>>>=OnceLock::new();
fn metadata_owner(root:&Path,path:&Path,m:&fs::Metadata,custody:bool)->io::Result<(String,bool,bool)> {
    if custody {
        let relative=path.strip_prefix(root).map_err(bad)?.to_string_lossy();let mut owner="system".to_string();
        if m.is_file() && ["commits/","namespaces/","completed/"].iter().any(|p|relative.starts_with(p)){owner=record_namespace(&serde_json::from_slice(&read_bounded(path)?).map_err(bad)?).unwrap_or(owner);}
        else if let Some(rest)=relative.strip_prefix(".retained-v1/retirements/") {if let Some(id)=rest.split('/').next(){match read_bounded(root.join(format!(".retained-v1/retirements/{id}/record"))){Ok(bytes)=>owner=record_namespace(&serde_json::from_slice(&bytes).map_err(bad)?).unwrap_or(owner),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}}
        else if relative.starts_with("root-pins/") && m.is_file() && path.file_name().is_some_and(|n|n!="complete"){owner=namespace(&read_string(path)?);}
        else if relative.starts_with("clocks/") && m.is_file(){let retirement=crate::time_evidence::load(root,&read_string(path)?)?;owner=record_namespace(&serde_json::from_slice(&retirement.record).map_err(bad)?).unwrap_or(owner);}
        return Ok((owner,false,false));
    }
    let relative=path.strip_prefix(root).map_err(bad)?.to_string_lossy();let mut owner=namespace(&relative);let mut payload=false;
    if let Some(rest)=relative.strip_prefix(".retained-v1/names/").or_else(||relative.strip_prefix(".retained-v1/pins-by-name/")).or_else(||relative.strip_prefix(".retained-v1/delete-intents/")) {
        if let Some(key)=rest.split('/').next(){match read_string(root.join(format!(".retained-v1/names/{key}/name"))){Ok(name)=>owner=namespace(&name),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}
        payload=relative.starts_with(".retained-v1/names/") && m.is_file() && path.file_name().is_some_and(|n|n.len()==64);
    } else if relative.starts_with(".retained-v1/pins/") && m.is_file() {
        let pins:crate::retention::Pins=serde_json::from_slice(&read_bounded(path)?).map_err(bad)?;owner=namespace(&pins.name);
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
fn validate_notification(flags:ReadFlags,count:usize)->io::Result<()>{if count>MAX_EVENTS || flags.intersects(ReadFlags::QUEUE_OVERFLOW|ReadFlags::UNMOUNT|ReadFlags::IGNORED|ReadFlags::MOVE_SELF){return Err(bad("accounting notification gap; full reconciliation required"));}Ok(())}
impl Index {
    fn build(root:&Path,custody:bool,limit:usize,byte_limit:usize)->io::Result<Self>{
        let m=fs::metadata(root)?;
        let mut index=Self{#[cfg(test)] injected_flags:None,#[cfg(test)] updates:0,instance:NEXT_ID.fetch_add(1,std::sync::atomic::Ordering::Relaxed),capture_targets:BTreeMap::new(),user_bytes:0,pending:Vec::new(),changes:BTreeSet::new(),queued_bytes:0,root:root.into(),custody,limit,byte_limit,bytes:0,identity:(m.dev(),m.ino()),fd:inotify::init(CreateFlags::NONBLOCK|CreateFlags::CLOEXEC).map_err(io::Error::from)?,watches:BTreeMap::new(),watched:BTreeSet::new(),entries:BTreeMap::new(),inodes:BTreeMap::new(),rows:BTreeMap::new()};
        index.scan(root)?;match index.reconcile(){Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::WouldBlock=>(),Err(e)=>return Err(e)}Ok(index)
    }
    fn contribution(&self,inode:Inode)->Option<(String,bool,u64)>{
        let group=self.inodes.get(&inode)?;
        let entries=group.paths.iter().filter_map(|p|self.entries.get(p));
        let selected=entries.min_by_key(|e|(!e.payload,e.owner=="system",e.owner.as_str()))?;
        Some((selected.owner.clone(),selected.payload,group.size))
    }
    fn adjust(&mut self,contribution:Option<(String,bool,u64)>,add:bool)->io::Result<()> {
        if let Some((owner,payload,size))=contribution {if owner!="system"{self.user_bytes=if add{self.user_bytes.checked_add(size)}else{self.user_bytes.checked_sub(size)}.ok_or_else(||bad("aggregate accounting arithmetic mismatch"))?;}let row=self.rows.entry(owner).or_default();let value=if payload{&mut row.payload_bytes}else{&mut row.metadata_bytes};*value=if add{value.checked_add(size)}else{value.checked_sub(size)}.ok_or_else(||bad("accounting arithmetic mismatch"))?;}Ok(())
    }
    fn remove(&mut self,path:&Path)->io::Result<()> {
        self.touch_capture(path)?;
        let Some(old)=self.entries.get(path).cloned()else{return Ok(())};self.adjust(self.contribution(old.inode),false)?;
        self.entries.remove(path);self.bytes=self.bytes.checked_sub(old.cost).ok_or_else(||bad("accounting memory charge mismatch"))?;let group=self.inodes.get_mut(&old.inode).unwrap();group.paths.remove(path);if group.paths.is_empty(){self.inodes.remove(&old.inode);}
        if old.version {let count=&mut self.rows.entry(old.owner).or_default().retained_versions;*count=count.checked_sub(1).ok_or_else(||bad("version accounting underflow"))?;}
        self.adjust(self.contribution(old.inode),true)
    }
    fn touch_capture(&mut self,path:&Path)->io::Result<()>{
        if path.starts_with(self.root.join(".retained-v1/names")){if let Some(name)=path.file_name().and_then(|name|name.to_str()){if let Some((_,epoch))=self.capture_targets.get_mut(name){*epoch=epoch.checked_add(1).ok_or_else(||bad("capture generation exhausted"))?;}}}Ok(())
    }
    fn update(&mut self,path:&Path,m:&fs::Metadata)->io::Result<()> {
        #[cfg(test)] {self.updates+=1;}
        self.touch_capture(path)?;
        self.remove(path)?;if self.entries.len()>=self.limit{return Err(bad("accounting entry budget exhausted (100000); capacity admission held"));}
        let inode=(m.dev(),m.ino());
        // gone between its stat and this read (a staged write renamed away): its
        // removal is already queued, so it is not counted
        let(owner,payload,version)=match metadata_owner(&self.root,path,m,self.custody){Ok(v)=>v,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e)};
        let cost=768usize.saturating_add(path.as_os_str().len().saturating_mul(4)).saturating_add(owner.len().saturating_mul(2));
        if cost>self.byte_limit.saturating_sub(self.bytes.saturating_add(self.queued_bytes)){return Err(bad("accounting entry budget exhausted (resident byte allowance); capacity admission held"));}
        self.bytes+=cost;
        self.adjust(self.contribution(inode),false)?;
        self.entries.insert(path.into(),Entry{inode,owner:owner.clone(),payload,version,directory:m.is_dir(),cost});let group=self.inodes.entry(inode).or_insert_with(||Group{paths:BTreeSet::new(),size:m.len()});group.size=m.len();group.paths.insert(path.into());
        if version {self.rows.entry(owner).or_default().retained_versions+=1;}
        self.adjust(self.contribution(inode),true)
    }
    fn scan(&mut self,path:&Path)->io::Result<()> {
        let m=match fs::symlink_metadata(path){Ok(m)=>m,Err(e) if e.kind()==io::ErrorKind::NotFound=>return self.remove_tree(path),Err(e)=>return Err(e)};
        if m.file_type().is_symlink(){return Err(bad("symlink in authoritative accounting"));}
        if m.is_dir() && !self.watched.contains(path) {
            // Establish the watch before enumerating children: changes during
            // initial reconciliation must be observed, not lost in a gap.
            let flags=WatchFlags::CREATE|WatchFlags::DELETE|WatchFlags::MOVED_FROM|WatchFlags::MOVED_TO|WatchFlags::MODIFY|WatchFlags::ATTRIB|WatchFlags::DELETE_SELF|WatchFlags::MOVE_SELF|WatchFlags::ONLYDIR|WatchFlags::DONT_FOLLOW;
            let wd=inotify::add_watch(&self.fd,path,flags).map_err(io::Error::from)?;self.watches.insert(wd,path.into());self.watched.insert(path.into());
        }
        self.update(path,&m)?;
        if m.is_dir(){if self.pending.len()>=64{return Err(bad("accounting directory depth exceeds 64"));}self.pending.push(Scan{entries:crate::nofollow::read_dir(path)?});}
        Ok(())
    }
    fn remove_tree(&mut self,path:&Path)->io::Result<()> {
        let keys:Vec<_>=self.entries.range(path.to_path_buf()..).take_while(|(p,_)|p.starts_with(path)) .map(|(p,_)|p.clone()).take(257).collect();
        if keys.len()>256{return Err(bad("removed accounting subtree requires bounded rebuild"));}
        for p in keys{self.remove(&p)?;}Ok(())
    }
    fn events(&mut self)->io::Result<BTreeSet<PathBuf>> {
        #[cfg(test)] if let Some(flags)=self.injected_flags.take(){validate_notification(flags,0)?;}
        let mut changed=BTreeSet::new();let mut changed_bytes=0usize;let mut buffer=[MaybeUninit::uninit();65536];let mut reader=inotify::Reader::new(&self.fd,&mut buffer);let mut count=0;
        loop {
            let event=match reader.next(){Ok(v)=>v,Err(rustix::io::Errno::AGAIN)=>break,Err(e)=>return Err(io::Error::from(e))};count+=1;
            validate_notification(event.events(),count)?;
            let parent=self.watches.get(&event.wd()).ok_or_else(||bad("unknown accounting watch"))?;
            if changed.insert(parent.clone()){changed_bytes+=parent.as_os_str().len()+64;}
            if let Some(name)=event.file_name(){let path=parent.join(std::ffi::OsStr::from_bytes(name.to_bytes()));let cost=path.as_os_str().len()+64;if changed.insert(path){changed_bytes+=cost;}}
            if changed_bytes>4*1024*1024{return Err(bad("accounting notification byte budget exceeded"));}
        }Ok(changed)
    }
    fn enqueue(&mut self,changed:BTreeSet<PathBuf>)->io::Result<()> {
        self.changes.extend(changed);
        let bytes=self.changes.iter().map(|p|p.as_os_str().len()+64).sum::<usize>();
        if bytes>4*1024*1024 || bytes>self.byte_limit.saturating_sub(self.bytes){return Err(bad("accounting event backlog exceeds resident byte budget; full reconciliation required"));}self.queued_bytes=bytes;Ok(())
    }
    fn reconcile(&mut self)->io::Result<()> {
        let changed=self.events()?;self.enqueue(changed)?;
        let deadline=std::time::Instant::now()+std::time::Duration::from_millis(25);let mut work=0usize;
        // every slice advances at least one entry, even if the thread was descheduled past its deadline
        while work<256 && (work==0 || std::time::Instant::now()<deadline) {
            if let Some(scan)=self.pending.last_mut(){
                match scan.entries.next(){Some(entry)=>{let path=entry?.path();self.scan(&path)?;work+=1;},None=>{self.pending.pop();}}
                continue;
            }
            let Some(path)=self.changes.pop_first()else{return Ok(())};self.queued_bytes=self.queued_bytes.saturating_sub(path.as_os_str().len()+64);work+=1;
            match fs::symlink_metadata(&path){
                Ok(m) if m.is_dir() && !self.watched.contains(&path)=>self.scan(&path)?,
                Ok(m)=>{if m.file_type().is_symlink(){return Err(bad("symlink in accounting"));}self.update(&path,&m)?;
                    if path.file_name().is_some_and(|n|n=="name"||n=="record"||n=="namespace") {if let Some(parent)=path.parent(){
                        // Scope files are small directories. Enumerate them in
                        // the same resumable scanner, never a hidden full walk.
                        if self.pending.len()>=64{return Err(bad("accounting directory depth exceeds 64"));}
                        self.pending.push(Scan{entries:crate::nofollow::read_dir(parent)?});
                    }}
                },
                Err(e) if e.kind()==io::ErrorKind::NotFound=>self.remove_tree(&path)?,Err(e)=>return Err(e),
            }
        }
        if self.pending.is_empty() && self.changes.is_empty(){Ok(())}else{Err(io::Error::new(io::ErrorKind::WouldBlock,"accounting reconciliation pending (256-entry / 25 ms slice)"))}
    }

}
pub(crate) fn usage(store:&DirStore)->io::Result<BTreeMap<String,Usage>> {usage_root(store.root(),false)}
pub(crate) fn usage_root(root:&Path,custody:bool)->io::Result<BTreeMap<String,Usage>> {with_index(root,custody,Report::All,|_|()).map(|(rows,_)|rows)}
fn with_index<R>(root:&Path,custody:bool,report:Report<'_>,query:impl FnOnce(&Index)->R)->io::Result<(BTreeMap<String,Usage>,R)> {
    let mut caches=CACHES.get_or_init(||Mutex::new(BTreeMap::new())).lock().unwrap_or_else(|e|e.into_inner());
    let m=fs::metadata(root)?;if caches.get(root).is_some_and(|i|i.identity!=(m.dev(),m.ino())){caches.remove(root);}
    let (ram,cgroup)=crate::retention_rpc::memory_limits();
    let byte_budget=(ram/32).min(cgroup.map_or(u64::MAX,|limit|limit/8)).min(MAX_CACHE_BYTES as u64) as usize;
    let bytes_elsewhere=caches.iter().filter(|(key,_)|key.as_path()!=root).map(|(_,i)|i.bytes+i.queued_bytes).sum::<usize>();
    let occupied_elsewhere=caches.iter().filter(|(key,_)|key.as_path()!=root).map(|(_,i)|i.entries.len()).sum::<usize>();
    if let Some(index)=caches.get_mut(root){index.limit=MAX_ENTRIES.saturating_sub(occupied_elsewhere);index.byte_limit=byte_budget.saturating_sub(bytes_elsewhere);if let Err(error)=index.reconcile(){if error.kind()!=io::ErrorKind::WouldBlock{caches.remove(root);}return Err(error);}}
    if !caches.contains_key(root){
        // Reclaim only abandoned roots, never evict active disks into repeated
        // cold scans. Capacity is explicit when the shared budget is full.
        caches.retain(|path,index|fs::metadata(path).is_ok_and(|m|(m.dev(),m.ino())==index.identity));
        if caches.len()>=MAX_CACHES{return Err(bad("accounting active-root capacity exhausted (32); admission held"));}
        let available=MAX_ENTRIES.saturating_sub(caches.values().map(|i|i.entries.len()).sum::<usize>());
        let available_bytes=byte_budget.saturating_sub(caches.values().map(|i|i.bytes+i.queued_bytes).sum::<usize>());
        let index=Index::build(root,custody,available,available_bytes)?;caches.insert(root.into(),index);
    }
    if !caches.get(root).unwrap().pending.is_empty() || !caches.get(root).unwrap().changes.is_empty(){return Err(io::Error::new(io::ErrorKind::WouldBlock,"accounting initial reconciliation pending"));}
    let result=match report {
        Report::All=>attribute_index(root,caches.get(root).unwrap().rows.clone())?,
        Report::Namespace(namespace)=>{
            let mut row=caches.get(root).unwrap().rows.get(namespace).cloned().unwrap_or_default();
            for file in index_files(root){if file.exists(){let index=crate::reference_index::ReferenceIndex::open(&file,false)?;let(weight,total,_)=index.ownership_share(namespace)?;if total>0{row.metadata_bytes+=((index_size(&file)? as u128)*(weight as u128)/(total as u128)) as u64;}}}
            BTreeMap::from([(namespace.to_string(),row)])
        },Report::None=>BTreeMap::new(),
    };
    let queried=query(caches.get(root).unwrap());
    // Recheck the queue immediately before exposing totals. The normal disk
    // admission lock serializes publishers; root-side deltas are also watched.
    match caches.get_mut(root).unwrap().events(){Ok(events) if events.is_empty()=>(),Ok(events)=>{if let Err(error)=caches.get_mut(root).unwrap().enqueue(events){caches.remove(root);return Err(error);}return Err(io::Error::new(io::ErrorKind::WouldBlock,"accounting changed before capacity decision"));},Err(error)=>{caches.remove(root);return Err(error);}}
    Ok((result,queried))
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
    for path in index_files(root){if path.exists(){let index=crate::reference_index::ReferenceIndex::open(&path,false)?;let(system,total,_)=index.ownership_share("system")?;if total>0{let physical=index_size(&path)?;let shared=((physical as u128)*(total.saturating_sub(system) as u128)/(total as u128)) as u64;bytes=bytes.checked_add(shared).ok_or_else(||bad("index aggregate charge overflow"))?;}}}
    Ok(bytes)
}

fn index_files(root:&Path)->[PathBuf;2]{[crate::reference_index::path(root),root.join(".retained-v1/reference-index.next.sqlite")]}
fn index_size(path:&Path)->io::Result<u64>{let mut bytes=fs::metadata(path)?.len();let journal=path.with_file_name(format!("{}-journal",path.file_name().unwrap().to_string_lossy()));if let Ok(metadata)=fs::metadata(journal){bytes=bytes.checked_add(metadata.len()).ok_or_else(||bad("index size overflow"))?;}Ok(bytes)}
fn attribute_index(root:&Path,mut rows:BTreeMap<String,Usage>)->io::Result<BTreeMap<String,Usage>> {
    for path in index_files(root){if !path.exists(){continue;}
        let index=crate::reference_index::ReferenceIndex::open(&path,false)?;let owners=index.ownership()?;
        let total=owners.values().try_fold(0u64,|sum,n|sum.checked_add(*n)).ok_or_else(||bad("reference index ownership overflow"))?;
        if total==0{continue;}let physical=index_size(&path)?;let mut attributed=0u64;
        for (owner,weight) in owners {if owner=="system"{continue;}let bytes=((physical as u128)*(weight as u128)/(total as u128)) as u64;rows.entry(owner).or_default().metadata_bytes+=bytes;attributed+=bytes;}
        let system=&mut rows.entry("system".into()).or_default().metadata_bytes;*system=system.checked_sub(attributed).ok_or_else(||io::Error::new(io::ErrorKind::WouldBlock,"reference index changed during accounting; retry"))?;
    }Ok(rows)
}

pub(crate) fn list_page(store:&DirStore,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>> {when_reconciled(store.root(),||list_page_slice(store,prefix,after,limit))}
fn list_page_slice(store:&DirStore,prefix:&str,after:&str,limit:usize)->io::Result<Vec<String>> {
    with_index(store.root(),false,Report::None,|index|{
        let base=store.root().join(prefix);let cursor=store.root().join(after);let start=base.clone().max(cursor.clone());let mut out=Vec::new();
        for (path,entry) in index.entries.range(start..) {
            if !path.starts_with(&base){break;}
            if path<=&cursor || entry.directory || path.starts_with(store.root().join(".retained-v1")){continue;}
            if let Ok(relative)=path.strip_prefix(store.root()){out.push(relative.to_string_lossy().into_owned());}
            if out.len()==limit{break;}
        }out
    }).map(|(_,page)|page)
}

/// Per-digest kernel-observed capture generation. New directories are watched
/// before scanning, and discovery of a matching fallback alias advances its
/// target token. Unrelated writes cannot starve an ongoing canonical sweep.
pub(crate) fn capture_epoch(root:&Path,digest:&str)->io::Result<(u64,u64,u64)>{
    let (_,found)=with_index(root,false,Report::None,|index|index.capture_targets.get(digest).map(|(id,epoch)|(index.instance,*id,*epoch)))?;
    if let Some(found)=found{return Ok(found);}
    let mut caches=CACHES.get().unwrap().lock().unwrap_or_else(|e|e.into_inner());let index=caches.get_mut(root).ok_or_else(||io::Error::new(io::ErrorKind::WouldBlock,"capture observer rebuilding"))?;
    if index.capture_targets.len()>=64{let oldest=index.capture_targets.iter().min_by_key(|(_,value)|value.0).map(|(name,_)|name.clone()).unwrap();index.capture_targets.remove(&oldest);}
    let (id,epoch)=*index.capture_targets.entry(digest.to_string()).or_insert_with(||(NEXT_ID.fetch_add(1,std::sync::atomic::Ordering::Relaxed),0));Ok((index.instance,id,epoch))
}

#[cfg(test)]
pub(crate) fn inject_queue_overflow(root:&Path){CACHES.get().unwrap().lock().unwrap_or_else(|e|e.into_inner()).get_mut(root).unwrap().injected_flags=Some(ReadFlags::QUEUE_OVERFLOW);}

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
        fs::write(dir.path().join("o/a/late"),b"more").unwrap();
        assert!(user_bytes(&store).unwrap()>=8004);
        fs::write(dir.path().join("o/a/later"),b"more").unwrap();
        assert!(list_page(&store,"o/a/","o/a/k",1024).unwrap().iter().any(|n|n=="o/a/later"),"a listing waits for the same slices");
    }
    // this thread's CPU time in clock ticks (utime + stime)
    fn thread_cpu()->u64{let stat=fs::read_to_string("/proc/thread-self/stat").unwrap();let fields:Vec<&str>=stat.rsplit_once(')').unwrap().1.split_whitespace().collect();fields[11].parse::<u64>().unwrap()+fields[12].parse::<u64>().unwrap()}
    fn cold_store(entries:usize)->(tempfile::TempDir,DirStore){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("o/a")).unwrap();for i in 0..entries{fs::write(dir.path().join(format!("o/a/file-{i:05}")),b"data").unwrap();}
        (dir,store)
    }
    // a custody journal file removed between its stat and its read dropped the whole cache
    #[test]
    fn a_file_gone_before_its_owner_is_read_is_not_an_error(){
        let dir=tempfile::tempdir().unwrap();let root=dir.path();fs::create_dir_all(root.join("commits")).unwrap();
        fs::write(root.join("commits/x"),br#"{"name":"o/a/recovery/commits/x"}"#).unwrap();
        let mut index=Index::build(root,true,1000,1<<20).unwrap();while index.reconcile().is_err(){}
        let m=fs::metadata(root.join("commits/x")).unwrap();fs::remove_file(root.join("commits/x")).unwrap();
        index.update(&root.join("commits/x"),&m).unwrap();
        assert!(!index.entries.contains_key(&root.join("commits/x")));
    }
    // review: N concurrent listings during reconciliation must not spin
    #[test]
    fn concurrent_waiters_take_turns_instead_of_spinning(){
        let (_one,alone)=cold_store(6000);
        let before=thread_cpu();assert_eq!(list_page(&alone,"o/a/","",8).unwrap().len(),8);let single=thread_cpu()-before;
        let (_many,shared)=cold_store(6000);let start=std::time::Instant::now();
        let spent:u64=std::thread::scope(|s|{
            let handles:Vec<_>=(0..16).map(|_|s.spawn(||{let before=thread_cpu();assert_eq!(list_page(&shared,"o/a/","",8).unwrap().len(),8);thread_cpu()-before})).collect();
            handles.into_iter().map(|h|h.join().unwrap()).sum()
        });
        assert!(start.elapsed()<ADMISSION_WAIT*2,"waiters finished in {:?}",start.elapsed());
        assert!(spent<=single*3+16,"16 waiters spent {spent} ticks; one alone spent {single}");
    }
    // audit-retention-hardware P1: write admission rescanned the whole store for every write
    #[test]
    fn admission_after_a_small_write_does_not_rescan_history(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        for i in 0..40{store.put(&format!("o/a/version-{i}"),format!("history {i}").as_bytes()).unwrap();store.put(&format!("o/a/version-{i}"),b"replaced").unwrap();}
        for i in 0..600{fs::write(dir.path().join(format!("o/a/file-{i}")),b"data").unwrap();}
        let ready=|store:&DirStore|{for _ in 0..200{match usage_namespace(store,"o/a"){Ok(row)=>return row,Err(e)=>assert_eq!(e.kind(),io::ErrorKind::WouldBlock)}}panic!("accounting never became ready")};
        ready(&store);
        let updates=||CACHES.get().unwrap().lock().unwrap().get(store.root()).unwrap().updates;
        let before=updates();
        store.put("o/a/new","small".as_bytes()).unwrap();let row=ready(&store);
        assert!(updates()-before<64,"one small write re-examined {} accounting entries",updates()-before);
        assert_eq!(accounted(&usage(&store).unwrap()),actual_bytes(dir.path()));
        assert!(row.payload_bytes>0);
    }
    #[test]
    fn incremental_accounting_matches_inode_walk_after_alias_replacement_and_removal(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();
        store.put("o/a/pieces/one",&[1;1024]).unwrap();let first=usage(&store).unwrap();assert_eq!(first["o/a"].payload_bytes,1024);assert_eq!(accounted(&first),actual_bytes(dir.path()));
        store.put("o/b/pieces/two",&[1;1024]).unwrap();let next=usage(&store).unwrap();assert_eq!(next.values().map(|r|r.payload_bytes).sum::<u64>(),1024);assert_eq!(accounted(&next),actual_bytes(dir.path()));
        fs::write(dir.path().join("scratch"),[4;333]).unwrap();fs::rename(dir.path().join("scratch"),dir.path().join("renamed")).unwrap();let next=usage(&store).unwrap();assert_eq!(accounted(&next),actual_bytes(dir.path()));
        fs::remove_file(dir.path().join("renamed")).unwrap();assert_eq!(accounted(&usage(&store).unwrap()),actual_bytes(dir.path()));
        store.put("o/a/pieces/one",&[3;2048]).unwrap();assert_eq!(accounted(&usage(&store).unwrap()),actual_bytes(dir.path()));
    }
    #[test]
    fn lost_watch_fails_closed_then_reconstructs_from_authoritative_files(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();store.put("o/a/pieces/one",b"old").unwrap();usage(&store).unwrap();
        let mut index=Index::build(dir.path(),false,MAX_ENTRIES,MAX_CACHE_BYTES).unwrap();let wd=*index.watches.keys().next().unwrap();inotify::remove_watch(&index.fd,wd).unwrap();
        fs::write(dir.path().join("external"),[8;777]).unwrap();assert!(index.reconcile().is_err());
        let rebuilt=Index::build(dir.path(),false,MAX_ENTRIES,MAX_CACHE_BYTES).unwrap();assert_eq!(accounted(&rebuilt.rows),actual_bytes(dir.path()));
    }
    #[test]
    fn new_subdirectory_is_watched_before_subsequent_changes(){
        let dir=tempfile::tempdir().unwrap();let store=DirStore::create_local(dir.path()).unwrap();usage(&store).unwrap();
        fs::create_dir_all(dir.path().join("external/deep")).unwrap();fs::write(dir.path().join("external/deep/file"),[2;23]).unwrap();assert_eq!(accounted(&usage(&store).unwrap()),actual_bytes(dir.path()));
        fs::write(dir.path().join("external/deep/file"),[2;99]).unwrap();assert_eq!(accounted(&usage(&store).unwrap()),actual_bytes(dir.path()));
        fs::remove_dir_all(dir.path().join("external")).unwrap();assert!(usage(&store).is_err());assert_eq!(accounted(&usage(&store).unwrap()),actual_bytes(dir.path()));
    }
}
