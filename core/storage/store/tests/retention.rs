use commonty_storage::boxes::{DirStore, Faults, PieceStore};
use std::sync::Arc;

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn overwritten_and_deleted_values_remain_recoverable_without_delete_capture() {
    let dir = tempfile::tempdir().unwrap();
    let store = DirStore::create(dir.path()).unwrap();
    store.put("o/owner/index/device", b"first catalog and encrypted keys").unwrap();
    let before = store.retained_versions().unwrap();
    assert_eq!(before.len(), 1);
    store.put("o/owner/index/device", b"new catalog").unwrap();
    // Simulate the live name disappearing without a deletion callback.
    std::fs::remove_file(dir.path().join("o/owner/index/device")).unwrap();
    let reader = DirStore::reading(dir.path()).unwrap();
    assert_eq!(reader.retained_versions().unwrap().len(), 2);
    assert_eq!(reader.read_retained(&before[0].name, &before[0].digest).unwrap(), b"first catalog and encrypted keys");
    assert!(!reader.list("").unwrap().iter().any(|n| n.starts_with(".retained-v1")));
    for op in [reader.put(".retained-v1/bootstrapped", b"bad"), reader.delete(".retained-v1/bootstrapped"), reader.get(".retained-v1/bootstrapped").map(|_| ())] {
        assert_eq!(op.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    }
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn reopening_a_legacy_store_preserves_existing_values_before_mutation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("commonty-box"), b"legacy").unwrap();
    std::fs::create_dir(dir.path().join("index")).unwrap();
    std::fs::write(dir.path().join("index/device"), b"legacy catalog").unwrap();
    let store = DirStore::open(dir.path()).unwrap();
    store.delete("index/device").unwrap();
    let records = store.retained_versions().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(store.read_retained(&records[0].name, &records[0].digest).unwrap(), b"legacy catalog");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn values_from_an_old_writer_after_bootstrap_are_captured_before_mutation() {
    let dir = tempfile::tempdir().unwrap();
    let store = DirStore::create(dir.path()).unwrap();
    // Emulate an older binary writing after the migration marker exists.
    std::fs::write(dir.path().join("legacy-delete"), b"legacy deleted value").unwrap();
    std::fs::write(dir.path().join("legacy-overwrite"), b"legacy replaced value").unwrap();
    store.delete("legacy-delete").unwrap();
    store.put("legacy-overwrite", b"new").unwrap();
    let values: Vec<_> = store.retained_versions().unwrap().iter()
        .map(|v| store.read_retained(&v.name, &v.digest).unwrap()).collect();
    assert!(values.contains(&b"legacy deleted value".to_vec()));
    assert!(values.contains(&b"legacy replaced value".to_vec()));
    assert!(values.contains(&b"new".to_vec()));
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
#[cfg(unix)]
fn separate_writable_handles_preserve_each_accepted_value() {
    let dir = tempfile::tempdir().unwrap();
    let a = DirStore::create(dir.path()).unwrap();
    let b = DirStore::open(dir.path()).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| { for n in 0..20 { a.put("catalog", format!("a{n}").as_bytes()).unwrap(); } });
        scope.spawn(|| { for n in 0..20 { b.put("catalog", format!("b{n}").as_bytes()).unwrap(); } });
    });
    assert_eq!(a.retained_versions().unwrap().len(), 40);
    assert!(a.list("tmp/").unwrap().is_empty());
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
#[cfg(unix)]
fn concurrent_creates_use_one_stable_writer_lock() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    let start = std::sync::Barrier::new(8);
    let inodes = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..8).map(|n| {
            let (start, root) = (&start, dir.path());
            scope.spawn(move || {
                start.wait();
                let store = DirStore::create(root).unwrap();
                store.put("catalog", format!("value{n}").as_bytes()).unwrap();
                std::fs::metadata(root.join("commonty-box")).unwrap().ino()
            })
        }).collect();
        jobs.into_iter().map(|job| job.join().unwrap()).collect::<Vec<_>>()
    });
    assert!(inodes.iter().all(|inode| *inode == inodes[0]));
    assert_eq!(DirStore::reading(dir.path()).unwrap().retained_versions().unwrap().len(), 8);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn recovery_source_is_read_only_and_export_cannot_overwrite_or_write_inside_it() {
    let source = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let store = DirStore::create(source.path()).unwrap();
    store.put("catalog", b"encrypted recovery metadata").unwrap();
    let record = store.retained_versions().unwrap().remove(0);
    let reader = DirStore::reading(source.path()).unwrap();
    assert!(reader.put("catalog", b"bad").is_err());
    assert!(reader.delete("catalog").is_err());
    assert!(reader.export_retained(&record.name, &record.digest, &source.path().join("new")).is_err());
    let destination = output.path().join("blob");
    reader.export_retained(&record.name, &record.digest, &destination).unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), b"encrypted recovery metadata");
    assert!(reader.export_retained(&record.name, &record.digest, &destination).is_err());
    assert_eq!(reader.get("catalog").unwrap(), b"encrypted recovery metadata");
}

