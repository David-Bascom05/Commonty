//! Reconstructible reverse references. Authoritative pin/commit files remain
//! the source of truth. A rollback-journal transaction batches durable index
//! rows before publication; the directory epoch is marked only afterward.
use rusqlite::{Connection,OpenFlags,OptionalExtension,params};
use std::{collections::BTreeMap,io,path::{Path,PathBuf},time::{Duration,UNIX_EPOCH}};
fn bad(e:impl ToString)->io::Error{io::Error::other(format!("reference index: {}",e.to_string()))}
/// Names a callback replays from the start on each call.
pub type ReplayNames<'a>=&'a mut dyn FnMut(&mut dyn FnMut(&str)->io::Result<()>)->io::Result<()>;
pub struct ReferenceIndex {db:Connection,path:PathBuf,write:bool}
// the index file sits in the store: its writes are the store's too
impl Drop for ReferenceIndex {fn drop(&mut self){if self.write{crate::note_change(&self.path);crate::note_change(&self.path.with_file_name(format!("{}-journal",self.path.file_name().unwrap_or_default().to_string_lossy())));}}}
impl ReferenceIndex {
    pub fn open(path:&Path,write:bool)->io::Result<Self>{
        if write {std::fs::create_dir_all(path.parent().ok_or_else(||bad("missing index parent"))?)?;}
        let flags=if write{OpenFlags::SQLITE_OPEN_READ_WRITE|OpenFlags::SQLITE_OPEN_CREATE}else{OpenFlags::SQLITE_OPEN_READ_ONLY};
        let db=Connection::open_with_flags(path,flags).map_err(bad)?;
        db.busy_timeout(Duration::from_secs(2)).map_err(bad)?;
        db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,16*1024).map_err(bad)?;
        db.execute_batch("PRAGMA cache_size=-2048; PRAGMA trusted_schema=OFF;").map_err(bad)?;
        if write {
            db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; PRAGMA auto_vacuum=INCREMENTAL;
              CREATE TABLE IF NOT EXISTS refs(name TEXT NOT NULL,ledger TEXT NOT NULL,PRIMARY KEY(name,ledger)) WITHOUT ROWID;
              CREATE INDEX IF NOT EXISTS refs_by_ledger ON refs(ledger);
              CREATE TABLE IF NOT EXISTS ledgers(id TEXT PRIMARY KEY,owner TEXT NOT NULL,weight INTEGER NOT NULL,fingerprint BLOB NOT NULL) WITHOUT ROWID;
              CREATE TABLE IF NOT EXISTS owners(name TEXT PRIMARY KEY,weight INTEGER NOT NULL) WITHOUT ROWID;
              CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY,value BLOB NOT NULL) WITHOUT ROWID;").map_err(bad)?;
        }
        Ok(Self{db,path:path.to_path_buf(),write})
    }
    pub fn is_compactable(&self)->io::Result<bool>{self.db.query_row("PRAGMA auto_vacuum",[],|row|row.get::<_,i64>(0)).map(|mode|mode==2).map_err(bad)}
    pub fn current(&self,directory:&Path)->io::Result<bool>{
        if !self.is_compactable()?{return Ok(false);}
        let stored:Option<Vec<u8>>=self.db.query_row("SELECT value FROM meta WHERE key='epoch'",[],|r|r.get(0)).optional().map_err(bad)?;
        Ok(stored.as_deref()==Some(stamp(directory)?.as_slice()))
    }
    pub fn matches_stamp(&self,expected:&[u8])->io::Result<bool>{let stored:Option<Vec<u8>>=self.db.query_row("SELECT value FROM meta WHERE key='epoch'",[],|r|r.get(0)).optional().map_err(bad)?;Ok(stored.as_deref()==Some(expected))}
    pub fn begin_batch(&mut self)->io::Result<()>{self.db.execute_batch("BEGIN IMMEDIATE").map_err(bad)}
    pub fn commit_batch(&mut self)->io::Result<()>{self.db.execute_batch("COMMIT").map_err(bad)}
    pub fn begin_rebuild(&mut self)->io::Result<()>{self.db.execute_batch("BEGIN IMMEDIATE; DELETE FROM refs; DELETE FROM ledgers; DELETE FROM owners; DELETE FROM meta;").map_err(bad)}
    pub fn finish_rebuild(&self,directory:&Path)->io::Result<()>{self.mark_current(directory)?;self.db.execute_batch("COMMIT").map_err(bad)}
    pub fn mark_current(&self,directory:&Path)->io::Result<()> {
        self.db.execute("INSERT OR REPLACE INTO meta(key,value) VALUES('epoch',?1)",[stamp(directory)?]).map_err(bad)?;Ok(())
    }
    pub fn reset(&mut self)->io::Result<()> {
        self.db.execute_batch("BEGIN IMMEDIATE; DELETE FROM refs; DELETE FROM ledgers; DELETE FROM owners; DELETE FROM meta; COMMIT;").map_err(bad)
    }
    pub fn replace(&mut self,ledger:&str,owner:&str,names:&[String])->io::Result<()> {
        let mut sorted=names.to_vec();sorted.sort();sorted.dedup();
        self.replace_streamed(ledger,owner,&mut |f|{for name in &sorted{f(name)?;}Ok(())})
    }
    /// The same from names produced by `names`, which replays them from the
    /// start on each call (twice at most); repeats are stored once. Nothing
    /// is held but the current name.
    pub fn replace_streamed(&mut self,ledger:&str,owner:&str,names:ReplayNames<'_>)->io::Result<()> {
        let mut hash=blake3::Hasher::new();hash.update(owner.as_bytes());
        let mut weight=ledger.len() as u64+owner.len() as u64+64;
        names(&mut |name|{hash.update(&(name.len() as u64).to_le_bytes());hash.update(name.as_bytes());weight=weight.checked_add(name.len() as u64+ledger.len() as u64+32).ok_or_else(||bad("index weight overflow"))?;Ok(())})?;
        let fingerprint=hash.finalize();
        let old:Option<(String,i64,Vec<u8>)>=self.db.query_row("SELECT owner,weight,fingerprint FROM ledgers WHERE id=?1",[ledger],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(bad)?;
        if old.as_ref().is_some_and(|(_,_,digest)|digest.as_slice()==fingerprint.as_bytes()){return Ok(());}
        let weight=i64::try_from(weight).map_err(bad)?;
        let tx=self.db.savepoint().map_err(bad)?;
        if let Some((owner,weight,_))=old {tx.execute("UPDATE owners SET weight=weight-?2 WHERE name=?1",params![owner,weight]).map_err(bad)?;tx.execute("DELETE FROM owners WHERE name=?1 AND weight=0",[owner]).map_err(bad)?;}
        tx.execute("DELETE FROM refs WHERE ledger=?1",[ledger]).map_err(bad)?;
        {let mut insert=tx.prepare("INSERT OR IGNORE INTO refs(name,ledger) VALUES(?1,?2)").map_err(bad)?;names(&mut |name|{insert.execute(params![name,ledger]).map_err(bad)?;Ok(())})?;}
        tx.execute("INSERT OR REPLACE INTO ledgers(id,owner,weight,fingerprint) VALUES(?1,?2,?3,?4)",params![ledger,owner,weight,fingerprint.as_bytes().as_slice()]).map_err(bad)?;
        tx.execute("INSERT INTO owners(name,weight) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET weight=weight+excluded.weight",params![owner,weight]).map_err(bad)?;
        tx.commit().map_err(bad)
    }
    pub fn remove(&mut self,ledger:&str)->io::Result<()> {
        let tx=self.db.savepoint().map_err(bad)?;
        let old:Option<(String,i64)>=tx.query_row("SELECT owner,weight FROM ledgers WHERE id=?1",[ledger],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(bad)?;
        if let Some((owner,weight))=old {tx.execute("UPDATE owners SET weight=weight-?2 WHERE name=?1",params![owner,weight]).map_err(bad)?;tx.execute("DELETE FROM owners WHERE name=?1 AND weight=0",[owner]).map_err(bad)?;}
        tx.execute("DELETE FROM refs WHERE ledger=?1",[ledger]).map_err(bad)?;tx.execute("DELETE FROM ledgers WHERE id=?1",[ledger]).map_err(bad)?;tx.commit().map_err(bad)
    }
    pub fn lookup(&self,name:&str)->io::Result<Vec<String>> {
        let mut statement=self.db.prepare("SELECT ledger FROM refs WHERE name=?1 AND length(ledger)<=256 LIMIT 16385").map_err(bad)?;
        let rows=statement.query_map([name],|r|r.get::<_,String>(0)).map_err(bad)?;
        let mut out=Vec::new();for row in rows{out.push(row.map_err(bad)?);}
        if out.len()>16384{return Err(bad("references per name exceed supported 16384 budget"));}Ok(out)
    }
    /// Reclaim only checkpoint acceleration rows for a destroyed immutable view.
    /// Each transaction has a bounded row count and releases spare DB pages.
    pub fn remove_memos(&mut self,prefix:&str,limit:usize)->io::Result<usize>{
        if !prefix.ends_with('/') || limit==0 || limit>2048{return Err(bad("invalid checkpoint cleanup budget"));}
        let upper=format!("{}0",&prefix[..prefix.len()-1]);
        let ledgers={let mut query=self.db.prepare("SELECT DISTINCT ledger FROM refs WHERE name>=?1 AND name<?2 AND ledger LIKE 'memo/%' LIMIT ?3").map_err(bad)?;let rows=query.query_map(params![prefix,upper,limit as i64],|r|r.get::<_,String>(0)).map_err(bad)?;rows.collect::<Result<Vec<_>,_>>().map_err(bad)?};
        if ledgers.is_empty(){return Ok(0);}
        self.begin_batch()?;for ledger in &ledgers{self.remove(ledger)?;}self.commit_batch()?;
        self.db.execute_batch("PRAGMA incremental_vacuum(64)").map_err(bad)?;Ok(ledgers.len())
    }
    /// Maintenance only: release at most256 unused database pages per pass.
    pub fn compact(&self,pages:usize)->io::Result<()>{if !self.is_compactable()?{return Err(bad("legacy index requires bounded rebuild before compaction"));}
    if pages==0||pages>256{return Err(bad("invalid index compaction budget"));}self.db.execute_batch(&format!("PRAGMA incremental_vacuum({pages})")).map_err(bad)}
    pub fn ownership_share(&self,owner:&str)->io::Result<(u64,u64,u64)>{
        let weight:i64=self.db.query_row("SELECT weight FROM owners WHERE name=?1",[owner],|r|r.get(0)).optional().map_err(bad)?.unwrap_or(0);
        let (total,count):(i64,i64)=self.db.query_row("SELECT COALESCE(SUM(weight),0),COUNT(*) FROM owners WHERE weight>0",[],|r|Ok((r.get(0)?,r.get(1)?))).map_err(bad)?;
        Ok((u64::try_from(weight).map_err(bad)?,u64::try_from(total).map_err(bad)?,u64::try_from(count).map_err(bad)?))
    }
    pub fn ownership(&self)->io::Result<BTreeMap<String,u64>> {
        let mut statement=self.db.prepare("SELECT name,weight FROM owners WHERE weight>0 AND length(name)<=1024 LIMIT 16385").map_err(bad)?;
        let rows=statement.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).map_err(bad)?;
        let mut out=BTreeMap::new();for row in rows{let(k,v)=row.map_err(bad)?;out.insert(k,u64::try_from(v).map_err(bad)?);}
        if out.len()>16384{return Err(bad("index owner budget exceeded"));}Ok(out)
    }
}
pub fn stamp(directory:&Path)->io::Result<Vec<u8>> {
    let value=match std::fs::metadata(directory){Ok(m)=>Some(m.modified()?.duration_since(UNIX_EPOCH).map_err(bad)?.as_nanos()),Err(e) if e.kind()==io::ErrorKind::NotFound=>None,Err(e)=>return Err(e)};
    serde_json::to_vec(&value).map_err(bad)
}
pub fn path(root:&Path)->PathBuf{root.join(".retained-v1/reference-index.sqlite")}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removed_ledgers_release_owner_rows_and_compaction_budget_is_checked(){
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("index.sqlite");let mut index=ReferenceIndex::open(&path,true).unwrap();
        index.replace("ledger","o/old",&["piece".into()]).unwrap();index.replace("ledger","o/new",&["piece".into()]).unwrap();
        let old:i64=index.db.query_row("SELECT COUNT(*) FROM owners WHERE name='o/old'",[],|row|row.get(0)).unwrap();assert_eq!(old,0);
        index.remove("ledger").unwrap();let count:i64=index.db.query_row("SELECT COUNT(*) FROM owners",[],|row|row.get(0)).unwrap();assert_eq!(count,0);
        assert!(index.is_compactable().unwrap(),"auto_vacuum must be set before the first table exists");
        assert!(index.compact(0).is_err());assert!(index.compact(257).is_err());
        let names=(0..2000).map(|i|format!("{i:08}/{}","x".repeat(256))).collect::<Vec<_>>();index.replace("bulk","o/new",&names).unwrap();index.remove("bulk").unwrap();
        let before_free:i64=index.db.query_row("PRAGMA freelist_count",[],|r|r.get(0)).unwrap();let before=std::fs::metadata(&path).unwrap().len();assert!(before_free>64);
        index.compact(64).unwrap();let after_free:i64=index.db.query_row("PRAGMA freelist_count",[],|r|r.get(0)).unwrap();let after=std::fs::metadata(&path).unwrap().len();
        assert!(after_free<before_free && before_free-after_free<=64);assert!(after<before,"bounded compaction did not release physical database space");
    }
    #[test]
    fn interrupted_rebuild_keeps_previous_committed_index() {
        let dir=tempfile::tempdir().unwrap();let file=dir.path().join("index.sqlite");let ledgers=dir.path().join("ledgers");std::fs::create_dir(&ledgers).unwrap();
        {let mut index=ReferenceIndex::open(&file,true).unwrap();index.replace("one","o/a",&["piece".into()]).unwrap();index.mark_current(&ledgers).unwrap();}
        {let mut index=ReferenceIndex::open(&file,true).unwrap();index.begin_rebuild().unwrap();index.replace("two","o/b",&["other".into()]).unwrap();}
        let index=ReferenceIndex::open(&file,false).unwrap();assert!(index.current(&ledgers).unwrap());assert_eq!(index.lookup("piece").unwrap(),vec!["one"]);assert!(index.lookup("other").unwrap().is_empty());
    }
    #[test]
    fn directory_epoch_does_not_accept_unindexed_publication() {
        let dir=tempfile::tempdir().unwrap();let ledgers=dir.path().join("ledgers");std::fs::create_dir(&ledgers).unwrap();let mut index=ReferenceIndex::open(&dir.path().join("index.sqlite"),true).unwrap();index.replace("one","o/a",&["piece".into()]).unwrap();index.mark_current(&ledgers).unwrap();
        std::fs::write(ledgers.join("unindexed"),b"new record").unwrap();assert!(!index.current(&ledgers).unwrap());
    }
}
