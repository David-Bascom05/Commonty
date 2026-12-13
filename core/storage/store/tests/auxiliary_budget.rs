use commonty_storage::{Client,boxes::{MemStore,PieceStore},recovery};
use std::sync::Arc;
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
    store.put("shared-keys/remote.roots",&vec![0;2*limit]).unwrap();
    store.read_bytes.store(0,std::sync::atomic::Ordering::SeqCst);
    assert!(client.commit_recovery().is_err());
    assert!(store.read_bytes.load(std::sync::atomic::Ordering::SeqCst)<=limit as u64+1);
}