#[test]
fn reading_authority_identity_needs_no_writable_marker() {
    let source = tempfile::tempdir().unwrap();
    let store = DirStore::create(source.path()).unwrap();
    let identity = store.authority_key().unwrap();
    drop(store);
    let reader = DirStore::reading(source.path()).unwrap();
    // Once opened read-only, reading the identity must not reopen the marker
    // for a writable lock (read-only mounts reject that open).
    std::fs::remove_file(source.path().join("commonty-box")).unwrap();
    assert_eq!(reader.authority_key().unwrap(), identity);
    assert!(!source.path().join("commonty-box").exists());
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn every_write_interruption_preserves_old_recovery_and_success_has_new_recovery() {
    let mut completed = false;
    for failure in 0..100 {
        let dir = tempfile::tempdir().unwrap();
        let faults = Arc::new(Faults::default());
        let store = DirStore::create(dir.path()).unwrap().with_faults(faults.clone());
        store.put("index/device", b"old").unwrap();
        let old = store.retained_versions().unwrap()[0].clone();
        faults.crash_after(failure);
        let result = store.put("index/device", b"new");
        faults.disarm();
        let reader = DirStore::open(dir.path()).unwrap();
        assert_eq!(reader.read_retained(&old.name, &old.digest).unwrap(), b"old");
        if result.is_ok() {
            assert_eq!(reader.get("index/device").unwrap(), b"new");
            assert_eq!(reader.retained_versions().unwrap().len(), 2);
            assert!(failure > 5);
            completed = true;
            break;
        }
        let current = reader.get("index/device").unwrap();
        assert!(current == b"old" || current == b"new");
    }
    assert!(completed, "write did not complete within fault sweep");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn every_new_name_interruption_leaves_previous_recovery_enumerable() {
    let mut completed = false;
    for failure in 0..100 {
        let dir = tempfile::tempdir().unwrap();
        let faults = Arc::new(Faults::default());
        let store = DirStore::create(dir.path()).unwrap().with_faults(faults.clone());
        store.put("index/old-device", b"old catalog").unwrap();
        let old = store.retained_versions().unwrap()[0].clone();
        faults.crash_after(failure);
        let result = store.put("index/new-device", b"new catalog");
        faults.disarm();

        // Reading does not clean up orphan directories or temporary files.
        // Recovery must still work on an untouched copy of the stopped disk.
        let reader = DirStore::reading(dir.path()).unwrap();
        let records = reader.retained_versions().unwrap();
        assert!(records.contains(&old), "old recovery hidden at fault {failure}");
        assert_eq!(reader.read_retained(&old.name, &old.digest).unwrap(), b"old catalog");
        assert_eq!(reader.get("index/old-device").unwrap(), b"old catalog");
        if result.is_ok() {
            assert_eq!(records.len(), 2);
            assert_eq!(reader.get("index/new-device").unwrap(), b"new catalog");
            assert!(failure > 5);
            completed = true;
            break;
        }
    }
    assert!(completed, "new-name write did not complete within fault sweep");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn missing_mapping_for_a_committed_reference_is_reported_as_corruption() {
    let dir = tempfile::tempdir().unwrap();
    let store = DirStore::create(dir.path()).unwrap();
    store.put("index/device", b"catalog").unwrap();
    let key = blake3::hash(b"index/device").to_hex();
    std::fs::remove_file(dir.path().join(format!(".retained-v1/names/{key}/name"))).unwrap();
    // Unlike an empty interrupted directory, this contains a version link.
    // Silently skipping it would hide damaged recovery metadata.
    assert!(store.retained_versions().is_err());
}

#[cfg(unix)]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn live_names_and_retained_versions_share_payload_storage() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    let store = DirStore::create(dir.path()).unwrap();
    store.put("pieces/a", b"one payload").unwrap();
    store.put("pieces/a", b"one payload").unwrap();
    assert!(store.list("tmp/").unwrap().is_empty());
    store.put("pieces/b", b"one payload").unwrap();
    let a = std::fs::metadata(dir.path().join("pieces/a")).unwrap();
    let b = std::fs::metadata(dir.path().join("pieces/b")).unwrap();
    assert_eq!(a.ino(), b.ino());
    assert!(a.nlink() >= 5, "object + two retained references + two live aliases");
    store.delete("pieces/a").unwrap();
    store.delete("pieces/b").unwrap();
    for record in store.retained_versions().unwrap() {
        assert_eq!(store.read_retained(&record.name, &record.digest).unwrap(), b"one payload");
    }
}

#[cfg(unix)]
#[test]
fn ordinary_names_cannot_follow_a_symlink_into_retained_storage() {
    let dir = tempfile::tempdir().unwrap();
    let store = DirStore::create(dir.path()).unwrap();
    store.put("index/device", b"keep").unwrap();
    std::os::unix::fs::symlink(dir.path().join(".retained-v1"), dir.path().join("alias")).unwrap();
    assert!(store.put("alias/bootstrapped", b"bad").is_err());
    assert!(store.delete("alias/bootstrapped").is_err());
    assert!(store.list("alias/").is_err());
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn authority_pins_signed_recovery_dependencies_and_receipts_survive_restart() {
    use commonty_storage::{Client, boxes::MemStore, recovery, recovery_certificate::Receipt, retention_rpc::{Client as RpcClient,Disk,Op}};
    let source=tempfile::tempdir().unwrap();
    let (mut client,_)=Client::init(source.path(),"authority-test").unwrap();
    let memory=Arc::new(MemStore::retaining(64<<20));
    client.attach(1,"region","home","box",memory.clone());
    client.put("document",b"actual recovery data").unwrap();client.flush().unwrap();
    let commit=memory.list(recovery::PREFIX).unwrap().pop().unwrap();
    let envelope=memory.get(&commit).unwrap();
    let receipt:Receipt=serde_json::from_slice(&memory.recovery_receipt(&commit,1).unwrap()).unwrap();
    assert!(!receipt.dependencies.is_empty());
    let prefix=format!("o/{}/",hex::encode(receipt.owner));
    let root=tempfile::tempdir().unwrap();let store=Arc::new(DirStore::create_local(root.path()).unwrap());
    let disk=Disk::new(store.clone(),1<<20);
    let requests=RpcClient::new("unused".into(),0);
    let mut dependencies=Vec::new();
    for (name,digest) in &receipt.dependencies {
        let full=format!("{prefix}{name}");
        disk.dispatch(requests.request(Op::Put,&full),&memory.get(name).unwrap()).unwrap();
        dependencies.push((full,*digest));
    }
    let full_commit=format!("{prefix}{commit}");
    let mut request=requests.request(Op::Commit,&full_commit);request.dependencies=dependencies.clone();
    disk.dispatch(request,&envelope).unwrap();
    let dep=&dependencies[0].0;let original=store.get(dep).unwrap();
    disk.dispatch(requests.request(Op::Delete,dep),&[]).unwrap();
    assert_eq!(store.get(dep).unwrap(),original,"logical deletion cannot make pinned recovery data unreadable");
    assert!(disk.dispatch(requests.request(Op::Put,dep),b"corrupt").is_err());
    assert!(disk.dispatch(requests.request(Op::Delete,&full_commit),&[]).is_err());
    let own=store.authority_key().unwrap();drop(disk);drop(store);
    let reopened=DirStore::open(root.path()).unwrap();
    assert_eq!(own,reopened.authority_key().unwrap());
    let signed:Receipt=serde_json::from_slice(&reopened.recovery_receipt(&full_commit,7).unwrap()).unwrap();
    assert!(signed.verify());assert_eq!(signed.authority,own);
    assert_eq!(signed.dependencies,receipt.dependencies,"receipt names must strip exactly the authenticated owner prefix");
    assert_eq!(reopened.get(dep).unwrap(),original);
    assert!(reopened.put(dep,b"old binary corrupt write").is_err());
    // A privileged fault can replace the live alias without touching the
    // independently retained original. Repair must restore that exact original.
    let live=root.path().join(dep);
    std::fs::remove_file(&live).unwrap();std::fs::write(&live,b"corrupt live alias").unwrap();
    reopened.delete(dep).unwrap();assert_eq!(reopened.get(dep).unwrap(),original);
    reopened.put("pieces/shared-content-alias",&original).unwrap();
    // If the retained object is damaged too, no destructive cleanup is allowed.
    let digest=hex::encode(dependencies[0].1);
    std::fs::remove_file(&live).unwrap();std::fs::write(&live,b"last evidence").unwrap();
    std::fs::write(root.path().join(format!(".retained-v1/objects/{digest}")),b"corrupt archive").unwrap();
    assert!(reopened.delete(dep).is_err());
    assert_eq!(reopened.get(dep).unwrap(),b"last evidence");
    assert!(reopened.put(dep,b"wrong restoration").is_err());
    reopened.put(dep,&original).unwrap();
    assert_eq!(reopened.get(dep).unwrap(),original);
    assert_eq!(reopened.read_retained(dep,&digest).unwrap(),original);
    assert_eq!(reopened.read_retained("pieces/shared-content-alias",&digest).unwrap(),original,
        "all immutable references can read the same verified restored content");
    let signed:Receipt=serde_json::from_slice(&reopened.recovery_receipt(&full_commit,7).unwrap()).unwrap();
    assert_eq!(signed.dependencies,receipt.dependencies,"repair cannot change pinned obligations");

}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn authority_serializes_capacity_promises_and_refuses_reserve_consumption() {
    use commonty_storage::retention_rpc::{Client as RpcClient,Disk,Op};
    let root=tempfile::tempdir().unwrap();let store=Arc::new(DirStore::create_local(root.path()).unwrap());
    let disk=Disk::new(store.clone(),u64::MAX);let requests=RpcClient::new("unused".into(),0);
    // a box of 2 MiB: the real authority would count this disk's room
    let grants=commonty_storage::boxes::MemStore::modelled(2<<20);
    let barrier=std::sync::Barrier::new(2);
    let successes=std::thread::scope(|scope| {
        let jobs:Vec<_>=(0..2).map(|n| {let (grants,barrier)=(&grants,&barrier);scope.spawn(move || {
            barrier.wait();grants.reserve_capacity(&format!("o/owner{n}"),1500<<10).is_ok()
        })}).collect();jobs.into_iter().map(|job|usize::from(job.join().unwrap())).sum::<usize>()
    });
    assert_eq!(successes,1,"concurrent absolute grants cannot promise the same remaining capacity twice");
    assert!(disk.dispatch(requests.request(Op::Put,"o/owner0/large"),&vec![0;3<<20]).is_err());
    assert!(!store.exists("o/owner0/large").unwrap());
}
