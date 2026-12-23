//! One repair round's asks of the other boxes, so that a round has an end
//! whatever they do (docs/design/storage.md, Repair). A box that stops
//! answering while the round runs is not asked again in it: each ask of one
//! that has gone waits out the connection's time limits, 23 s in a house, and
//! up to 6 minutes for one that takes the connection and never answers. After
//! `Round::MOST` nobody is asked. What is not asked says so (boxes::NotAsked):
//! no clock starts or runs by it, and nothing is rebuilt or dropped for it;
//! the next round asks again.
use crate::boxes::{not_asked, says_absent, unasked, PieceStore};
use crate::recovery_list::ListRef;
use std::io::{self, ErrorKind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Round {
    end: Instant,
}

impl Round {
    // longer than a round that rebuilds full bundles over a slow line needs
    pub const MOST: Duration = Duration::from_secs(600);

    pub fn new(most: Duration) -> Round {
        Round { end: Instant::now() + most }
    }

    /// `store`, another box's, as this round asks it
    pub fn watch(&self, store: Arc<dyn PieceStore>) -> Arc<dyn PieceStore> {
        Arc::new(Watched { inner: store, end: self.end, gone: AtomicBool::new(false) })
    }
}

struct Watched {
    inner: Arc<dyn PieceStore>,
    end: Instant,
    gone: AtomicBool,
}

// the box's own signed answer, whatever it says
fn answered(e: &io::Error) -> bool {
    says_absent(e) || matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::InvalidInput | ErrorKind::Unsupported)
}

impl Watched {
    fn ask<T>(&self, ask: impl FnOnce(&dyn PieceStore) -> io::Result<T>) -> io::Result<T> {
        if self.gone.load(Ordering::SeqCst) {
            return Err(unasked("the box went away during this round".into()));
        }
        if Instant::now() >= self.end {
            return Err(unasked("the round is over".into()));
        }
        let r = ask(self.inner.as_ref());
        // no answer to this: is the box there at all? One that is, is asked on
        let lost = r.as_ref().is_err_and(|e| !answered(e) && !not_asked(e));
        if lost && self.inner.free().is_err_and(|e| !answered(&e)) {
            self.gone.store(true, Ordering::SeqCst);
            return Err(unasked("the box went away during this round".into()));
        }
        r
    }
}

impl PieceStore for Watched {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.ask(|s| s.put(name, bytes)) }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { self.ask(|s| s.get(name)) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> { self.ask(|s| s.get_range(name, offset, len)) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.ask(|s| s.exists(name)) }
    fn delete(&self, name: &str) -> io::Result<()> { self.ask(|s| s.delete(name)) }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> { self.ask(|s| s.list(prefix)) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> { self.ask(|s| s.list_page(prefix, after, limit)) }
    fn free(&self) -> io::Result<u64> { self.ask(|s| s.free()) }
    fn space(&self) -> io::Result<(u64, u64)> { self.ask(|s| s.space()) }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.ask(|s| s.disks()) }
    fn takes_checkpoints(&self) -> io::Result<bool> { self.ask(|s| s.takes_checkpoints()) }
    fn retention_capability(&self) -> io::Result<bool> { self.ask(|s| s.retention_capability()) }
    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8; 32])]) -> io::Result<()> { self.ask(|s| s.commit_recovery(name, bytes, dependencies)) }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &ListRef) -> io::Result<()> { self.ask(|s| s.commit_recovery_listed(name, bytes, list)) }
    fn retention_protected(&self, namespace: &str) -> io::Result<bool> { self.ask(|s| s.retention_protected(namespace)) }
    fn latch_protection(&self, namespace: &str) -> io::Result<()> { self.ask(|s| s.latch_protection(namespace)) }
    fn protection_receipt(&self, namespace: &str) -> io::Result<Vec<u8>> { self.ask(|s| s.protection_receipt(namespace)) }
    fn authority_key(&self) -> io::Result<[u8; 32]> { self.ask(|s| s.authority_key()) }
    fn shared_challenge(&self, namespace: &str) -> io::Result<[u8; 32]> { self.ask(|s| s.shared_challenge(namespace)) }
    fn authorize_shared(&self, namespace: &str, commit: [u8; 32], authorization: &[u8]) -> io::Result<()> { self.ask(|s| s.authorize_shared(namespace, commit, authorization)) }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> { self.ask(|s| s.retirement_proof(name)) }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> { self.ask(|s| s.recovery_receipt(name, epoch)) }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.ask(|s| s.admit_recovery_certificate(name, bytes)) }
    fn reserve_capacity(&self, namespace: &str, desired: u64) -> io::Result<u64> { self.ask(|s| s.reserve_capacity(namespace, desired)) }
    fn capacity_grant(&self, namespace: &str) -> io::Result<u64> { self.ask(|s| s.capacity_grant(namespace)) }
    fn charged_usage(&self, namespace: &str) -> io::Result<u64> { self.ask(|s| s.charged_usage(namespace)) }
}
