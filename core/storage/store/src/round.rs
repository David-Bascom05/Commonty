//! One repair round's asks of the other boxes, so that a round has an end
//! whatever they do (docs/design/storage.md, Repair). An ask of a box that has
//! gone waits out the connection's time limits, 23 s in a house; one of a box
//! that takes the connection and never answers, up to 6 minutes. So a box
//! that stops answering while the round runs, or that cost it a minute in
//! vain, is not asked again in it: each piece of it counts as not answered
//! for (`Away`). A whole piece that does not get through says only that the
//! line is slow: such a box is asked on.
//! After `Round::MOST`, the time lost to such boxes aside, nobody is asked
//! (`Over`), which says nothing of anyone: the next round goes on there.
use crate::boxes::{not_asked, says_absent, PieceStore};
use crate::recovery_list::ListRef;
use std::io::{self, ErrorKind};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Clock = Arc<dyn Fn() -> Duration + Send + Sync>;

#[derive(Clone)]
pub struct Round {
    most: Duration,
    clock: Clock,
    // spent waiting on boxes that did not answer
    vain: Arc<Mutex<Duration>>,
}

impl Round {
    // longer than a round that rebuilds full bundles over a slow line needs
    pub const MOST: Duration = Duration::from_secs(600);
    // what one box may cost a round in vain before it is given up on
    pub const VAIN: Duration = Duration::from_secs(60);

    pub fn new(most: Duration) -> Round {
        let start = Instant::now();
        Round::timed(most, Arc::new(move || start.elapsed()))
    }

    /// On another clock, a test's, which began at 0
    pub fn timed(most: Duration, clock: Clock) -> Round {
        Round { most, clock, vain: Arc::default() }
    }

    pub fn over(&self) -> bool {
        (self.clock)().saturating_sub(*self.vain.lock().unwrap_or_else(|e| e.into_inner())) >= self.most
    }

    /// `store`, another box's, as this round asks it
    pub fn watch(&self, store: Arc<dyn PieceStore>) -> Arc<dyn PieceStore> {
        Arc::new(Watched { inner: store, round: self.clone(), state: Mutex::default() })
    }
}

/// Asked in this round, and silent
#[derive(Debug)]
struct Away;
/// Not asked: the round is over
#[derive(Debug)]
struct Over;
impl std::fmt::Display for Away {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the box does not answer in this round")
    }
}
impl std::fmt::Display for Over {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the round is over")
    }
}
impl std::error::Error for Away {}
impl std::error::Error for Over {}

pub fn is_away(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|i| i.is::<Away>())
}

pub fn is_over(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|i| i.is::<Over>())
}

#[derive(Default)]
struct State {
    away: bool,
    vain: Duration,
}

struct Watched {
    inner: Arc<dyn PieceStore>,
    round: Round,
    state: Mutex<State>,
}

// nothing against the box: its own signed answer, whatever it says, or this
// one's word that it may not ask (the relay's budget)
pub(crate) fn answered(e: &io::Error) -> bool {
    says_absent(e) || not_asked(e) || matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::InvalidInput | ErrorKind::Unsupported)
}

// in an owner's space or in one already scoped to it
fn is_piece(name: &str) -> bool {
    name.starts_with("pieces/") || name.contains("/pieces/")
}

impl Watched {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ask<T>(&self, ask: impl Fn(&dyn PieceStore) -> io::Result<T>) -> io::Result<T> {
        self.ask_for(false, ask)
    }

    fn ask_for<T>(&self, whole_piece: bool, ask: impl Fn(&dyn PieceStore) -> io::Result<T>) -> io::Result<T> {
        if self.state().away {
            return Err(io::Error::new(ErrorKind::NotConnected, Away));
        }
        if self.round.over() {
            return Err(io::Error::new(ErrorKind::TimedOut, Over));
        }
        let from = (self.round.clock)();
        let r = ask(self.inner.as_ref());
        if r.as_ref().map_or_else(answered, |_| true) {
            return r;
        }
        // no answer to this: is the box there at all? Not asked after a small
        // ask that cost all it may
        let took = || (self.round.clock)().saturating_sub(from);
        let there = (whole_piece || took() < Round::VAIN) && self.inner.free().map_or_else(|e| answered(&e), |_| true);
        if whole_piece && there {
            return r;
        }
        let took = took();
        *self.round.vain.lock().unwrap_or_else(|e| e.into_inner()) += took;
        let mut state = self.state();
        state.vain += took;
        state.away = !there || state.vain >= Round::VAIN;
        if state.away {
            return Err(io::Error::new(ErrorKind::NotConnected, Away));
        }
        r
    }
}

impl PieceStore for Watched {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.ask_for(is_piece(name), |s| s.put(name, bytes)) }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { self.ask_for(is_piece(name), |s| s.get(name)) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> { self.ask(|s| s.get_range(name, offset, len)) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.ask(|s| s.exists(name)) }
    fn delete(&self, name: &str) -> io::Result<()> { self.ask(|s| s.delete(name)) }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> { self.ask(|s| s.list(prefix)) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> { self.ask(|s| s.list_page(prefix, after, limit)) }
    fn free(&self) -> io::Result<u64> { self.ask(|s| s.free()) }
    fn space(&self) -> io::Result<(u64, u64)> { self.ask(|s| s.space()) }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.ask(|s| s.disks()) }
    fn takes_checkpoints(&self) -> io::Result<bool> { self.ask(|s| s.takes_checkpoints()) }
    fn takes_records(&self) -> io::Result<bool> { self.ask(|s| s.takes_records()) }
    fn takes_later_kinds(&self) -> io::Result<bool> { self.ask(|s| s.takes_later_kinds()) }
    fn ask_again(&self) { self.inner.ask_again() }
    fn ask_again_hourly(&self) { self.inner.ask_again_hourly() }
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
