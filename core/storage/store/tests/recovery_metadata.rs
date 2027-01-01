use commonty_storage::{Client,keys::Keys,recovery::{self,Envelope},boxes::{MemStore,PieceStore}};
use std::{collections::BTreeMap,sync::Arc};

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn chunked_catalog_authenticates_order_and_requires_every_chunk() {
    let dir=tempfile::tempdir().unwrap();let (mut client,secret)=Client::init(dir.path(),"chunks").unwrap();
    client.cat.device_name="large metadata".repeat(100_000);
    let mut chunks=BTreeMap::new();
    let root=Envelope::create_retaining_chunked(&client.cat,client.ring(),client.account(),client.device_key().as_ref(),false,vec![],vec![],1,vec![],&BTreeMap::new(),&commonty_storage::recovery_certificate::Anchors::default(),&[],vec![],&mut |name,bytes|{chunks.insert(name.to_string(),bytes.to_vec());Ok(())}).unwrap();
    assert!(root.len()<64<<10);
    let (envelope,_)=Envelope::parse(&root).unwrap();assert_eq!(envelope.schema,2);assert!(chunks.len()>4);
    assert!(chunks.values().all(|bytes|bytes.len()<=recovery::METADATA_CHUNK+40));
    let key=Keys::from_recovery(&secret).unwrap();
    let snapshot=Envelope::open_recovery_with(&root,&key,&|part|Ok(chunks[&part.name()].clone())).unwrap();
    assert_eq!(snapshot.catalog.device_name,client.cat.device_name);
    let disk=tempfile::tempdir().unwrap();let authority=commonty_storage::boxes::DirStore::create(disk.path()).unwrap();
    let error=authority.commit_recovery(&recovery::name(&root),&root,&[]).unwrap_err();
    assert!(error.to_string().contains("metadata chunk"),"{error}");
    for (name,bytes) in chunks.iter().chain(std::iter::once((&recovery::name(&root),&root))) {
        let path=disk.path().join(name);std::fs::create_dir_all(path.parent().unwrap()).unwrap();std::fs::write(path,bytes).unwrap();
    }
    let root_name=recovery::name(&root);
    let pin_path=disk.path().join(".retained-v1/pins").join(blake3::hash(root_name.as_bytes()).to_hex().as_str());
    std::fs::create_dir_all(pin_path.parent().unwrap()).unwrap();
    let mut pins=commonty_storage::retention::Pins{name:root_name.clone(),digest:blake3::hash(&root).to_hex().to_string(),dependencies:envelope.metadata_dependencies()};
    std::fs::write(&pin_path,serde_json::to_vec(&pins).unwrap()).unwrap();
    let authority_key=ed25519_dalek::SigningKey::from_bytes(&[7;32]);
    commonty_storage::retention::receipt_with_key(&authority,&root_name,1,&authority_key).unwrap();
    pins.dependencies.pop();std::fs::write(&pin_path,serde_json::to_vec(&pins).unwrap()).unwrap();
    let error=commonty_storage::retention::receipt_with_key(&authority,&root_name,1,&authority_key).unwrap_err();
    assert!(error.to_string().contains("omits a signed metadata chunk"),"{error}");
    let disks=recovery::Disks::open(&[disk.path().to_path_buf()]).unwrap();
    let mut seen=0;
    disks.visit_snapshots_with_policy(&key,&commonty_storage::time_evidence::Policy::public_default(),&mut |_,snapshot|{assert_eq!(snapshot.catalog.device_name,client.cat.device_name);seen+=1;Ok(())}).unwrap();
    assert_eq!(seen,1);
    let first=envelope.metadata_chunks[0].name();std::fs::remove_file(disk.path().join(&first)).unwrap();
    assert!(disks.visit_snapshots_with_policy(&key,&commonty_storage::time_evidence::Policy::public_default(),&mut |_,_|Ok(())).is_err());
    chunks.get_mut(&first).unwrap()[42]^=1;
    assert!(Envelope::open_recovery_with(&root,&key,&|part|Ok(chunks[&part.name()].clone())).is_err());
    assert!(Envelope::open_recovery(&root,&key).is_err());
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn large_catalog_is_admitted_with_chunk_pins_on_independent_homes() {
    let dir=tempfile::tempdir().unwrap();let (mut client,secret)=Client::init(dir.path(),"chunks").unwrap();
    let first=Arc::new(MemStore::retaining(256<<20));client.attach(100,"region","home0","box0",first.clone());
    let mut stores=vec![first];
    client.cat.device_name="x".repeat(2<<20);
    client.put("file",b"retained plaintext").unwrap();client.flush().unwrap();
    assert!(!client.protection_status().established);
    let orphan=dir.path().join(recovery::METADATA_PREFIX).join("00".repeat(32));std::fs::write(&orphan,b"interrupted staging").unwrap();
    for i in 1..3 {let s=Arc::new(MemStore::retaining(256<<20));client.attach(i+100,"region",&format!("home{i}"),&format!("box{i}"),s.clone());stores.push(s);}
    client.flush().unwrap();
    assert!(client.protection_status().current_protected);assert!(!orphan.exists());
    let keys=Keys::from_recovery(&secret).unwrap();
    let mut found=false;
    for name in stores[0].list(recovery::PREFIX).unwrap() {
        let root=stores[0].get(&name).unwrap();let (e,_)=Envelope::parse(&root).unwrap();if e.schema!=2 {continue;}found=true;
        for part in &e.metadata_chunks {let before=stores[0].get(&part.name()).unwrap();let _=stores[0].delete(&part.name());assert_eq!(stores[0].get(&part.name()).unwrap(),before);}
        for missing in 0..3 {
            let snapshot=Envelope::open_recovery_with(&root,&keys,&|part|stores.iter().enumerate().filter(|(i,_)|*i!=missing).find_map(|(_,s)|s.get(&part.name()).ok()).ok_or(commonty_storage::Error::NotFound("chunk".into()))).unwrap();
            assert_eq!(snapshot.catalog.device_name,client.cat.device_name);
        }
    }
    assert!(found);
}

#[test]
fn streaming_catalog_hash_preserves_existing_acknowledgement_identity() {
    let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"hash").unwrap();
    client.cat.device_name="x".repeat(2<<20);client.cat.seen.insert(42,100);client.cat.snapshot=99;
    let mut quiet=client.cat.clone();quiet.seen.clear();quiet.snapshot=0;
    for shared in [false,true] {assert_eq!(client.cat.quiet_digest(shared),*blake3::hash(&quiet.encode(shared)).as_bytes());}
}

