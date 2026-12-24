//! A real-sized library: the personal catalog of 50,000 photos is far past the
//! 1 MiB inline recovery metadata limit and must travel as authenticated chunks.
use commonty_storage::{Client,boxes::{MemStore,PieceStore},keys::Keys,recovery::{self,Envelope}};
use std::sync::Arc;

const PHOTOS:usize=50_000;

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn fifty_thousand_photo_catalog_is_protected_and_recoverable_after_home_loss() {
    let started=std::time::Instant::now();
    let dir=tempfile::tempdir().unwrap();let (mut client,secret)=Client::init(dir.path(),"photos").unwrap();
    let stores:Vec<_>=(0..3).map(|i|{let s=Arc::new(MemStore::retaining(1<<30));client.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),s.clone());s}).collect();
    // A few real photos, then the library's 50,000 entries. Index insertion is
    // per version, so the entries are appended in id order in one step; every
    // entry names a real stored photo, as albums and copies do.
    for i in 0..8 {client.put(&format!("Originals/IMG_{i}.HEIC"),format!("photo {i}").as_bytes()).unwrap();}
    client.flush().unwrap();
    let contents:Vec<_>=client.cat.index.versions.iter().map(|v|(v.content,v.size)).collect();
    let device=client.cat.device;
    // in the index's own order (path, then id), after the Originals
    for i in 0..PHOTOS {
        client.cat.seq+=1;let seq=client.cat.seq;let (content,size)=contents[i%contents.len()];
        client.cat.index.versions.insert(commonty_storage_core::index::Version{id:commonty_storage_core::index::VersionId{device,seq},
            path:format!("Photos/2026/{:02}/IMG_{i:06}.HEIC",i/(PHOTOS/12+1)+1).into_bytes(),parent:None,content,size,time:1_700_000_000+i as u64,deleted:false});
    }
    let all:Vec<_>=client.cat.index.versions.iter().collect();
    assert!(all.windows(2).all(|w|commonty_storage_core::index::compare_version(w[0],w[1])==std::cmp::Ordering::Less));
    client.commit_recovery().unwrap();
    assert!(client.protection_status().current_protected,"{:?}",client.protection_status());
    eprintln!("put+flush {:?}",started.elapsed());
    let keys=Keys::from_recovery(&secret).unwrap();
    let mut roots=Vec::new();
    for name in stores[0].list(recovery::PREFIX).unwrap() {
        let bytes=stores[0].get(&name).unwrap();let (e,_)=Envelope::parse(&bytes).unwrap();
        roots.push((e.sequence,e.schema,e.metadata_chunks.iter().map(|c|c.len as usize).sum::<usize>(),bytes));
    }
    let (_,schema,metadata,root)=roots.into_iter().max_by_key(|r|r.0).unwrap();
    assert_eq!(schema,2);
    assert!(metadata>4*recovery::MAX_ENVELOPE/8,"catalog metadata is only {metadata} bytes");
    assert!(root.len()<recovery::MAX_ENVELOPE/8,"the signed root stays small: {}",root.len());
    for lost in 0..3 {
        let snapshot=Envelope::open_recovery_with(&root,&keys,&|part|stores.iter().enumerate().filter(|(i,_)|*i!=lost)
            .find_map(|(_,s)|s.get(&part.name()).ok()).ok_or(commonty_storage::Error::NotFound("chunk".into()))).unwrap();
        assert_eq!(snapshot.catalog.index.versions.iter().filter(|v|!v.deleted).count(),PHOTOS+8);
    }
    eprintln!("total {:?}, metadata {metadata} bytes",started.elapsed());
}
