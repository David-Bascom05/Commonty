//! The whole client path with chunked requirements, receipt pins and
//! placement groups: commit, authority admission,
//! a later edit that covers retained history, and offline recovery from
//! copies of surviving disks.
use commonty_storage::{Client,boxes::{DirStore,MemStore,PieceStore},keys::Keys,recovery::{self,Envelope},recovery_certificate::Certificate,recovery_list};
use std::sync::Arc;

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn small_inline_limit_drives_every_list_through_chunks() {
    recovery_list::set_inline_limit_for_tests(256);
    let dir=tempfile::tempdir().unwrap();let (mut client,secret)=Client::init(dir.path(),"lists").unwrap();
    let disks=tempfile::tempdir().unwrap();
    let stores:Vec<_>=(0..3).map(|i|{let s=Arc::new(MemStore::retaining(1<<30));
        client.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),s.clone());s}).collect();
    for i in 0..6u8 {client.put(&format!("photo{i}"),&vec![i;200_000]).unwrap();client.flush().unwrap();}
    assert!(client.protection_status().current_protected,"{:?}",client.protection_status());
    client.put("photo0",b"edited").unwrap();client.flush().unwrap();
    assert!(client.protection_status().current_protected);
    let mut listed=0;
    for name in stores[0].list("recovery/certificates/").unwrap() {
        let certificate:Certificate=serde_json::from_slice(&stores[0].get(&name).unwrap()).unwrap();
        if certificate.requirement_list.is_some() && certificate.group_list.is_some() && certificate.receipts.iter().all(|r|r.dependency_list.is_some()) {listed+=1;}
    }
    assert!(listed>0,"no certificate took the chunked path");
    let keys=Keys::from_recovery(&secret).unwrap();
    // Offline: copies of two surviving homes' disks.
    let mut paths=Vec::new();
    for (i,store) in stores.iter().enumerate().skip(1) {
        let root=disks.path().join(format!("d{i}"));DirStore::create(&root).unwrap();
        for name in store.list("").unwrap(){let target=root.join(&name);std::fs::create_dir_all(target.parent().unwrap()).unwrap();std::fs::write(target,store.get(&name).unwrap()).unwrap();}
        paths.push(root);
    }
    let sources=recovery::Disks::open(&paths).unwrap();
    let (mut seen,mut most)=(0,0);
    sources.visit_snapshots_with_policy(&keys,&commonty_storage::time_evidence::Policy::public_default(),&mut |_,s|{
        most=most.max(s.catalog.index.versions.len());seen+=1;Ok(())}).unwrap();
    assert!(seen>=2 && most>=7,"{seen} snapshots, at most {most} versions");
    let roots:Vec<_>=stores[1].list(recovery::PREFIX).unwrap().into_iter().map(|n|stores[1].get(&n).unwrap()).collect();
    assert!(roots.iter().any(|b|Envelope::parse(b).unwrap().0.requirement_list.is_some()));
}
