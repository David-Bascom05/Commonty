use commonty_storage::{Client,keys::KeySigner,recovery::{self,Envelope},recovery_certificate::{Assignment,Binding,Certificate,Group,Piece,ProtectionLatchReceipt,Receipt,RequiredGroup},stripe::piece_name};
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;

#[test]
fn preparation_requires_exact_history_and_final_authority_witness() {
    let dir=tempfile::tempdir().unwrap();let (client,_)=Client::init(dir.path(),"writer").unwrap();
    let signer=client.device_key();
    let authorities=[SigningKey::from_bytes(&[21;32]),SigningKey::from_bytes(&[22;32])];
    let bindings:Vec<_>=authorities.iter().enumerate().map(|(i,key)|Binding{authority:key.public(),place:i as u64+1,home:i as u64+1,region:1}).collect();
    let required=RequiredGroup{bundle:[7;32],k:1,m:0,digests:vec![[8;32]]};
    let make=|protected,covers,sequence,requirements,anchors:&[Binding],history|Envelope::create_retaining(
        &client.cat,client.ring(),client.account(),signer.as_ref(),protected,covers,vec![],sequence,
        requirements,&BTreeMap::new(),anchors,&[],history).unwrap();
    let old=make(false,vec![],1,vec![required.clone()],&bindings[..1],vec![]);
    let candidate=make(true,vec![recovery::name(&old)],2,vec![required.clone()],&bindings[..1],vec![old.clone()]);
    let certify=|bytes:&[u8],requirement:RequiredGroup|{
        let digest=*blake3::hash(bytes).as_bytes();
        let assignment=Assignment::issue(1,client.account(),bindings.clone(),signer.as_ref()).unwrap();
        let dependency=(piece_name(&requirement.bundle,1,0,0),requirement.digests[0]);
        let receipts=authorities.iter().map(|key|Receipt::issue(client.account().owner,digest,1,vec![dependency.clone()],key).unwrap()).collect();
        let group=Group{bundle:requirement.bundle,k:1,m:0,pieces:bindings.iter().map(|b|Piece{index:0,authority:b.authority,digest:requirement.digests[0]}).collect()};
        let mut certificate=Certificate::issue(client.account().owner,digest,assignment,vec![requirement],vec![group],receipts,signer.as_ref()).unwrap();
        certificate.upgrade=true;certificate.sign(signer.as_ref()).unwrap();certificate
    };
    let mut certificate=certify(&candidate,required.clone());
    certificate.verify_placement_for_envelope(&candidate).unwrap();
    assert!(certificate.placement_covers(&candidate,&old));
    let covered=certificate.placement_covered_digests(&candidate).unwrap();assert!(covered.contains(blake3::hash(&old).as_bytes()));assert!(covered.contains(blake3::hash(&candidate).as_bytes()));
    assert!(certificate.verify_for_envelope(&candidate).is_err(),"preparation cannot acknowledge protection");
    certificate.upgrade=false;certificate.sign(signer.as_ref()).unwrap();
    assert!(certificate.verify_for_envelope(&candidate).is_err(),"owner cannot replace an authority latch witness");
    let namespace=format!("o/{}",hex::encode(client.account().owner));
    certificate.protection_witnesses=vec![ProtectionLatchReceipt::issue(&namespace,&authorities[1]).unwrap()];
    certificate.sign(signer.as_ref()).unwrap();
    assert!(certificate.verify_for_envelope(&candidate).is_err(),"another authority cannot replace the bootstrap anchor");
    certificate.protection_witnesses=vec![ProtectionLatchReceipt::issue(&namespace,&authorities[0]).unwrap()];
    certificate.sign(signer.as_ref()).unwrap();certificate.verify_for_envelope(&candidate).unwrap();

    let named_only=make(true,vec![recovery::name(&old)],2,vec![required.clone()],&bindings[..1],vec![]);
    assert!(!certify(&named_only,required.clone()).placement_covers(&named_only,&old));
    assert!(!certify(&named_only,required.clone()).placement_covered_digests(&named_only).unwrap().contains(blake3::hash(&old).as_bytes()));
    let mut changed=required.clone();changed.digests[0]=[9;32];
    let replaced=make(true,vec![recovery::name(&old)],2,vec![changed.clone()],&bindings[..1],vec![old.clone()]);
    assert!(!certify(&replaced,changed.clone()).placement_covers(&replaced,&old),"new ciphertext is not proof of original dependency coverage");
    assert!(!certify(&replaced,changed).placement_covered_digests(&replaced).unwrap().contains(blake3::hash(&old).as_bytes()));
    let dropped_anchor=make(true,vec![recovery::name(&old)],2,vec![required.clone()],&[],vec![old.clone()]);
    assert!(!certify(&dropped_anchor,required.clone()).placement_covers(&dropped_anchor,&old));
    assert!(!certify(&dropped_anchor,required).placement_covered_digests(&dropped_anchor).unwrap().contains(blake3::hash(&old).as_bytes()));
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn offline_recovery_discovers_embedded_original_catalog_when_outer_catalog_omits_it(){
    use commonty_storage::{boxes::{DirStore,PieceStore},keys::Keys};
    let device=tempfile::tempdir().unwrap();let disk=tempfile::tempdir().unwrap();
    let (mut client,credential)=Client::init(device.path(),"writer").unwrap();
    client.put("retained-only",b"old contents").unwrap();
    let signer=client.device_key();
    let old=Envelope::create_retaining(&client.cat,client.ring(),client.account(),signer.as_ref(),false,
        vec![],vec![],1,vec![],&BTreeMap::new(),&[],&[],vec![]).unwrap();
    let mut empty=client.cat.clone();empty.index.versions=Default::default();empty.bundles.clear();
    let outer=Envelope::create_retaining(&empty,client.ring(),client.account(),signer.as_ref(),true,
        vec![recovery::name(&old)],vec![],2,vec![],&BTreeMap::new(),&[],&[],vec![old.clone()]).unwrap();
    let store=DirStore::create_local(disk.path()).unwrap();
    store.put("account",&client.account().encode()).unwrap();
    store.commit_recovery(&recovery::name(&outer),&outer,&[]).unwrap();
    assert!(store.get(&recovery::name(&old)).is_err());
    let disks=recovery::Disks::open(&[disk.path().to_path_buf()]).unwrap();
    let snapshots=disks.snapshots(&Keys::from_recovery(&credential).unwrap()).unwrap();
    assert_eq!(snapshots.len(),2);
    assert!(snapshots.iter().any(|(_,s)|s.catalog.index.versions.iter().any(|v|v.path==b"retained-only")));
}
