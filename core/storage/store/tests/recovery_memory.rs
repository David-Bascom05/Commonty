//! Heap contracts for the recovery paths: a commit after an edit, offline
//! recovery and the scheduled verifications hold one snapshot's worth of
//! state, never memory that grows with retained history. One test, because
//! the counting allocator is process-wide.
use commonty_storage::{Client,boxes::{MemStore,PieceStore},keys::Keys,recovery,time_evidence::Policy};
use std::{alloc::{GlobalAlloc,Layout,System},sync::{Arc,atomic::{AtomicUsize,Ordering as O}}};

struct Counting;
static LIVE:AtomicUsize=AtomicUsize::new(0);
static PEAK:AtomicUsize=AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self,l:Layout)->*mut u8{let p=unsafe{System.alloc(l)};if !p.is_null(){let n=LIVE.fetch_add(l.size(),O::Relaxed)+l.size();PEAK.fetch_max(n,O::Relaxed);}p}
    unsafe fn dealloc(&self,p:*mut u8,l:Layout){unsafe{System.dealloc(p,l)};LIVE.fetch_sub(l.size(),O::Relaxed);}
    unsafe fn realloc(&self,p:*mut u8,l:Layout,n:usize)->*mut u8{let q=unsafe{System.realloc(p,l,n)};if !q.is_null(){if n>=l.size(){let c=LIVE.fetch_add(n-l.size(),O::Relaxed)+n-l.size();PEAK.fetch_max(c,O::Relaxed);}else{LIVE.fetch_sub(l.size()-n,O::Relaxed);}}q}
}
#[global_allocator] static ALLOC:Counting=Counting;

// Transient working set: the peak above whatever the call keeps afterwards
// (bounded caches of verified facts persist by design and are capped apart).
fn peak_of<T>(f:impl FnOnce()->T)->(T,usize){let base=LIVE.load(O::Relaxed);PEAK.store(base,O::Relaxed);let out=f();let kept=LIVE.load(O::Relaxed).max(base);(out,PEAK.load(O::Relaxed).saturating_sub(kept))}
fn bytes(n:usize,mut seed:u64)->Vec<u8>{(0..n).map(|_|{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;seed as u8}).collect()}

struct Peaks {commit:usize,offline:usize,ciphertext:usize,plaintext:usize,envelope:usize}

fn measure(history:usize)->Peaks {measure_with(history,0)}
fn measure_with(history:usize,files:usize)->Peaks {
    let dir=tempfile::tempdir().unwrap();let (mut client,secret)=Client::init(dir.path(),"memory").unwrap();
    let stores:Vec<_>=(0..3).map(|i|{let s=Arc::new(MemStore::retaining(1<<30));client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),s.clone());s}).collect();
    client.put("photo",&bytes(1<<20,7)).unwrap();client.flush().unwrap();
    for i in 0..files {client.put(&format!("extra{i}"),&bytes(4096,500+i as u64)).unwrap();client.flush().unwrap();client.delete(&format!("extra{i}")).ok();}
    for i in 0..history {client.put("notes",&bytes(4096,100+i as u64)).unwrap();client.flush().unwrap();}
    assert!(client.protection_status().current_protected);
    client.put("notes",&bytes(4096,99)).unwrap();
    let (flushed,commit)=peak_of(||client.flush());flushed.unwrap();
    // the largest signed envelope: three sealed copies of the whole catalog
    let envelope=std::fs::read_dir(dir.path().join("recovery-journal")).unwrap().filter_map(|e|e.ok()?.metadata().ok()).map(|m|m.len() as usize).max().unwrap();
    if std::env::var_os("PROBE").is_some(){
        let size=|d:&str|std::fs::read_dir(dir.path().join(d)).map(|e|e.filter_map(|e|e.ok()?.metadata().ok()).map(|m|m.len()).sum::<u64>()).unwrap_or(0);
        println!("probe history {history}: index {} journal {} catalog {}",size("recovery-index"),size("recovery-journal"),std::fs::metadata(dir.path().join("catalog")).map(|m|m.len()).unwrap_or(0));
    }
    if std::env::var_os("PROBE").is_some(){
        client.retain_recovery_auxiliary("shared-keys/probe.sealed",&bytes(64,history as u64)).unwrap();
        let (r,p)=peak_of(||client.commit_recovery());r.unwrap();println!("probe history {history}: flush {commit} commit-only {p}");
    }
    assert!(client.protection_status().current_protected);
    let (ciphertext_ok,ciphertext)=peak_of(||client.verify_recovery_ciphertext());ciphertext_ok.unwrap();
    let (plain_ok,plaintext)=peak_of(||client.verify_recovery_sample(16));plain_ok.unwrap();
    // Offline: surviving disks of two homes, the recovery key, nothing else.
    let copies=tempfile::tempdir().unwrap();let mut paths=Vec::new();
    for (i,store) in stores.iter().enumerate().skip(1) {
        let root=copies.path().join(format!("disk{i}"));commonty_storage::boxes::DirStore::create(&root).unwrap();
        for name in store.list("").unwrap(){let target=root.join(&name);std::fs::create_dir_all(target.parent().unwrap()).unwrap();std::fs::write(target,store.get(&name).unwrap()).unwrap();}
        paths.push(root);
    }
    let disks=recovery::Disks::open(&paths).unwrap();let keys=Keys::from_recovery(&secret).unwrap();
    let mut seen=0;
    let (visited,offline)=peak_of(||disks.visit_snapshots_with_policy(&keys,&Policy::public_default(),&mut |_,_|{seen+=1;Ok(())}));
    visited.unwrap();assert!(seen>history,"offline recovery visits every retained snapshot: {seen}");
    Peaks{commit,offline,ciphertext,plaintext,envelope}
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn recovery_paths_hold_bounded_heap_independent_of_history() {
    let short=measure(2);let long=measure(24);
    // The catalog keeps every version and bundle, so its envelope grows with
    // history; commit and offline recovery may hold a fixed number of
    // envelope copies at once, never one per retained record.
    for (path,a,b) in [("commit",short.commit,long.commit),("offline",short.offline,long.offline),
        ("ciphertext",short.ciphertext,long.ciphertext),("plaintext",short.plaintext,long.plaintext)] {
        println!("{path}: history 2 peak {a}, history 24 peak {b} (envelopes {} and {})",short.envelope,long.envelope);
        assert!(b<32<<20,"{path} peak {b} bytes");
        let allowance=match path {"commit"=>9*long.envelope,"offline"=>6*long.envelope,_=>1<<20};
        assert!(b<=a+allowance,"{path} heap grew beyond its envelope copies: {a} -> {b}");
    }
}
