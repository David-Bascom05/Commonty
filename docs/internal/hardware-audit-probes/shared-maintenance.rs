include!("keys.rs");
#[test]
fn audit_shared_unchanged_reads() {
 use commonty_accounts_keys::content::{BoxStore,Content};
 use commonty_accounts_worker::content::Namespace;
 use commonty_storage::boxes::MemStore;
 let w=world();let way=key(2);let mut device=w.honest("owner",w.david,key(2));
 settle(&mut [&mut device],&w.record);
 let stores:Vec<_>=(0..3).map(|_|{let s=Arc::new(MemStore::retaining(64<<20));s.trust_shared(w.fleet,Speaker::public(&key(77))).unwrap();s}).collect();
 let boxes:Vec<_>=stores.iter().enumerate().map(|(i,s)|BoxStore{disk:[i as u8+1;32],home:Some(i as u64+1),region:Some(1),store:s.clone()}).collect();
 let ns=Namespace{record:hex::encode(w.record),service:"files".into(),thing:hex::encode([91;32])};
 let mut c=Content::open(&device.users,device.t.as_ref(),w.david,&way,&mut device.ring,ns,&boxes).unwrap();
 let mut data=vec![0u8;1<<20]; let mut x=9u64;for b in &mut data {x^=x<<13;x^=x>>7;x^=x<<17;*b=x as u8;}
 c.put("file",&data,100).unwrap();c.commit().unwrap();
 for pass in 0..2 {for s in &stores{s.reads.store(0,Ordering::SeqCst);s.read_bytes.store(0,Ordering::SeqCst);}
 c.maintain_recovery().unwrap();
 let reads:u64=stores.iter().map(|s|s.reads.load(Ordering::SeqCst)).sum();
 let bytes:u64=stores.iter().map(|s|s.read_bytes.load(Ordering::SeqCst)).sum();
 println!("AUDIT unchanged shared pass={pass} input={} reads={reads} read_bytes={bytes}",data.len());}
}
