use commonty_storage::{boxes::{DirStore,MemStore,PieceStore},Client,keys::Keys,recovery::{self,Envelope}};
use std::{sync::{Arc,atomic::Ordering},path::PathBuf};
use tempfile::TempDir;

fn attach(c:&mut Client,n:usize)->Vec<Arc<MemStore>> {
    (0..n).map(|i|{
        let store=Arc::new(MemStore::retaining(256<<20));
        c.attach(100+i as u64,"region",&format!("home{i}"),&format!("box{i}"),store.clone());
        store
    }).collect()
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn one_home_grows_to_protection_and_authority_latch_survives_local_marker_loss() {
    let dir=TempDir::new().unwrap();
    let (mut c,_)=Client::init(dir.path(),"owner").unwrap();
    let first=attach(&mut c,1).pop().unwrap();
    c.put("kept",b"first version").unwrap();
    let report=c.flush().unwrap();
    assert!(!c.protection_status().established,"{report:?}");
    assert!(!first.list(recovery::PREFIX).unwrap().is_empty());
    let mut stores=vec![first];
    for i in 1..3 {
        let store=Arc::new(MemStore::retaining(256<<20));
        c.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),store.clone());stores.push(store);
    }
    let report=c.flush().unwrap();
    assert!(c.protection_status().current_protected,"{report:?}");
    for store in &stores {assert!(store.retention_protected("").unwrap());}
    std::fs::remove_file(dir.path().join("recovery-protected")).unwrap();
    std::fs::remove_file(dir.path().join("recovery-bootstrap-witnesses")).unwrap();
    assert!(c.protection_status().established);
    stores[0].offline.store(true,Ordering::SeqCst);
    c.put("two-homes",b"additional charged copies preserve the guarantee").unwrap();
    c.flush().unwrap();
    assert!(c.protection_status().current_protected);
    stores[1].offline.store(true,Ordering::SeqCst);
    c.put("new",b"pending under degraded capacity").unwrap();
    let _=c.flush();
    assert!(c.protection_status().established);
    assert!(!c.protection_status().current_protected);
    assert_eq!(c.get("kept").unwrap(),b"first version");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn protected_delete_and_purge_preserve_recovery_metadata_and_piece_pins() {
    let dir=TempDir::new().unwrap();
    let (mut c,key)=Client::init(dir.path(),"owner").unwrap();
    let stores=attach(&mut c,3);
    c.put("kept",b"undo this deletion").unwrap();
    c.flush().unwrap();
    assert!(c.protection_status().current_protected);
    let keys=Keys::from_recovery(&key).unwrap();
    let name=stores[0].list(recovery::PREFIX).unwrap().pop().unwrap();
    let bytes=stores[0].get(&name).unwrap();
    let snapshot=Envelope::open_recovery(&bytes,&keys).unwrap();
    c.delete("kept").unwrap();c.purge("kept","kept").unwrap();c.flush().unwrap();
    let _=c.gc();
    let version=snapshot.catalog.index.versions.iter().find(|v|!v.deleted).unwrap();
    let mut restored=Vec::new();
    snapshot.restore(version,&|name|stores.iter().filter_map(|s|s.get(name).ok()).collect(),&mut restored).unwrap();
    assert_eq!(restored,b"undo this deletion");
    assert!(stores[0].delete(&name).is_err());
}

