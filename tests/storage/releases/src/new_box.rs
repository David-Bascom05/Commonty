// a box of a set size over this tree's store, with its retention service or without
use super::storage::boxes::{DirStore, PieceStore};
use super::storage::recovery_list::ListRef;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct Sized {
    pub inner: DirStore,
    pub away: AtomicBool,
}
impl Sized {
    fn up(&self) -> io::Result<&DirStore> {
        if self.away.load(Ordering::SeqCst) { Err(io::ErrorKind::NotConnected.into()) } else { Ok(&self.inner) }
    }
}
impl PieceStore for Sized {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.up()?.put(name, bytes) }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { self.up()?.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> { self.up()?.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.up()?.exists(name) }
    fn delete(&self, name: &str) -> io::Result<()> { self.up()?.delete(name) }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> { self.up()?.list(prefix) }
    fn list_page(&self,prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> { self.up()?.list_page(prefix, after, limit) }
    fn free(&self) -> io::Result<u64> { self.up().map(|_| 1 << 40) }
    fn space(&self) -> io::Result<(u64, u64)> { self.free().map(|f| (f, 1 << 41)) }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.up()?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { self.up()?.takes_checkpoints() }
    fn retention_capability(&self) -> io::Result<bool> { self.up()?.retention_capability() }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> { self.up()?.commit_recovery(name, bytes, dependencies) }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &ListRef) -> io::Result<()> { self.up()?.commit_recovery_listed(name, bytes, list) }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> { self.up()?.retention_protected(namespace) }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> { self.up()?.latch_protection(namespace) }
    fn protection_receipt(&self, namespace: &str) -> io::Result<Vec<u8>> { self.up()?.protection_receipt(namespace) }
    fn authority_key(&self) -> io::Result<[u8; 32]> { self.up()?.authority_key() }
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8; 32]> { self.up()?.shared_challenge(namespace) }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> io::Result<()> { self.up()?.authorize_shared(namespace, commit, authorization) }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> { self.up()?.retirement_proof(name) }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> { self.up()?.recovery_receipt(name, epoch) }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.up()?.admit_recovery_certificate(name, bytes) }
    fn reserve_capacity(&self, namespace: &str, desired_total_bytes: u64) -> io::Result<u64> { self.up()?.reserve_capacity(namespace, desired_total_bytes) }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> { self.up()?.capacity_grant(namespace) }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> { self.up()?.charged_usage(namespace) }
}
pub fn make(root: &std::path::Path, service: bool) -> Sized {
    let inner = if service {
        let authority = Arc::new(DirStore::create_local(root).unwrap());
        while !authority.reconcile_accounting().unwrap() {}
        let socket = root.with_extension("sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || super::storage::retention_rpc::serve_listener(listener, vec![Some(Arc::new(super::storage::retention_rpc::Disk::new(authority, 0)))]));
        DirStore::remote(root, &socket, 0)
    } else {
        DirStore::create(root).unwrap()
    };
    Sized { inner, away: AtomicBool::new(false) }
}
