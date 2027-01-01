//! A library of 50,000 bundles: the envelope's requirements, the certificate's
//! placement groups and each authority's pin list are far past the inline
//! limit. They travel as chunk lists, and verifying the certificate holds one
//! chunk per list rather than the lists. One test: the allocator is global.
use commonty_storage::{Client,keys::KeySigner,recovery::{Envelope,MetadataChunk},recovery_list,
    recovery_certificate::{Assignment,Binding,Certificate,Group,Piece,Receipt,RequiredGroup},stripe::piece_name};
use ed25519_dalek::SigningKey;
use std::{alloc::{GlobalAlloc,Layout,System},collections::BTreeMap,sync::atomic::{AtomicUsize,Ordering as O}};

struct Counting;
static LIVE:AtomicUsize=AtomicUsize::new(0);
static PEAK:AtomicUsize=AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self,l:Layout)->*mut u8{let p=unsafe{System.alloc(l)};if !p.is_null(){let n=LIVE.fetch_add(l.size(),O::Relaxed)+l.size();PEAK.fetch_max(n,O::Relaxed);}p}
    unsafe fn dealloc(&self,p:*mut u8,l:Layout){unsafe{System.dealloc(p,l)};LIVE.fetch_sub(l.size(),O::Relaxed);}
    unsafe fn realloc(&self,p:*mut u8,l:Layout,n:usize)->*mut u8{let q=unsafe{System.realloc(p,l,n)};if !q.is_null(){if n>=l.size(){let c=LIVE.fetch_add(n-l.size(),O::Relaxed)+n-l.size();PEAK.fetch_max(c,O::Relaxed);}else{LIVE.fetch_sub(l.size()-n,O::Relaxed);}}q}
}
#[global_allocator] static ALLOC:Counting=Counting;

const BUNDLES:u32=50_000;