#[cfg(unix)]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn offline_export_needs_only_recovery_key_and_surviving_disks_and_never_mutates_sources() {
    let dir=TempDir::new().unwrap();let disks=TempDir::new().unwrap();let out=TempDir::new().unwrap();
    let (mut c,key)=Client::init(dir.path(),"owner").unwrap();
    let mut paths=Vec::new();
    for i in 0..3 {
        let path=disks.path().join(format!("disk{i}"));
        let authority=Arc::new(DirStore::create_local(&path).unwrap());
        let socket=disks.path().join(format!("authority{i}.sock"));
        let listener=std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move||commonty_storage::retention_rpc::serve_listener(listener,
            vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority,0)))]).unwrap());
        let store=Arc::new(DirStore::remote(&path,&socket,0));
        c.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),store);paths.push(path);
    }
    c.put("folder/file",b"original bytes").unwrap();let report=c.flush().unwrap();
    assert!(c.protection_status().current_protected,"{report:?}");
    c.put("folder/file",b"replacement bytes").unwrap();c.flush().unwrap();
    c.delete("folder/file").unwrap();c.purge("folder/file","folder/file").unwrap();c.flush().unwrap();
    drop(c);std::fs::remove_dir_all(dir.path()).unwrap();
    let surviving:Vec<PathBuf>=paths.into_iter().skip(1).collect();
    let before:Vec<_>=surviving.iter().map(|p|DirStore::reading(p).unwrap().retained_versions().unwrap()).collect();
    let destination=out.path().join("restored");
    let count=recovery::export(&surviving,&Keys::from_recovery(&key).unwrap(),&destination).unwrap();
    assert_eq!(count,2);
    let mut contents=std::fs::read_dir(&destination).unwrap().map(|d|std::fs::read(d.unwrap().path().join("folder/file")).unwrap()).collect::<Vec<_>>();
    contents.sort();assert_eq!(contents,vec![b"original bytes".to_vec(),b"replacement bytes".to_vec()]);
    let after:Vec<_>=surviving.iter().map(|p|DirStore::reading(p).unwrap().retained_versions().unwrap()).collect();
    assert_eq!(before,after);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn zero_sample_never_reports_success_or_refreshes_success_time() {
    let dir=TempDir::new().unwrap();let (mut c,_)=Client::init(dir.path(),"owner").unwrap();
    attach(&mut c,3);c.clock=Some(100);
    let empty=c.verify_recovery_sample(16).unwrap();assert!(empty.skipped);assert!(!empty.success);assert_eq!(empty.last_success,0);
    c.put("file",b"sample me").unwrap();c.flush().unwrap();
    let checked=c.verify_recovery_sample(1).unwrap();assert!(checked.success);assert_eq!(checked.last_success,100);
    c.clock=Some(200);
    let skipped=c.verify_recovery_sample(0).unwrap();assert!(skipped.skipped);assert!(!skipped.success);assert_eq!(skipped.last_success,100);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn signed_certificates_reject_omitted_groups_replay_and_forged_receipts() {
    use commonty_storage::recovery_certificate::Certificate;
    let dir=TempDir::new().unwrap();let (mut c,_)=Client::init(dir.path(),"owner").unwrap();
    let stores=attach(&mut c,3);c.put("file",b"authenticated dependency").unwrap();c.flush().unwrap();
    assert!(c.protection_status().current_protected);
    let cert:Certificate=stores[0].list("recovery/certificates/").unwrap().iter()
        .map(|name|serde_json::from_slice::<Certificate>(&stores[0].get(name).unwrap()).unwrap()).find(|cert|!cert.upgrade).unwrap();
    let commit=stores[0].get(&format!("{}{}",recovery::PREFIX,hex::encode(cert.commit))).unwrap();
    cert.verify_for_envelope(&commit).unwrap();
    let mut forged=cert.clone();forged.receipts[0].dependencies.clear();assert!(forged.verify().is_err());
    let mut replay=cert.clone();replay.commit=[42;32];assert!(replay.verify().is_err());
    let signer=c.device_key();
    let omitted=Certificate::issue(cert.owner,cert.commit,cert.assignment.clone(),vec![],vec![],cert.receipts.clone(),signer.as_ref()).unwrap();
    assert!(omitted.verify_for_envelope(&commit).is_err(),"even a valid owner signature cannot omit the immutable envelope requirements");
    let mut duplicated=cert.receipts.clone();duplicated.push(duplicated[0].clone());
    assert!(Certificate::issue(cert.owner,cert.commit,cert.assignment.clone(),cert.requirements.clone(),cert.groups.clone(),duplicated,signer.as_ref()).is_err());
    let mut stale=cert.receipts.clone();stale[0].assignment_epoch+=1;
    assert!(Certificate::issue(cert.owner,cert.commit,cert.assignment,cert.requirements,cert.groups,stale,signer.as_ref()).is_err());
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn synthetic_round_trip_excludes_each_home_and_failure_preserves_prior_success() {
    let dir=TempDir::new().unwrap();let (mut c,_)=Client::init(dir.path(),"owner").unwrap();
    let stores=attach(&mut c,3);c.clock=Some(100);
    c.put("user",b"private bytes").unwrap();c.flush().unwrap();
    let sample=c.verify_recovery_synthetic().unwrap();assert!(sample.success);assert_eq!(sample.last_success,100);
    let cipher=c.verify_recovery_ciphertext().unwrap();assert!(cipher.success);
    stores[0].offline.store(true,Ordering::SeqCst);c.clock=Some(200);
    assert!(c.verify_recovery_synthetic().is_err());
    let failed:commonty_storage::client::VerificationStatus=serde_json::from_slice(&std::fs::read(dir.path().join("recovery-synthetic-verification")).unwrap()).unwrap();
    assert!(!failed.success);assert_eq!(failed.last_success,100);assert_eq!(failed.checked_at,200);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn recovered_account_is_best_effort_until_a_box_holds_the_latch_then_never_falls_back() {
    let original=tempfile::tempdir().unwrap();let (mut c,key)=Client::init(original.path(),"owner").unwrap();
    let stores=attach(&mut c,3);c.put("protected",b"old independent homes").unwrap();c.flush().unwrap();
    assert!(c.protection_status().established);drop(c);std::fs::remove_dir_all(original.path()).unwrap();
    let restored=tempfile::tempdir().unwrap();let mut recovered=Client::recover(restored.path(),"replacement",&key).unwrap();
    assert!(!recovered.protection_status().established,"no box seen yet: best effort");
    let new=attach(&mut recovered,1).pop().unwrap();assert!(!new.retention_protected("").unwrap());
    assert!(!recovered.protection_status().established,"an unlatched box is no evidence of protection");
    assert!(recovered.status().warnings.iter().any(|w|w.starts_with("BEST EFFORT")));
    recovered.attach(200,"region","home0","box0",stores[0].clone());
    assert!(recovered.protection_status().established,"a box holding the latch establishes protection");
    stores[0].offline.store(true,Ordering::SeqCst);
    assert!(recovered.protection_status().established,"the latch box away: never falls back");
    recovered.put("new",b"must await original policy and sufficient topology").unwrap();
    let _=recovered.flush();
    assert!(recovered.protection_status().established);assert!(recovered.protection_status().pending);
    drop(recovered);
    assert!(Client::open(restored.path()).unwrap().protection_status().established,"kept across restarts");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn recovered_device_reaching_only_an_unlatched_box_learns_protection_from_the_signed_account() {
    let original=tempfile::tempdir().unwrap();let (mut c,key)=Client::init(original.path(),"owner").unwrap();
    let stores=attach(&mut c,3);c.put("protected",b"old independent homes").unwrap();c.flush().unwrap();
    assert!(c.protection_status().current_protected);
    assert!(commonty_storage::account::Account::decode(&stores[0].get("account").unwrap()).unwrap().protected(),
        "reaching protection is written into the signed account");
    drop(c);
    // a box holding the account but no latch (added later, or away at the latch)
    let unlatched=Arc::new(MemStore::retaining(256<<20));
    unlatched.put("account",&stores[0].get("account").unwrap()).unwrap();
    let restored=tempfile::tempdir().unwrap();let mut recovered=Client::recover(restored.path(),"replacement",&key).unwrap();
    recovered.attach(300,"region","home9","box9",unlatched.clone());
    let _=recovered.sync();
    assert!(!unlatched.retention_protected("").unwrap());
    assert!(recovered.protection_status().established,"the signed account says protected");
    recovered.put("new",b"never lands at best effort").unwrap();let _=recovered.flush();
    assert!(recovered.protection_status().pending);
    assert!(unlatched.list("pieces/").unwrap().is_empty(),"no unprotected piece was written");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_box_that_cannot_be_asked_is_unknown_only_until_the_device_confirms_its_chain() {
    let original=tempfile::tempdir().unwrap();let (mut c,key)=Client::init(original.path(),"owner").unwrap();
    let store=attach(&mut c,1).pop().unwrap();c.put("old",b"one house").unwrap();c.flush().unwrap();c.sync().unwrap();drop(c);
    let restored=tempfile::tempdir().unwrap();let mut recovered=Client::recover(restored.path(),"replacement",&key).unwrap();
    recovered.attach(100,"region","home0","box0",store.clone());
    // no chain yet: an unreachable box might hold the latch
    store.offline.store(true,Ordering::SeqCst);
    assert_eq!(recovered.protection_state().unwrap(),commonty_storage::client::Protection::Unknown);
    assert!(recovered.protection_status().established && recovered.protection_status().pending,"unknown is never best effort");
    assert!(recovered.status().warnings.iter().any(|w|w.starts_with("PROTECTION UNKNOWN")));
    store.offline.store(false,Ordering::SeqCst);
    recovered.sync().unwrap();
    assert_eq!(recovered.protection_state().unwrap(),commonty_storage::client::Protection::BestEffort,"nothing was latched meanwhile");
    // with the signed chain, the unmarked account decides: a box away blocks nothing
    store.offline.store(true,Ordering::SeqCst);
    assert_eq!(recovered.protection_state().unwrap(),commonty_storage::client::Protection::BestEffort);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_device_that_saw_the_mark_stays_protected_and_refuses_a_stale_chain() {
    let original=tempfile::tempdir().unwrap();let (mut c,key)=Client::init(original.path(),"owner").unwrap();
    let stores=attach(&mut c,1);c.put("first",b"before protection").unwrap();c.flush().unwrap();c.sync().unwrap();
    let unmarked=stores[0].get("account").unwrap();
    assert!(!commonty_storage::account::Account::decode(&unmarked).unwrap().protected());
    let mut stores=stores;
    for i in 1..3 {let s=Arc::new(MemStore::retaining(256<<20));c.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),s.clone());stores.push(s);}
    c.commit_recovery().unwrap();c.sync().unwrap();
    assert!(commonty_storage::account::Account::decode(&stores[0].get("account").unwrap()).unwrap().protected());
    drop(c);
    let restored=tempfile::tempdir().unwrap();let mut recovered=Client::recover(restored.path(),"replacement",&key).unwrap();
    recovered.attach(100,"region","home0","box0",stores[0].clone());recovered.sync().unwrap();
    assert!(recovered.account().protected());
    drop(recovered);
    // the local latch gone, the latched boxes away, one box serving the old unmarked chain
    std::fs::remove_file(restored.path().join("recovery-protected")).unwrap();
    let stale=Arc::new(MemStore::retaining(256<<20));stale.put("account",&unmarked).unwrap();
    let mut again=Client::open(restored.path()).unwrap();
    again.attach(300,"region","home9","box9",stale.clone());
    let _=again.sync();
    assert!(again.account().protected(),"the older unmarked chain is refused");
    assert_eq!(again.protection_state().unwrap(),commonty_storage::client::Protection::Established);
    assert!(commonty_storage::account::Account::decode(&stale.get("account").unwrap()).unwrap().protected(),
        "the stale box is given the marked chain");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_recovering_device_with_the_latched_boxes_down_waits() {
    let original=tempfile::tempdir().unwrap();let (mut c,key)=Client::init(original.path(),"owner").unwrap();
    let mut stores=attach(&mut c,1);c.put("first",b"before protection").unwrap();c.flush().unwrap();c.sync().unwrap();
    let unmarked=stores[0].get("account").unwrap();
    for i in 1..3 {let s=Arc::new(MemStore::retaining(256<<20));c.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),s.clone());stores.push(s);}
    c.commit_recovery().unwrap();c.sync().unwrap();drop(c);
    // a box that missed the protection serves the old chain; a latched box is down
    let missed=Arc::new(MemStore::retaining(256<<20));missed.put("account",&unmarked).unwrap();
    let restored=tempfile::tempdir().unwrap();let mut recovered=Client::recover(restored.path(),"replacement",&key).unwrap();
    recovered.attach(300,"region","home9","box9",missed.clone());
    recovered.attach(101,"region","home1","box1",stores[1].clone());
    stores[1].offline.store(true,Ordering::SeqCst);
    let _=recovered.sync();
    assert!(!recovered.account().protected());
    assert_eq!(recovered.protection_state().unwrap(),commonty_storage::client::Protection::Unknown,"a chain learned with a box away decides nothing");
    recovered.put("new",b"waits").unwrap();let _=recovered.flush();
    assert!(missed.list("pieces/").unwrap().is_empty(),"nothing placed at best effort");
    // the box answers: its latch and its marked chain decide
    stores[1].offline.store(false,Ordering::SeqCst);
    let _=recovered.sync();
    assert_eq!(recovered.protection_state().unwrap(),commonty_storage::client::Protection::Established);
}

#[test]
fn an_established_device_keeps_saving_with_a_box_away() {
    let dir=tempfile::tempdir().unwrap();let (mut c,_)=Client::init(dir.path(),"owner").unwrap();
    // two homes: too few for protection, so best effort
    let stores=attach(&mut c,2);c.put("old",b"two houses").unwrap();c.flush().unwrap();c.sync().unwrap();
    assert!(!c.protection_status().established);
    stores[1].offline.store(true,Ordering::SeqCst);
    assert_eq!(c.protection_state().unwrap(),commonty_storage::client::Protection::BestEffort);
    c.put("new",b"saved while a box is away").unwrap();c.flush().unwrap();
    assert!(!c.protection_status().established);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn supplied_owner_keys_take_protection_from_the_boxes() {
    let original=tempfile::tempdir().unwrap();let (mut owner,key)=Client::init(original.path(),"owner").unwrap();
    let stores=attach(&mut owner,3);owner.put("file",b"protected").unwrap();owner.flush().unwrap();
    assert!(owner.protection_status().established);
    let imported=tempfile::tempdir().unwrap();
    let mut c=Client::init_keys_with(imported.path(),"import",&Keys::from_recovery(&key).unwrap(),
        Arc::new(commonty_storage::keys::FileDeviceKey::from_secret([91;32])), commonty_storage::FleetConfig::TOOL).unwrap();
    assert!(!c.protection_status().established);
    c.attach(100,"region","home0","box0",stores[0].clone());
    assert!(c.protection_status().established);assert!(c.protection_status().pending);
}

#[test]
fn recovered_one_home_account_stays_best_effort_and_saves() {
    let original=tempfile::tempdir().unwrap();let (mut c,key)=Client::init(original.path(),"owner").unwrap();
    let store=attach(&mut c,1).pop().unwrap();c.put("old",b"one house").unwrap();c.flush().unwrap();c.sync().unwrap();
    assert!(!c.protection_status().established);drop(c);
    let restored=tempfile::tempdir().unwrap();let mut recovered=Client::recover(restored.path(),"replacement",&key).unwrap();
    recovered.attach(100,"region","home0","box0",store.clone());recovered.sync().unwrap();
    assert!(!recovered.protection_status().established);
    assert_eq!(recovered.get("old").unwrap(),b"one house");
    recovered.put("new",b"still saved").unwrap();recovered.flush().unwrap();
    assert!(!recovered.protection_status().established);assert!(!store.retention_protected("").unwrap());
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn stale_original_creator_cannot_bootstrap_again_through_new_holders() {
    fn copy(source:&std::path::Path,dest:&std::path::Path) {
        std::fs::create_dir_all(dest).unwrap();
        for entry in std::fs::read_dir(source).unwrap() {
            let entry=entry.unwrap();let target=dest.join(entry.file_name());
            if entry.file_type().unwrap().is_dir(){copy(&entry.path(),&target);}
            else{std::fs::copy(entry.path(),target).unwrap();}
        }
    }
    let original=TempDir::new().unwrap();let stale_dir=TempDir::new().unwrap();
    let (mut active,_)=Client::init(original.path(),"creator").unwrap();
    let anchor=attach(&mut active,1).pop().unwrap();
    active.put("existing",b"complete surviving bytes").unwrap();
    active.flush().unwrap();active.save().unwrap();
    assert!(!active.protection_established());
    copy(original.path(),stale_dir.path());
    let fresh=Arc::new(MemStore::retaining(256<<20));
    // Give the new holder all data: failure must be the missing policy
    // witness, not unavailable file contents or an incomplete new upload.
    for name in anchor.list("pieces/").unwrap(){fresh.put(&name,&anchor.get(&name).unwrap()).unwrap();}
    for i in 1..3 {
        active.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),Arc::new(MemStore::retaining(256<<20)));
    }
    let report=active.flush().unwrap();assert!(active.protection_status().current_protected,"{report:?}");
    anchor.offline.store(true,Ordering::SeqCst);
    let mut stale=Client::open(stale_dir.path()).unwrap();
    stale.attach(200,"region","new-home","new-holder",fresh.clone());
    for bundle in stale.cat.bundles.values_mut() {
        if let Some(stripe)=&mut bundle.stripe {for holder in &mut stripe.holders{holder.place=200;}}
    }
    assert!(!stale.protection_established(),"the stale creator cannot discover hidden remote latches");
    let error=stale.commit_recovery().unwrap_err().to_string();
    assert!(error.contains("pinned bootstrap authority"),"{error}");
    assert!(stale.protection_status().pending);
    assert!(!fresh.retention_protected("").unwrap());
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn new_shared_key_archive_invalidates_acknowledgement_until_committed() {
    let dir=TempDir::new().unwrap();let (mut c,_)=Client::init(dir.path(),"owner").unwrap();
    let stores=attach(&mut c,3);c.put("file",b"protected").unwrap();c.flush().unwrap();
    assert!(c.protection_status().current_protected);
    c.retain_recovery_auxiliary("shared-keys/device.sealed",b"new opaque key archive").unwrap();
    assert!(!c.protection_status().current_protected);
    stores[0].offline.store(true,Ordering::SeqCst);
    stores[1].offline.store(true,Ordering::SeqCst);
    assert!(c.commit_recovery().is_err());assert!(!c.protection_status().current_protected);
    stores[0].offline.store(false,Ordering::SeqCst);
    stores[1].offline.store(false,Ordering::SeqCst);
    c.commit_recovery().unwrap();assert!(c.protection_status().current_protected);
}


struct InterruptedAuthority {
    inner:Arc<MemStore>,
    hidden:std::sync::Mutex<Option<String>>,
    reject_final:std::sync::atomic::AtomicBool,
    // there, and too busy to serve a piece
    busy:std::sync::atomic::AtomicBool,
}
impl InterruptedAuthority {
    fn said(&self)->std::io::Result<()>{if self.busy.load(Ordering::SeqCst){Err(std::io::Error::other("unavailable"))}else{Ok(())}}
}
impl PieceStore for InterruptedAuthority {
    fn put(&self,n:&str,b:&[u8])->std::io::Result<()>{self.inner.put(n,b)}
    fn get(&self,n:&str)->std::io::Result<Vec<u8>>{
        if n.starts_with("pieces/"){self.said()?;}
        self.inner.get(n)
    }
    fn get_range(&self,n:&str,o:u64,l:u64)->std::io::Result<Vec<u8>>{self.inner.get_range(n,o,l)}
    fn exists(&self,n:&str)->std::io::Result<bool>{self.inner.exists(n)}
    fn delete(&self,n:&str)->std::io::Result<()>{self.inner.delete(n)}
    fn list(&self,p:&str)->std::io::Result<Vec<String>>{self.inner.list(p).map(|v|v.into_iter().filter(|n|self.hidden.lock().unwrap().as_ref()!=Some(n)).collect())}
    fn free(&self)->std::io::Result<u64>{self.inner.free()}
    fn space(&self)->std::io::Result<(u64,u64)>{self.inner.space()}
    fn retention_capability(&self)->std::io::Result<bool>{self.said()?;self.inner.retention_capability()}
    fn authority_key(&self)->std::io::Result<[u8;32]>{self.inner.authority_key()}
    fn retention_protected(&self,n:&str)->std::io::Result<bool>{self.inner.retention_protected(n)}
    fn latch_protection(&self,n:&str)->std::io::Result<()>{self.inner.latch_protection(n)}
    fn protection_receipt(&self,n:&str)->std::io::Result<Vec<u8>>{self.inner.protection_receipt(n)}
    fn commit_recovery(&self,n:&str,b:&[u8],d:&[(String,[u8;32])])->std::io::Result<()>{self.inner.commit_recovery(n,b,d)}
    fn commit_recovery_listed(&self,n:&str,b:&[u8],l:&commonty_storage::recovery_list::ListRef)->std::io::Result<()>{self.inner.commit_recovery_listed(n,b,l)}
    fn recovery_receipt(&self,n:&str,e:u64)->std::io::Result<Vec<u8>>{self.inner.recovery_receipt(n,e)}
    fn reserve_capacity(&self,n:&str,b:u64)->std::io::Result<u64>{self.inner.reserve_capacity(n,b)}
    fn capacity_grant(&self,n:&str)->std::io::Result<u64>{self.inner.capacity_grant(n)}
    fn charged_usage(&self,n:&str)->std::io::Result<u64>{self.inner.charged_usage(n)}
    fn admit_recovery_certificate(&self,n:&str,b:&[u8])->std::io::Result<()>{
        let cert:commonty_storage::recovery_certificate::Certificate=serde_json::from_slice(b).unwrap();
        if cert.protected && !cert.upgrade && self.reject_final.load(Ordering::SeqCst){return Err(std::io::Error::other("interrupted final publication"));}
        self.inner.admit_recovery_certificate(n,b)
    }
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
    fn retirement_proof(&self, _: &str) -> std::io::Result<Vec<u8>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn hidden_history_prevents_upgrade_until_the_exact_old_envelope_is_visible() {
    let dir=TempDir::new().unwrap();let (mut client,_)=Client::init(dir.path(),"owner").unwrap();
    let authority=Arc::new(InterruptedAuthority{inner:Arc::new(MemStore::retaining(256<<20)),hidden:std::sync::Mutex::new(None),reject_final:std::sync::atomic::AtomicBool::new(false),busy:Default::default()});
    client.attach(100,"region","home0","box0",authority.clone());
    client.put("old",b"retained before growth").unwrap();client.flush().unwrap();
    let old=authority.list(recovery::PREFIX).unwrap().pop().unwrap();
    client.delete("old").unwrap();client.purge("old","old").unwrap();client.flush().unwrap();
    // A recovered device has no independent local copy of this old envelope;
    // a dishonest listing must still not defeat the custodian's inventory.
    std::fs::remove_file(dir.path().join("recovery-journal").join(old.rsplit('/').next().unwrap())).unwrap();
    *authority.hidden.lock().unwrap()=Some(old.clone());
    for i in 1..3{client.attach(100+i,"region",&format!("home{i}"),&format!("box{i}"),Arc::new(MemStore::retaining(256<<20)));}
    assert!(client.commit_recovery().is_err());
    assert!(!authority.retention_protected("").unwrap());
    assert!(!client.protection_status().current_protected);
    *authority.hidden.lock().unwrap()=None;
    client.commit_recovery().unwrap();assert!(client.protection_status().current_protected);
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn interrupted_final_publication_resumes_after_anchor_latch_without_downgrading() {
    let dir=TempDir::new().unwrap();let (mut client,_)=Client::init(dir.path(),"owner").unwrap();
    let stores:Vec<_>=(0..3).map(|_|Arc::new(InterruptedAuthority{inner:Arc::new(MemStore::retaining(256<<20)),hidden:std::sync::Mutex::new(None),reject_final:std::sync::atomic::AtomicBool::new(true),busy:Default::default()})).collect();
    client.attach(100,"region","home0","box0",stores[0].clone());
    client.put("old",b"survives an interrupted transition").unwrap();client.flush().unwrap();
    for (i,store) in stores.iter().enumerate().take(3).skip(1){client.attach(100+i as u64,"region",&format!("home{i}"),&format!("box{i}"),store.clone());}
    assert!(client.commit_recovery().is_err());
    assert!(stores[0].retention_protected("").unwrap());
    assert!(client.protection_status().established);assert!(!client.protection_status().current_protected);
    for store in &stores{store.reject_final.store(false,Ordering::SeqCst);}
    client.commit_recovery().unwrap();assert!(client.protection_status().current_protected);
    assert_eq!(client.get("old").unwrap(),b"survives an interrupted transition");
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn failed_retained_history_revalidation_invalidates_ack_even_when_live_state_is_unchanged() {
    let dir=TempDir::new().unwrap();let (mut client,_)=Client::init(dir.path(),"owner").unwrap();
    let stores=attach(&mut client,3);
    client.put("old",b"only retained history remains").unwrap();client.flush().unwrap();
    client.delete("old").unwrap();client.purge("old","old").unwrap();client.flush().unwrap();
    assert!(client.protection_status().current_protected);
    stores[0].offline.store(true,Ordering::SeqCst);stores[1].offline.store(true,Ordering::SeqCst);
    assert!(client.commit_recovery().is_err());assert!(client.protection_status().established);
    assert!(!client.protection_status().current_protected);
    drop(client);let mut client=Client::open(dir.path()).unwrap();
    assert!(client.protection_status().established);assert!(!client.protection_status().current_protected);
    for (i,store) in stores.into_iter().enumerate(){store.offline.store(false,Ordering::SeqCst);client.attach(100+i as u64,"region",&format!("home{i}"),&format!("box{i}"),store);}
    client.commit_recovery().unwrap();assert!(client.protection_status().current_protected);
}

// A box too busy to serve its piece has not lost it: the commit then signed a
// placement without that box, and wrote the piece to another
#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn a_box_too_busy_to_serve_a_piece_is_not_placed_around() {
    use commonty_storage::stripe::{stripe_name,Stripe};
    let dir=TempDir::new().unwrap();let (mut client,_)=Client::init(dir.path(),"owner").unwrap();
    let stores:Vec<_>=(0..4).map(|_|Arc::new(InterruptedAuthority{inner:Arc::new(MemStore::retaining(256<<20)),hidden:std::sync::Mutex::new(None),reject_final:Default::default(),busy:Default::default()})).collect();
    let join=|client:&mut Client|for (i,store) in stores.iter().enumerate(){client.attach(100+i as u64,"region",&format!("home{i}"),&format!("box{i}"),store.clone());};
    join(&mut client);
    client.set_ratio("/",2,1).unwrap();
    client.put("kept",&vec![7u8;300_000]).unwrap();client.flush().unwrap();
    client.commit_recovery().unwrap();assert!(client.protection_status().current_protected);
    let st=client.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let name=stripe_name(&st.bundle,st.k,st.m);
    let placed=||->std::collections::BTreeSet<(u64,u64)>{
        let newest=stores.iter().filter_map(|s|Stripe::decode(&s.inner.get(&name).ok()?).ok()).max_by_key(|s|s.rev).unwrap();
        newest.holders.iter().map(|h|(h.piece,h.place)).collect()
    };
    let pieces=||stores.iter().map(|s|s.inner.list("pieces/").unwrap().len()).collect::<Vec<_>>();
    let (was,held)=(placed(),pieces());
    // a device just started has checked nothing yet
    drop(client);let mut client=Client::open(dir.path()).unwrap();join(&mut client);
    let busy=st.holders[0].place as usize-100;
    stores[busy].busy.store(true,Ordering::SeqCst);
    let _=client.commit_recovery();
    assert_eq!(placed(),was,"no placement signed around the busy box");
    assert_eq!(pieces(),held,"and no piece written elsewhere");
    stores[busy].busy.store(false,Ordering::SeqCst);
    client.commit_recovery().unwrap();
    assert!(client.protection_status().current_protected);
    assert_eq!(placed(),was);
    assert_eq!(client.get("kept").unwrap(),vec![7u8;300_000]);
    // One that never answers holds a commit back for repair's ten minutes and
    // no longer, a device started again meanwhile or not: the piece goes to
    // another box, and the silent copy stays in the owner's record
    stores[busy].busy.store(true,Ordering::SeqCst);
    let began=2_000_000u64;
    for (after,done) in [(0,false),(599,false),(600,true)] {
        drop(client);client=Client::open(dir.path()).unwrap();client.clock=Some(began+after);join(&mut client);
        let committed=client.commit_recovery().is_ok();
        assert_eq!((after,committed,placed()==was),(after,done,!done));
    }
    assert!(client.protection_status().current_protected);
    let keep=commonty_storage::stripe::keep_name(&st.bundle,st.k,st.m);
    let kept=stores.iter().filter_map(|s|commonty_storage::stripe::Keep::decode(&s.inner.get(&keep).ok()?).ok()).max_by_key(|k|k.rev).unwrap();
    assert!(kept.kept.iter().any(|h|h.piece==st.holders[0].piece&&h.place==st.holders[0].place),"the silent copy is still kept");
}
