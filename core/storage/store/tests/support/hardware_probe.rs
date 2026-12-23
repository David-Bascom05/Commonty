//! Safe synthetic client-side resource probe. No production paths or network.
//! Returned-byte counts are logical store I/O, not physical disk sectors.
use commonty_storage::{Client,boxes::{MemStore,PieceStore}};
use std::{alloc::{GlobalAlloc,Layout,System},io,sync::{Arc,atomic::{AtomicU64,AtomicUsize,Ordering as O}},time::Instant};
struct Allocator;
static LIVE:AtomicUsize=AtomicUsize::new(0);
static PEAK:AtomicUsize=AtomicUsize::new(0);
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self,l:Layout)->*mut u8 {let p=unsafe{System.alloc(l)};if !p.is_null(){let n=LIVE.fetch_add(l.size(),O::Relaxed)+l.size();PEAK.fetch_max(n,O::Relaxed);}p}
    unsafe fn dealloc(&self,p:*mut u8,l:Layout){unsafe{System.dealloc(p,l)};LIVE.fetch_sub(l.size(),O::Relaxed);}
    unsafe fn realloc(&self,p:*mut u8,l:Layout,n:usize)->*mut u8{let q=unsafe{System.realloc(p,l,n)};if !q.is_null(){if n>=l.size(){let current=LIVE.fetch_add(n-l.size(),O::Relaxed)+n-l.size();PEAK.fetch_max(current,O::Relaxed);}else{LIVE.fetch_sub(l.size()-n,O::Relaxed);}}q}
}
#[global_allocator] static ALLOC:Allocator=Allocator;
#[derive(Default)] struct Counts([AtomicU64;13]);
impl Counts {
    fn add(&self,i:usize,n:usize){self.0[i].fetch_add(n as u64,O::Relaxed);}
    fn reset(&self){for n in &self.0{n.store(0,O::Relaxed);}}
    fn values(&self)->Vec<u64>{self.0.iter().map(|n|n.load(O::Relaxed)).collect()}
}
struct Meter{inner:MemStore,count:Arc<Counts>,deny_ranges:std::sync::atomic::AtomicBool}
impl PieceStore for Meter {
    fn put(&self,n:&str,b:&[u8])->io::Result<()>{self.count.add(5,1);self.count.add(6,b.len());self.inner.put(n,b)}
    fn get(&self,n:&str)->io::Result<Vec<u8>>{self.count.add(0,1);let piece=n.starts_with("pieces/");if piece{self.count.add(1,1);}let b=self.inner.get(n)?;self.count.add(2,b.len());if piece{self.count.add(3,b.len());}Ok(b)}
    fn get_range(&self,n:&str,o:u64,l:u64)->io::Result<Vec<u8>>{self.count.add(0,1);if self.deny_ranges.load(O::Relaxed){return Err(io::Error::other("injected range failure"));}let b=self.inner.get_range(n,o,l)?;self.count.add(2,b.len());if n.starts_with("pieces/"){self.count.add(3,b.len());}Ok(b)}
    fn exists(&self,n:&str)->io::Result<bool>{self.inner.exists(n)}
    fn delete(&self,n:&str)->io::Result<()>{self.inner.delete(n)}
    fn list(&self,n:&str)->io::Result<Vec<String>>{self.count.add(4,1);self.inner.list(n)}
    fn free(&self)->io::Result<u64>{self.count.add(12,1);self.inner.free()}
    fn space(&self)->io::Result<(u64,u64)>{self.count.add(12,1);self.inner.space()}
    fn retention_capability(&self)->io::Result<bool>{self.count.add(12,1);self.inner.retention_capability()}
    fn commit_recovery(&self,n:&str,b:&[u8],d:&[(String,[u8;32])])->io::Result<()>{self.count.add(7,1);self.count.add(6,b.len());self.inner.commit_recovery(n,b,d)}
    fn commit_recovery_listed(&self,n:&str,b:&[u8],l:&commonty_storage::recovery_list::ListRef)->std::io::Result<()>{self.inner.commit_recovery_listed(n,b,l)}
    fn retention_protected(&self,n:&str)->io::Result<bool>{self.count.add(12,1);self.inner.retention_protected(n)}
    fn latch_protection(&self,n:&str)->io::Result<()>{self.count.add(10,1);self.inner.latch_protection(n)}
    fn protection_receipt(&self,n:&str)->io::Result<Vec<u8>>{self.inner.protection_receipt(n)}
    fn authority_key(&self)->io::Result<[u8;32]>{self.count.add(12,1);self.inner.authority_key()}
    fn retirement_proof(&self,n:&str)->io::Result<Vec<u8>>{self.count.add(11,1);self.inner.retirement_proof(n)}
    fn recovery_receipt(&self,n:&str,e:u64)->io::Result<Vec<u8>>{self.count.add(9,1);self.inner.recovery_receipt(n,e)}
    fn admit_recovery_certificate(&self,n:&str,b:&[u8])->io::Result<()>{self.count.add(8,1);self.count.add(6,b.len());self.inner.admit_recovery_certificate(n,b)}
    fn reserve_capacity(&self,n:&str,b:u64)->io::Result<u64>{self.inner.reserve_capacity(n,b)}
    fn capacity_grant(&self,n:&str)->io::Result<u64>{self.count.add(12,1);self.inner.capacity_grant(n)}
    fn charged_usage(&self,n:&str)->io::Result<u64>{self.count.add(12,1);self.inner.charged_usage(n)}
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    fn shared_challenge(&self, _: &str) -> std::io::Result<[u8; 32]> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn authorize_shared(&self, _: &str, _: [u8; 32], _: &[u8]) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}
fn bytes(n:usize,mut seed:u64)->Vec<u8>{(0..n).map(|_|{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;seed as u8}).collect()}
pub fn run(files:usize,file_bytes:usize,history:usize)->Vec<u64>{
    let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"audit").unwrap();
    let count=Arc::new(Counts::default());
    for i in 0..3{client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),Arc::new(Meter{inner:MemStore::retaining(1<<30),count:count.clone(),deny_ranges:Default::default()}));}
    for i in 0..files{client.put(&format!("f{i}"),&bytes(file_bytes,i as u64+11)).unwrap();}
    client.flush().unwrap();assert!(client.protection_status().current_protected);
    for i in 0..history{client.put("counter",&bytes(1024,i as u64+100)).unwrap();client.flush().unwrap();assert!(client.protection_status().current_protected);}
    let before=std::fs::read_dir(dir.path().join("recovery-journal")).unwrap().count();
    count.reset();let base=LIVE.load(O::Relaxed);PEAK.store(base,O::Relaxed);let start=Instant::now();
    let trace=std::env::var_os("COMMONTY_AUDIT_TRACE").is_some();if trace{eprintln!("AUDIT_BEGIN");}
    client.commit_recovery().unwrap();if trace{eprintln!("AUDIT_END");}let elapsed=start.elapsed();let peak=PEAK.load(O::Relaxed).saturating_sub(base);let values=count.values();
    let after=std::fs::read_dir(dir.path().join("recovery-journal")).unwrap().count();
    println!("{}",serde_json::json!({"files":files,"file_bytes":file_bytes,"history_updates":history,"payload_bytes":files*file_bytes,"journal_before":before,"journal_after":after,"get_calls":values[0],"piece_get_calls":values[1],"returned_bytes":values[2],"returned_piece_bytes":values[3],"list_calls":values[4],"put_calls":values[5],"submitted_bytes":values[6],"commit_calls":values[7],"certificate_calls":values[8],"receipt_calls":values[9],"latch_calls":values[10],"expiry_proof_calls":values[11],"authority_and_capacity_probes":values[12],"peak_extra_heap_bytes":peak,"elapsed_ms":elapsed.as_millis()}));
    values
}
pub fn changed_commit_reads_only_new_payload()->u64 {
    let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"audit").unwrap();
    let count=Arc::new(Counts::default());
    for i in 0..3 {client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),Arc::new(Meter{inner:MemStore::retaining(1<<30),count:count.clone(),deny_ranges:Default::default()}));}
    client.put("old",&bytes(1<<20,42)).unwrap();client.flush().unwrap();
    count.reset();
    client.put("new",&bytes(1024,99)).unwrap();client.flush().unwrap();
    assert!(client.protection_status().current_protected);
    count.values()[3]
}
pub fn concurrent_degraded_reads()->u64 {
    let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"parallel").unwrap();
    let count=Arc::new(Counts::default());let mut stores=Vec::new();
    for i in 0..3 {
        let store=Arc::new(Meter{inner:MemStore::retaining(1<<30),count:count.clone(),deny_ranges:Default::default()});
        client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),store.clone());stores.push(store);
    }
    let plain=bytes(256<<10,71);client.put("file",&plain).unwrap();client.flush().unwrap();
    std::fs::remove_dir_all(dir.path().join("cache")).unwrap();std::fs::create_dir(dir.path().join("cache")).unwrap();
    for store in &stores {store.deny_ranges.store(true,O::Relaxed);}
    count.reset();let barrier=std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {scope.spawn(|| {barrier.wait();assert_eq!(client.get("file").unwrap(),plain);});}
    });
    count.values()[1]
}

pub fn main(){
    if std::env::args().any(|s|s=="--single"){run(16,4096,0);return;}
    for n in [1,16,64]{run(n,4096,0);}
    for h in [0,2,5]{run(1,128*1024,h);}
}