#[test]
fn fifty_thousand_bundles_verify_chunk_by_chunk_in_bounded_memory() {
    let dir=tempfile::tempdir().unwrap();let (client,_)=Client::init(dir.path(),"library").unwrap();
    let device=client.device_key();let owner=client.account().owner;
    let authorities:Vec<_>=(0..3u8).map(|i|SigningKey::from_bytes(&[60+i;32])).collect();
    let bindings:Vec<_>=authorities.iter().enumerate().map(|(i,k)|Binding{authority:k.public(),place:100+i as u64,home:i as u64+1,region:1}).collect();
    let assignment=Assignment::issue(1,client.account(),bindings,device.as_ref()).unwrap();
    let mut requirements:Vec<_>=(0..BUNDLES).map(|i|{let bundle=*blake3::hash(&i.to_le_bytes()).as_bytes();
        RequiredGroup{bundle,k:2,m:1,digests:(0..3u8).map(|p|*blake3::hash(&[&bundle[..],&[p]].concat()).as_bytes()).collect()}}).collect();
    requirements.sort_by_key(|r|r.bundle);
    let mut chunks:BTreeMap<String,Vec<u8>>=BTreeMap::new();
    let root=Envelope::create_retaining_chunked(&client.cat,client.ring(),client.account(),device.as_ref(),true,vec![],vec![],1,requirements.clone(),
        &BTreeMap::new(),&commonty_storage::recovery_certificate::Anchors::default(),&[],vec![],&mut |name,bytes|{chunks.insert(name.to_string(),bytes.to_vec());Ok(())}).unwrap();
    let (envelope,_)=Envelope::parse(&root).unwrap();
    assert!(envelope.requirements.is_empty() && envelope.requirement_list.as_ref().unwrap().chunks.len()>16);
    assert!(root.len()<256<<10,"signed root stays small: {}",root.len());
    let commit=*blake3::hash(&root).as_bytes();let metadata=envelope.metadata_dependencies();
    let receipts:Vec<_>=authorities.iter().enumerate().map(|(i,key)|{
        let mut pins:Vec<_>=requirements.iter().map(|r|(piece_name(&r.bundle,2,1,i as u32),r.digests[i])).collect();pins.extend(metadata.clone());
        let receipt=Receipt::issue(owner,commit,1,pins.clone(),key).unwrap();
        assert!(receipt.dependencies.is_empty(),"the pin list leaves the receipt");
        pins.sort();pins.dedup();
        assert_eq!(recovery_list::split(&pins,&mut |n,b|{chunks.insert(n.to_string(),b.to_vec());Ok(())}).unwrap(),*receipt.dependency_list.as_ref().unwrap());
        receipt
    }).collect();
    let groups:Vec<_>=requirements.iter().map(|r|Group{bundle:r.bundle,k:2,m:1,
        pieces:(0..3).map(|i|Piece{index:i,authority:authorities[i as usize].public(),digest:r.digests[i as usize]}).collect()}).collect();
    let mut store=chunks.clone();
    let fetch=|part:&MetadataChunk|store.get(&part.name()).cloned().ok_or(commonty_storage::Error::NotFound("chunk".into()));
    let mut certificate=Certificate::issue_mode_with(true,owner,commit,assignment,requirements,groups,receipts,device.as_ref(),&fetch).unwrap();
    let mut extra=BTreeMap::new();
    certificate.externalize(envelope.requirement_list.as_ref(),&mut |n,b|{extra.insert(n.to_string(),b.to_vec());Ok(())}).unwrap();
    store.extend(extra);
    let fetch=|part:&MetadataChunk|store.get(&part.name()).cloned().ok_or(commonty_storage::Error::NotFound("chunk".into()));
    certificate.sign_with(device.as_ref(),&fetch).unwrap();
    let encoded=serde_json::to_vec(&certificate).unwrap();
    assert!(encoded.len()<256<<10,"certificate stays small: {}",encoded.len());
    let certificate:Certificate=serde_json::from_slice(&encoded).unwrap();

    let base=LIVE.load(O::Relaxed);PEAK.store(base,O::Relaxed);
    certificate.verify_for_envelope_with(&root,&fetch).unwrap();
    let peak=PEAK.load(O::Relaxed).saturating_sub(base);
    println!("verify peak {peak} bytes over {} chunk objects",store.len());
    assert!(peak<4<<20,"verification held {peak} bytes");

    // Every chunk matters: a missing or altered chunk fails, never passes short.
    for victim in [certificate.group_list.as_ref().unwrap().chunks[3].name(),envelope.requirement_list.as_ref().unwrap().chunks[0].name(),
        certificate.receipts[1].dependency_list.as_ref().unwrap().chunks.last().unwrap().name()] {
        let mut missing=store.clone();missing.remove(&victim);
        assert!(certificate.verify_for_envelope_with(&root,&|p|missing.get(&p.name()).cloned().ok_or(commonty_storage::Error::NotFound("chunk".into()))).is_err(),"{victim}");
        let mut altered=store.clone();altered.get_mut(&victim).unwrap()[10]^=1;
        assert!(certificate.verify_for_envelope_with(&root,&|p|altered.get(&p.name()).cloned().ok_or(commonty_storage::Error::NotFound("chunk".into()))).is_err(),"{victim}");
    }
    // A receipt whose pins omit one placed piece is caught deep in the stream.
    let mut forged=certificate.clone();
    let mut pins:Vec<_>=Vec::new();
    let list=forged.receipts[2].dependency_list.clone().unwrap();
    let mut cursor=recovery_list::Cursor::<(String,[u8;32])>::new(&list,&fetch).unwrap();
    while let Some(pin)=cursor.read().unwrap(){pins.push(pin);}
    pins.remove(BUNDLES as usize/2);
    forged.receipts[2]=Receipt::issue(owner,commit,1,pins.clone(),&authorities[2]).unwrap();
    let mut more=store.clone();recovery_list::split(&pins,&mut |n,b|{more.insert(n.to_string(),b.to_vec());Ok(())}).unwrap();
    let fetch_more=|p:&MetadataChunk|more.get(&p.name()).cloned().ok_or(commonty_storage::Error::NotFound("chunk".into()));
    forged.sign_with(device.as_ref(),&fetch_more).unwrap_err();
    let error=forged.verify_for_envelope_with(&root,&fetch_more).unwrap_err().to_string();
    assert!(error.contains("not pinned"),"{error}");
}