// a refused admission leaves none of the pages it staged
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_rejected_admission_leaves_no_pages() {
    let dir=tempfile::tempdir().unwrap();let (client,_)=Client::init(dir.path(),"refused").unwrap();
    let root=Envelope::create(&client.cat,client.ring(),client.account(),client.device_key().as_ref(),false).unwrap();
    let name=recovery::name(&root);let prefix=name.split_once("recovery/commits/").unwrap().0.to_string();
    let disk=tempfile::tempdir().unwrap();let authority=commonty_storage::boxes::DirStore::create(disk.path()).unwrap();
    // enough present dependencies to fill pages before the absent last one
    let digest=*blake3::hash(b"here").as_bytes();
    std::fs::create_dir_all(disk.path().join(format!("{prefix}pieces"))).unwrap();
    let mut deps:Vec<(String,[u8;32])>=(0..5000u32).map(|i|{let n=format!("{prefix}pieces/a{i:08x}");std::fs::write(disk.path().join(&n),b"here").unwrap();(n,digest)}).collect();
    deps.push((format!("{prefix}pieces/zz"),digest));
    let error=authority.commit_recovery(&name,&root,&deps).unwrap_err();
    assert!(error.to_string().contains("absent or corrupt"),"{error}");
    let pages=disk.path().join(".retained-v1/pin-pages");
    let left=std::fs::read_dir(&pages).map(|d|d.count()).unwrap_or(0);
    assert_eq!(left,0,"refused admission stranded pages under {}",pages.display());
}

// A box reads a commit's dependencies once: what an earlier commit pins is not
// read again, so a save does not have it read the whole library. What is new
// is, and refused when it is not what was named
#[cfg(target_os = "linux")]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_box_reads_only_what_is_new_to_a_commit() {
    let read = || std::fs::read_to_string("/proc/thread-self/io").unwrap().lines().find_map(|l| l.strip_prefix("rchar:")).unwrap().trim().parse::<u64>().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (client, _) = Client::init(dir.path(), "owner").unwrap();
    let commit = |before: Vec<String>, sequence| {
        let bytes = Envelope::create_covering(&client.cat, client.ring(), client.account(), client.device_key().as_ref(), false, vec![], before, sequence, vec![]).unwrap();
        (recovery::name(&bytes), bytes)
    };
    let disk = tempfile::tempdir().unwrap();
    let authority = commonty_storage::boxes::DirStore::create(disk.path()).unwrap();
    let (big, new) = (vec![7u8; 4 << 20], vec![8u8; 1 << 20]);
    let dep = |name: &str, bytes: &[u8]| (name.to_string(), *blake3::hash(bytes).as_bytes());
    authority.put("pieces/big", &big).unwrap();
    let (first, bytes) = commit(vec![], 1);
    authority.commit_recovery(&first, &bytes, &[dep("pieces/big", &big)]).unwrap();
    authority.put("pieces/new", &new).unwrap();
    let (second, bytes) = commit(vec![first.clone()], 2);
    let wrong = [dep("pieces/big", &big), dep("pieces/new", &big)];
    assert!(authority.commit_recovery(&second, &bytes, &wrong).is_err(), "what is new is read");
    let began = read();
    authority.commit_recovery(&second, &bytes, &[dep("pieces/big", &big), dep("pieces/new", &new)]).unwrap();
    let took = read() - began;
    assert!(took >= new.len() as u64 && took < big.len() as u64, "{took} bytes read for 1 MiB that is new");
    // gone all the same (a disk's fault): refused, not taken on the old word
    let held = disk.path().join(format!(".retained-v1/names/{}/{}", blake3::hash(b"pieces/big").to_hex(), blake3::hash(&big).to_hex()));
    std::fs::remove_file(held).unwrap();
    std::fs::remove_file(disk.path().join("pieces/big")).unwrap();
    let (third, bytes) = commit(vec![second], 3);
    assert!(authority.commit_recovery(&third, &bytes, &[dep("pieces/big", &big)]).is_err());
}
