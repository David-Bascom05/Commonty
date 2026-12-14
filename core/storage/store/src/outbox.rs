//! Durable encrypted source chunks for resumable uploads. Publication of the
//! small sealed intent is the caller's final step; unpublished sources are reclaimed in bounded indexed passes.
use crate::{Error,keys::{DeviceKey,seal_to}};
use std::{fs,io::Read,path::{Path,PathBuf}};
use serde::{Serialize,Deserialize};
use zeroize::Zeroizing;
pub const CHUNK:usize=1024*1024;
const HEADER:usize=52;
#[derive(Clone,Serialize,Deserialize)]
pub struct Source {pub id:[u8;32],pub bytes:u64,pub chunks:u64,pub chain:[u8;32]}
pub struct Staged {source:Source,path:PathBuf,_lock:fs::File}
impl Staged {
    pub fn source(&self)->&Source{&self.source}
    pub fn keep(self){}
}

fn index(base:&Path)->Result<rusqlite::Connection,Error>{
    let db=rusqlite::Connection::open(base.join("sources.sqlite")).map_err(sql_error)?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA cache_size=-256; PRAGMA temp_store=FILE; PRAGMA max_page_count=4096; CREATE TABLE IF NOT EXISTS sources(id TEXT PRIMARY KEY); CREATE TABLE IF NOT EXISTS intents(name TEXT PRIMARY KEY); CREATE TABLE IF NOT EXISTS upload_cursor(id INTEGER PRIMARY KEY CHECK(id=1), after TEXT NOT NULL); CREATE TABLE IF NOT EXISTS cursor(id INTEGER PRIMARY KEY CHECK(id=1), after TEXT NOT NULL);").map_err(sql_error)?;Ok(db)
}
fn sql_error(error:rusqlite::Error)->Error{Error::Refused(format!("queued source index: {error}"))}
fn lock(base:&Path,wait:bool)->Result<Option<fs::File>,Error>{
    fs::create_dir_all(base)?;let file=fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(base.join("staging.lock"))?;
    if wait{return crate::boxes::exclusive_file_lock(file).map(Some).map_err(Error::from);}
    #[cfg(unix)] {match rustix::fs::flock(&file,rustix::fs::FlockOperation::NonBlockingLockExclusive){Ok(())=>Ok(Some(file)),Err(error) if error==rustix::io::Errno::WOULDBLOCK=>Ok(None),Err(error)=>Err(std::io::Error::from(error).into())}}
    // Win32 LockFile fails immediately on an existing lock; unlike a
    // waiting LockFileEx request, it never waits for that byte range.
    #[cfg(windows)] {match crate::boxes::exclusive_file_lock(file){Ok(file)=>Ok(Some(file)),Err(error) if error.raw_os_error()==Some(33)=>Ok(None),Err(error)=>Err(error.into())}}
}
/// Reclaim one indexed orphan, at most 32 chunk files. No age or wall-clock
/// claim is used. The publication lock excludes active staging and root writes.
type Validate<'a>=&'a mut dyn FnMut(&Path,[u8;32])->Result<(),Error>;
pub fn reclaim(base:&Path,intents:&Path,validate:Validate)->Result<usize,Error>{
    use rusqlite::OptionalExtension;
    let Some(_lock)=lock(base,false)?else{return Ok(0);};let db=index(base)?;
    let after:String=db.query_row("SELECT after FROM cursor WHERE id=1",[],|row|row.get(0)).optional().map_err(sql_error)?.unwrap_or_default();
    let selected:Option<String>=db.query_row("SELECT id FROM sources WHERE id>?1 ORDER BY id LIMIT 1",[&after],|row|row.get(0)).optional().map_err(sql_error)?;
    let selected=match selected{Some(id)=>Some(id),None=>db.query_row("SELECT id FROM sources ORDER BY id LIMIT 1",[],|row|row.get(0)).optional().map_err(sql_error)?};
    let Some(id)=selected else{return Ok(0);};
    let key:[u8;32]=hex::decode(&id).map_err(|_|Error::Corrupt("queued source index"))?.try_into().map_err(|_|Error::Corrupt("queued source index"))?;
    let intent=intents.join(format!("{id}.stream"));
    match fs::symlink_metadata(&intent){
        Ok(_)=>{
            db.execute("INSERT INTO cursor(id,after) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET after=excluded.after",[&id]).map_err(sql_error)?;
            validate(&intent,key)?;return Ok(0);
        },
        Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{},
        Err(error)=>return Err(error.into()),
    }
    let path=base.join(&id);let mut removed=0;
    match fs::read_dir(&path){
        Ok(entries)=>for entry in entries.take(32){let entry=entry?;
            if entry.file_type()?.is_dir(){
                // atomic_write's temporary directory has at most one unfinished
                // bounded chunk; remove only a bounded batch even after a crash.
                for child in fs::read_dir(entry.path())?.take(32-removed){fs::remove_file(child?.path())?;removed+=1;}
                if fs::read_dir(entry.path())?.next().is_none(){fs::remove_dir(entry.path())?;}
            }else{fs::remove_file(entry.path())?;removed+=1;}
            if removed>=32{break;}
        },
        Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{},
        Err(error)=>return Err(error.into()),
    }
    let empty=match fs::read_dir(&path){Ok(mut entries)=>entries.next().is_none(),Err(error) if error.kind()==std::io::ErrorKind::NotFound=>true,Err(error)=>return Err(error.into())};
    if empty {
        match fs::remove_dir(&path){Ok(())=>{},Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{},Err(error)=>return Err(error.into())}
        crate::retention::sync_parents(base,base)?;
        db.execute("DELETE FROM sources WHERE id=?1",[&id]).map_err(sql_error)?;
        db.execute("DELETE FROM intents WHERE name=?1",[format!("{id}.stream")]).map_err(sql_error)?;
        db.execute("INSERT INTO cursor(id,after) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET after=excluded.after",[&id]).map_err(sql_error)?;
    }
    crate::retention::sync_parents(base,base)?;Ok(removed)
}
/// Rebuild the index once per app start from the files themselves: the
/// staged source directories and the queued intents are authoritative, the
/// SQLite index is a disposable cache of their names and the upload cursor,
/// never consulted to decide that something may be deleted.
pub fn discover_legacy(base:&Path,intents:&Path)->Result<bool,Error>{
    let Some(_lock)=lock(base,false)?else{return Ok(false);};
    for suffix in ["","-wal","-shm","-journal"]{match fs::remove_file(base.join(format!("sources.sqlite{suffix}"))){Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.into())}}
    let db=index(base)?;
    db.execute_batch("BEGIN IMMEDIATE").map_err(sql_error)?;let mut batch=0;
    let commit=|db:&rusqlite::Connection,batch:&mut usize|->Result<(),Error>{*batch+=1;if *batch==128{db.execute_batch("COMMIT; BEGIN IMMEDIATE").map_err(sql_error)?;*batch=0;}Ok(())};
    for entry in fs::read_dir(base)? {let entry=entry?;if !entry.file_type()?.is_dir(){continue;}let Some(name)=entry.file_name().to_str().map(str::to_owned)else{continue;};
        if name.len()==64 && name.bytes().all(|b|b.is_ascii_hexdigit()) {db.execute("INSERT OR IGNORE INTO sources(id) VALUES(?1)",[name]).map_err(sql_error)?;commit(&db,&mut batch)?;}
    }
    match fs::read_dir(intents){
        Ok(entries)=>for entry in entries {let entry=entry?;if !entry.file_type()?.is_file(){continue;}let Some(name)=entry.file_name().to_str().map(str::to_owned)else{continue;};
            if (name.ends_with(".sealed")||name.ends_with(".stream")) && name.len()<=255 {db.execute("INSERT OR IGNORE INTO intents(name) VALUES(?1)",[name]).map_err(sql_error)?;commit(&db,&mut batch)?;}
        },
        Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{},
        Err(error)=>return Err(error.into()),
    }
    db.execute_batch("COMMIT").map_err(sql_error)?;Ok(true)
}
/// At most 32 indexed candidate lookups, never a whole directory scan.
pub fn next_intent(base:&Path,intents:&Path)->Result<Option<PathBuf>,Error>{
    use rusqlite::OptionalExtension;
    let Some(_lock)=lock(base,false)?else{return Ok(None);};let db=index(base)?;
    let mut seen=std::collections::BTreeSet::new();
    for _ in 0..32 {
        let after:String=db.query_row("SELECT after FROM upload_cursor WHERE id=1",[],|row|row.get(0)).optional().map_err(sql_error)?.unwrap_or_default();
        let next:Option<String>=db.query_row("SELECT name FROM intents WHERE name>?1 ORDER BY name LIMIT 1",[&after],|row|row.get(0)).optional().map_err(sql_error)?;
        let next=match next {Some(name)=>Some(name),None=>db.query_row("SELECT name FROM intents ORDER BY name LIMIT 1",[],|row|row.get(0)).optional().map_err(sql_error)?};
        let Some(name)=next else{return Ok(None);};if !seen.insert(name.clone()){return Ok(None);}
        if name.contains('/') || name.contains('\\') || name.len()>255{return Err(Error::Corrupt("queued intent index"));}
        db.execute("INSERT INTO upload_cursor(id,after) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET after=excluded.after",[&name]).map_err(sql_error)?;
        let path=intents.join(&name);
        match fs::symlink_metadata(&path){Ok(meta) if meta.is_file()=>return Ok(Some(path)),Ok(_)=>return Err(Error::Corrupt("queued intent is not a file")),Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{db.execute("DELETE FROM intents WHERE name=?1",[&name]).map_err(sql_error)?;},Err(error)=>return Err(error.into())}
    }Ok(None)
}
/// A durable remote commit permits dropping the queued intent. Its unlink is
/// flushed before background reclamation may remove the encrypted source.
pub fn acknowledge(base:&Path,intent:&Path)->Result<(),Error>{
    let Some(_lock)=lock(base,false)?else{return Err(Error::Refused("queued source publication is busy; acknowledgement remains pending".into()));};
    fs::remove_file(intent)?;if let Some(parent)=intent.parent(){crate::retention::sync_parents(parent,parent)?;}Ok(())
}
pub fn extend_chain(previous:&[u8;32],plain:&[u8])->[u8;32]{
    let mut hash=blake3::Hasher::new();hash.update(b"commonty queued source chunk v1\0");hash.update(previous);hash.update(blake3::hash(plain).as_bytes());*hash.finalize().as_bytes()
}
pub fn stage(base:&Path,id:[u8;32],public:&[u8;32],input:&mut dyn Read)->Result<Staged,Error>{
    let lock=lock(base,true)?.ok_or(Error::Corrupt("queued staging lock"))?;
    let db=index(base)?;
    db.execute_batch("BEGIN IMMEDIATE").map_err(sql_error)?;
    db.execute("INSERT INTO sources(id) VALUES(?1)",[hex::encode(id)]).map_err(sql_error)?;
    db.execute("INSERT INTO intents(name) VALUES(?1)",[format!("{}.stream",hex::encode(id))]).map_err(sql_error)?;
    db.execute_batch("COMMIT").map_err(sql_error)?;
    crate::retention::sync_parents(base.parent().unwrap_or(base),base)?;
    let path=base.join(hex::encode(id));
    let mut builder=fs::DirBuilder::new();
    #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
    builder.create(&path)?;
    let mut staged=Staged{source:Source{id,bytes:0,chunks:0,chain:[0;32]},path,_lock:lock};
    let mut chunk=Zeroizing::new(vec![0;CHUNK]);
    loop {
        let mut used=0;
        while used<CHUNK {match input.read(&mut chunk[used..]){Ok(0)=>break,Ok(n)=>used+=n,Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(e)=>return Err(e.into())}}
        if used==0{break;}
        let mut frame=Zeroizing::new(Vec::with_capacity(HEADER+used));frame.extend(b"CTYOUT01");frame.extend(id);frame.extend(staged.source.chunks.to_be_bytes());frame.extend((used as u32).to_be_bytes());frame.extend(&chunk[..used]);
        let sealed=seal_to(public,&frame)?;
        let (free,_)=crate::boxes::disk_space(&staged.path)?;
        if free.saturating_sub(sealed.len() as u64)<256<<20{return Err(Error::Refused("queued upload preserves 256 MiB free disk space".into()));}
        crate::boxes::atomic_write(&staged.path,&format!("{:016x}.sealed",staged.source.chunks),&sealed,None)?;
        staged.source.chain=extend_chain(&staged.source.chain,&chunk[..used]);
        staged.source.bytes=staged.source.bytes.checked_add(used as u64).ok_or(Error::Corrupt("queued upload size overflow"))?;staged.source.chunks+=1;
        if used<CHUNK{break;}
    }
    crate::retention::sync_parents(base.parent().unwrap_or(base),&staged.path)?;
    Ok(staged)
}
pub fn read_chunk(base:&Path,source:&Source,index:u64,device:&dyn DeviceKey)->Result<Zeroizing<Vec<u8>>,Error>{
    if source.chunks!=source.bytes.div_ceil(CHUNK as u64) || index>=source.chunks{return Err(Error::Corrupt("queued upload chunk index"));}
    let mut sealed=Vec::new();fs::File::open(base.join(hex::encode(source.id)).join(format!("{index:016x}.sealed")))?.take((CHUNK+4096) as u64).read_to_end(&mut sealed)?;
    if sealed.len()>=CHUNK+4096{return Err(Error::Refused("queued upload chunk exceeds read budget".into()));}
    let mut frame=Zeroizing::new(device.unseal(&sealed)?);
    let want=(source.bytes-index*CHUNK as u64).min(CHUNK as u64) as usize;
    if frame.len()!=HEADER+want || &frame[..8]!=b"CTYOUT01" || frame[8..40]!=source.id || frame[40..48]!=index.to_be_bytes() || frame[48..52]!=(want as u32).to_be_bytes(){return Err(Error::Corrupt("queued upload source binding"));}
    frame.drain(..HEADER);Ok(frame)
}
#[cfg(test)]fn remove(base:&Path,source:&Source)->Result<(),Error>{let _lock=lock(base,true)?;fs::remove_dir_all(base.join(hex::encode(source.id)))?;index(base)?.execute("DELETE FROM sources WHERE id=?1",[hex::encode(source.id)]).map_err(sql_error)?;crate::retention::sync_parents(base,base)?;Ok(())}
#[cfg(test)]mod tests{
    use super::*;use crate::keys::FileDeviceKey;
    #[test]fn encrypted_outbox_streams_bounded_chunks_binds_order_and_cleans_unpublished_data(){
        let dir=tempfile::tempdir().unwrap();let device=FileDeviceKey::from_secret([41;32]);let data=vec![19;CHUNK*3+17];
        let staged=stage(dir.path(),[42;32],&device.seal_public(),&mut std::io::Cursor::new(&data)).unwrap();let source=staged.source().clone();assert_eq!(source.chunks,4);
        let mut chain=[0;32];for index in 0..source.chunks{let plain=read_chunk(dir.path(),&source,index,&device).unwrap();assert!(plain.len()<=CHUNK);chain=extend_chain(&chain,&plain);assert_eq!(plain.as_slice(),&data[index as usize*CHUNK..((index as usize+1)*CHUNK).min(data.len())]);}assert_eq!(chain,source.chain);
        let path=dir.path().join(hex::encode(source.id));std::fs::copy(path.join("0000000000000000.sealed"),path.join("0000000000000001.sealed")).unwrap();assert!(read_chunk(dir.path(),&source,1,&device).is_err());
        drop(staged);assert!(path.exists());reclaim(dir.path(),&dir.path().join("intents"),&mut |_,_|Ok(())).unwrap();assert!(!path.exists());
        let staged=stage(dir.path(),[43;32],&device.seal_public(),&mut std::io::Cursor::new(&data[..17])).unwrap();let source=staged.source().clone();staged.keep();assert_eq!(read_chunk(dir.path(),&source,0,&device).unwrap().len(),17);remove(dir.path(),&source).unwrap();
    }
    #[test]fn orphan_reclamation_respects_publication_lock_and_bounds_deletion(){
        let dir=tempfile::tempdir().unwrap();let intents=dir.path().join("intents");std::fs::create_dir(&intents).unwrap();let base=dir.path().join("data");let device=FileDeviceKey::from_secret([41;32]);
        let staged=stage(&base,[44;32],&device.seal_public(),&mut std::io::Cursor::new(vec![3;CHUNK])).unwrap();let source=staged.source().clone();
        assert_eq!(reclaim(&base,&intents,&mut |_,_|Ok(())).unwrap(),0,"cannot race active staging");
        staged.keep(); // Simulate process death after durable staging, before intent publication.
        let path=base.join(hex::encode(source.id));for n in 1..70{std::fs::write(path.join(format!("{n:016x}.sealed")),b"orphan").unwrap();}
        let removed=reclaim(&base,&intents,&mut |_,_|Ok(())).unwrap();assert!(removed<=32 && path.exists());
        while path.exists(){assert!(reclaim(&base,&intents,&mut |_,_|Ok(())).unwrap()<=32);}
        let staged=stage(&base,[45;32],&device.seal_public(),&mut std::io::Cursor::new(b"kept")).unwrap();let source=staged.source().clone();let intent=intents.join(format!("{}.stream",hex::encode(source.id)));std::fs::write(&intent,b"authenticated root").unwrap();staged.keep();
        let mut checked=false;assert_eq!(reclaim(&base,&intents,&mut |path,id|{assert_eq!(path,intent);assert_eq!(id,source.id);checked=true;Ok(())}).unwrap(),0);assert!(checked);
        acknowledge(&base,&intent).unwrap();reclaim(&base,&intents,&mut |_,_|panic!("no remaining reference")).unwrap();assert!(!base.join(hex::encode(source.id)).exists());
    }

    // the index is a cache: lost, it is rebuilt from the staged files and intents
    #[test]fn a_lost_index_is_rebuilt_from_staged_sources_and_intents(){
        let dir=tempfile::tempdir().unwrap();let base=dir.path().join("data");let intents=dir.path().join("intents");fs::create_dir(&intents).unwrap();let device=FileDeviceKey::from_secret([41;32]);
        let staged=stage(&base,[46;32],&device.seal_public(),&mut std::io::Cursor::new(b"queued")).unwrap();let source=staged.source().clone();
        let intent=intents.join(format!("{}.stream",hex::encode(source.id)));fs::write(&intent,b"intent").unwrap();staged.keep();
        let orphan=stage(&base,[47;32],&device.seal_public(),&mut std::io::Cursor::new(b"orphan")).unwrap();let orphan_id=orphan.source().id;orphan.keep();
        fs::remove_file(base.join("sources.sqlite")).unwrap();let _=fs::remove_file(base.join("sources.sqlite-wal"));
        assert!(next_intent(&base,&intents).unwrap().is_none(),"an empty cache knows nothing");
        assert!(discover_legacy(&base,&intents).unwrap());
        assert_eq!(next_intent(&base,&intents).unwrap().unwrap(),intent);
        while base.join(hex::encode(orphan_id)).exists(){reclaim(&base,&intents,&mut |_,_|Ok(())).unwrap();}
        assert!(base.join(hex::encode(source.id)).exists(),"a source with an intent stays");
    }
    #[test]fn queued_intent_selection_is_indexed_and_bounds_missing_candidate_work(){
        let dir=tempfile::tempdir().unwrap();let base=dir.path().join("data");let intents=dir.path().join("intents");fs::create_dir(&intents).unwrap();
        assert!(discover_legacy(&base,&intents).unwrap());let db=index(&base).unwrap();
        for i in 0..100{db.execute("INSERT INTO intents(name) VALUES(?1)",[format!("orphan-{i:04}.sealed")]).unwrap();}
        assert!(next_intent(&base,&intents).unwrap().is_none());let count:i64=db.query_row("SELECT COUNT(*) FROM intents",[],|row|row.get(0)).unwrap();assert_eq!(count,68);
        for _ in 0..3{assert!(next_intent(&base,&intents).unwrap().is_none());}
        fs::write(intents.join("a.sealed"),b"legacy").unwrap();fs::write(intents.join("b.sealed"),b"legacy").unwrap();assert!(discover_legacy(&base,&intents).unwrap());
        let first=next_intent(&base,&intents).unwrap().unwrap();let second=next_intent(&base,&intents).unwrap().unwrap();assert_ne!(first,second);assert_eq!(next_intent(&base,&intents).unwrap().unwrap(),first);
    }

}
