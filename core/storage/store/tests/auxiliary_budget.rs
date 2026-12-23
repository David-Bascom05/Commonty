use commonty_storage::{Client,boxes::{MemStore,PieceStore},keys::Keys,recovery::{self,Envelope}};
use std::sync::Arc;
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn auxiliary_archives_refuse_before_unbounded_local_or_remote_reads() {
    let dir=tempfile::TempDir::new().unwrap();let (mut client,_)=Client::init(dir.path(),"auxiliary budget").unwrap();
    let limit=recovery::MAX_ENVELOPE/8;
    assert!(client.retain_recovery_auxiliary("shared-keys/large.roots",&vec![0;limit+1]).is_err());
    assert!(!dir.path().join("recovery-auxiliary/shared-keys/large.roots").exists());
    client.retain_recovery_auxiliary("shared-keys/small.roots",b"small").unwrap();
    let path=dir.path().join("recovery-auxiliary/shared-keys/sparse.roots");
    std::fs::File::create(&path).unwrap().set_len(1<<30).unwrap();
    assert!(client.commit_recovery().is_err());std::fs::remove_file(path).unwrap();
    let store=Arc::new(MemStore::retaining(64<<20));client.attach(100,"region","home","box",store.clone());
    // A signed manifest names the remote archive; the holder serves an oversized body.
    client.retain_recovery_auxiliary("shared-keys/remote.roots",b"remote").unwrap();
    std::fs::remove_file(dir.path().join("recovery-auxiliary/shared-keys/remote.roots")).unwrap();
    store.put("shared-keys/remote.roots",&vec![0;2*limit]).unwrap();
    store.read_bytes.store(0,std::sync::atomic::Ordering::SeqCst);
    assert!(client.commit_recovery().is_err());
    // the bounded archive read plus the small signed manifest
    assert!(store.read_bytes.load(std::sync::atomic::Ordering::SeqCst)<=limit as u64+4096);
}

fn newest_snapshot(store:&MemStore,keys:&Keys)->recovery::Snapshot {
    let newest=store.list(recovery::PREFIX).unwrap().into_iter().filter_map(|n|{let b=store.get(&n).ok()?;let (e,_)=Envelope::parse(&b).ok()?;Some((e.sequence,b))})
        .max_by_key(|(s,_)|*s).unwrap().1;
    Envelope::open_recovery_with(&newest,keys,&|p|store.get(&p.name()).map_err(|e|commonty_storage::Error::NotFound(e.to_string()))).unwrap()
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn holder_listed_archives_never_enter_the_signed_snapshot() {
    let dir=tempfile::TempDir::new().unwrap();let (mut client,secret)=Client::init(dir.path(),"auxiliary trust").unwrap();
    let store=Arc::new(MemStore::retaining(64<<20));client.attach(100,"region","home","box",store.clone());
    client.retain_recovery_auxiliary("shared-keys/mine.sealed",b"device archive").unwrap();
    client.retain_recovery_auxiliary("shared-keys/other.sealed",b"second archive").unwrap();
    // This device lost its local copies; the holder still has them.
    for name in ["mine.sealed","other.sealed"] {std::fs::remove_file(dir.path().join("recovery-auxiliary/shared-keys").join(name)).unwrap();}
    store.put("shared-keys/mine.sealed",b"device archive").unwrap();
    store.put("shared-keys/other.sealed",b"swapped by the holder").unwrap();
    store.put("shared-keys/injected.sealed",b"holder chosen").unwrap();
    store.put("shared-keys/injected.roots",b"holder chosen").unwrap();
    // A forged manifest under another key is never consulted; one under this
    // device's name but not signed by it is refused.
    let forged=serde_json::json!({"signer":client.device_key().public(),"sequence":99,
        "entries":{"shared-keys/injected.sealed":blake3::hash(b"holder chosen").as_bytes()},"signature":vec![0u8;64]});
    let own=format!("shared-keys/{}.manifest",hex::encode(client.device_key().public()));
    let local=dir.path().join("recovery-auxiliary").join(&own);
    std::fs::remove_file(&local).unwrap();
    let genuine=store.get(&own).unwrap();
    store.put(&own,&serde_json::to_vec(&forged).unwrap()).unwrap();
    client.commit_recovery().unwrap();
    let keys=Keys::from_recovery(&secret).unwrap();
    let snapshot=newest_snapshot(&store,&keys);
    assert!(snapshot.auxiliary.keys().all(|n|!n.contains("injected")),"{:?}",snapshot.auxiliary.keys().collect::<Vec<_>>());
    assert!(!snapshot.auxiliary.contains_key("shared-keys/mine.sealed"),"no trusted manifest yet");
    // With the genuine signed manifest back, exact-digest entries merge and swapped ones do not.
    store.put(&own,&genuine).unwrap();
    client.retain_recovery_auxiliary("shared-keys/third.sealed",b"forces a new acknowledgement").unwrap();
    std::fs::remove_file(&local).unwrap();
    store.put(&own,&genuine).unwrap();
    client.commit_recovery().unwrap();
    let snapshot=newest_snapshot(&store,&keys);
    assert_eq!(snapshot.auxiliary.get("shared-keys/mine.sealed").map(Vec::as_slice),Some(&b"device archive"[..]));
    assert!(!snapshot.auxiliary.contains_key("shared-keys/other.sealed"));
    assert!(snapshot.auxiliary.keys().all(|n|!n.contains("injected")));
}

#[test]
fn auxiliary_names_stay_flat() {
    let dir=tempfile::TempDir::new().unwrap();let (client,_)=Client::init(dir.path(),"auxiliary names").unwrap();
    for name in ["shared-keys/a/b.sealed","shared-keys/..","shared-keys/.","shared-keys/","other/x.sealed","shared-keys/x.manifest"] {
        assert!(client.retain_recovery_auxiliary(name,b"x").is_err(),"{name}");
    }
}
