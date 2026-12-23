//! A box that can be away, or so slow that catalogs get there and pieces do not.
#![allow(dead_code)]
use commonty_storage::boxes::{MemStore, PieceStore};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Account {
    Put,
    Read,
}

type Then = Box<dyn FnOnce() + Send>;

pub struct Door {
    pub inner: Arc<MemStore>,
    away: AtomicBool,
    slow: AtomicBool,
    // done once, right after the next account was put or read here
    then: Mutex<Option<(Account, Then)>>,
}

impl Door {
    pub fn new(inner: Arc<MemStore>) -> Arc<Door> {
        Arc::new(Door { inner, away: AtomicBool::new(false), slow: AtomicBool::new(false), then: Mutex::new(None) })
    }
    pub fn away(&self, on: bool) {
        self.away.store(on, Ordering::SeqCst);
    }
    pub fn slow(&self, on: bool) {
        self.slow.store(on, Ordering::SeqCst);
    }
    pub fn after(&self, what: Account, then: impl FnOnce() + Send + 'static) {
        *self.then.lock().unwrap() = Some((what, Box::new(then)));
    }
    fn done(&self, what: Account, name: &str) {
        let then = self.then.lock().unwrap().take_if(|t| t.0 == what && name == "account");
        if let Some((_, then)) = then {
            then();
        }
    }
    fn there(&self) -> io::Result<&MemStore> {
        if self.away.load(Ordering::SeqCst) { Err(io::Error::other("away")) } else { Ok(&self.inner) }
    }
}

impl PieceStore for Door {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let small = ["index/", "account", "rec/"].iter().any(|p| name.starts_with(p));
        if self.slow.load(Ordering::SeqCst) && !small {
            return Err(io::Error::other("the link is slow"));
        }
        self.there()?.put(name, bytes)?;
        self.done(Account::Put, name);
        Ok(())
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        let got = self.there()?.get(name);
        self.done(Account::Read, name);
        got
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.there()?.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.there()?.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.there()?.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.there()?.list(prefix)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.there()?.list_page(prefix, after, limit)
    }
    fn free(&self) -> io::Result<u64> {
        self.there()?.free()
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.there()?.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.there()?.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.there()?.takes_checkpoints()
    }
    fn retention_capability(&self) -> io::Result<bool> {
        self.there()?.retention_capability()
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> {
        self.there()?.commit_recovery(name, bytes, dependencies)
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> io::Result<()> {
        self.there()?.commit_recovery_listed(name, bytes, list)
    }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> {
        self.there()?.retention_protected(namespace)
    }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> {
        self.there()?.latch_protection(namespace)
    }
    fn protection_receipt(&self, namespace: &str) -> io::Result<Vec<u8>> {
        self.there()?.protection_receipt(namespace)
    }
    fn authority_key(&self) -> io::Result<[u8; 32]> {
        self.there()?.authority_key()
    }
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8; 32]> {
        self.there()?.shared_challenge(namespace)
    }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> io::Result<()> {
        self.there()?.authorize_shared(namespace, commit, authorization)
    }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> {
        self.there()?.retirement_proof(name)
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
        self.there()?.recovery_receipt(name, epoch)
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.there()?.admit_recovery_certificate(name, bytes)
    }
    fn reserve_capacity(&self, namespace: &str, desired_total_bytes: u64) -> io::Result<u64> {
        self.there()?.reserve_capacity(namespace, desired_total_bytes)
    }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> {
        self.there()?.capacity_grant(namespace)
    }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> {
        self.there()?.charged_usage(namespace)
    }
}
