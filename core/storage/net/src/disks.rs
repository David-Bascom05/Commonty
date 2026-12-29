// A box serving all its data disks: one piece server a disk, each a place of
// its own (commonty_storage_core::disks), behind one key and one address. A
// request names its disk (wire.rs: CSQ1 is disk 0, CSQ2 any other); the
// Disks question is the box's, answered here. A disk that failed or is gone
// answers for itself only: the others keep serving.
use crate::server::PieceServer;
use crate::wire::{Answer, Key, Op, Request, Status, MOST_FRAME};
use commonty_storage::boxes::PieceStore;
use ed25519_dalek::SigningKey;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub trait Handle: Send + Sync {
    fn handle(&self, frame: &[u8]) -> Vec<u8>;
    // the answer, and the box of the list that signed the request when it
    // passed the destination, freshness and role checks (PieceServer::handle_seen)
    fn handle_seen(&self, frame: &[u8]) -> (Vec<u8>, Option<Key>) {
        (self.handle(frame), None)
    }
}

impl Handle for PieceServer {
    fn handle(&self, frame: &[u8]) -> Vec<u8> {
        PieceServer::handle(self, frame)
    }

    fn handle_seen(&self, frame: &[u8]) -> (Vec<u8>, Option<Key>) {
        PieceServer::handle_seen(self, frame)
    }
}

// each disk's number, free and total bytes, and whether it is up
pub type Report = Arc<dyn Fn() -> Vec<(u64, u64, u64, bool)> + Send + Sync>;

pub struct DiskServers {
    key: SigningKey,
    // each disk's number and its server, None where it could not be opened
    disks: Vec<(u64, Option<Arc<PieceServer>>)>,
    // where each disk's health is read (its pool's state), for disks that have one
    states: Vec<(u64, PathBuf)>,
    // what a guest's device asks (Op::Servers), where the box holds the
    // networks' records
    my_servers: std::sync::OnceLock<Arc<crate::my_servers::MyServers>>,
}

// A disk is up while its pool says it is whole enough to serve: a disk that
// failed under a running box keeps its directory, and only its pool knows
// (ZFS's kstat state: ONLINE, DEGRADED, or anything else). No state to read
// is a disk that is up; a state that cannot be read, one that is down.
pub fn healthy(state: Option<&Path>) -> bool {
    match state {
        None => true,
        Some(p) => std::fs::read_to_string(p).is_ok_and(|s| matches!(s.trim(), "ONLINE" | "DEGRADED")),
    }
}

// A disk's store that refuses everything while its disk is down
pub struct Watched {
    pub inner: Arc<dyn PieceStore>,
    pub state: PathBuf,
}

impl Watched {
    fn up(&self) -> io::Result<()> {
        if healthy(Some(&self.state)) {
            Ok(())
        } else {
            Err(io::Error::other("that disk is down"))
        }
    }
}

impl PieceStore for Watched {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.up()?;
        self.inner.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.up()?;
        self.inner.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.up()?;
        self.inner.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.up()?;
        self.inner.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.up()?;
        self.inner.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.up()?;
        self.inner.list(prefix)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.up()?;
        self.inner.list_page(prefix, after, limit)
    }
    fn free(&self) -> io::Result<u64> {
        self.up()?;
        self.inner.free()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.inner.takes_checkpoints()
    }
    fn takes_records(&self) -> io::Result<bool> {
        self.inner.takes_records()
    }
    fn takes_later_kinds(&self) -> io::Result<bool> {
        self.up()?;
        self.inner.takes_later_kinds()
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.up()?;
        self.inner.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.up()?;
        self.inner.disks()
    }
    fn retention_capability(&self) -> io::Result<bool> {
        self.up()?;
        self.inner.retention_capability()
    }
    fn commit_recovery(&self, name: &str, bytes: &[u8], deps: &[(String, [u8; 32])]) -> io::Result<()> {
        self.up()?;
        self.inner.commit_recovery(name, bytes, deps)
    }
    fn commit_recovery_listed(&self, name: &str, bytes: &[u8], list: &commonty_storage::recovery_list::ListRef) -> io::Result<()> {
        self.up()?;
        self.inner.commit_recovery_listed(name, bytes, list)
    }
    fn retention_protected(&self, ns: &str) -> io::Result<bool> {
        self.up()?;
        self.inner.retention_protected(ns)
    }
    fn latch_protection(&self, ns: &str) -> io::Result<()> {
        self.up()?;
        self.inner.latch_protection(ns)
    }
    fn protection_receipt(&self, ns: &str) -> io::Result<Vec<u8>> {
        self.up()?;
        self.inner.protection_receipt(ns)
    }
    fn authority_key(&self) -> io::Result<[u8; 32]> {
        self.up()?;
        self.inner.authority_key()
    }
    fn shared_challenge(&self, ns: &str) -> io::Result<[u8; 32]> {
        self.up()?;
        self.inner.shared_challenge(ns)
    }
    fn authorize_shared(&self, ns: &str, commit: [u8; 32], auth: &[u8]) -> io::Result<()> {
        self.up()?;
        self.inner.authorize_shared(ns, commit, auth)
    }
    fn retirement_proof(&self, name: &str) -> io::Result<Vec<u8>> {
        self.up()?;
        self.inner.retirement_proof(name)
    }
    fn recovery_receipt(&self, name: &str, epoch: u64) -> io::Result<Vec<u8>> {
        self.up()?;
        self.inner.recovery_receipt(name, epoch)
    }
    fn admit_recovery_certificate(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.up()?;
        self.inner.admit_recovery_certificate(name, bytes)
    }
    fn reserve_capacity(&self, ns: &str, desired: u64) -> io::Result<u64> {
        self.up()?;
        self.inner.reserve_capacity(ns, desired)
    }
    fn capacity_grant(&self, ns: &str) -> io::Result<u64> {
        self.up()?;
        self.inner.capacity_grant(ns)
    }
    fn charged_usage(&self, ns: &str) -> io::Result<u64> {
        self.up()?;
        self.inner.charged_usage(ns)
    }
}

impl DiskServers {
    // Each server answers the Disks question with the whole box's disks, once
    // the request passed every check a server makes (destination, caller,
    // freshness, policy): servers are given the report before they serve
    pub fn new(key: SigningKey, disks: Vec<(u64, Option<PieceServer>)>, states: Vec<(u64, PathBuf)>) -> DiskServers {
        let stores: Vec<(u64, Option<Arc<commonty_storage::boxes::DirStore>>, Option<PathBuf>)> = disks
            .iter()
            .map(|(d, s)| (*d, s.as_ref().map(|s| s.store.clone()), state_of(&states, *d).map(Path::to_path_buf)))
            .collect();
        let report: Report = Arc::new(move || {
            stores
                .iter()
                .map(|(d, s, state)| match s.as_ref().filter(|_| healthy(state.as_deref())).map(|s| s.space()) {
                    Some(Ok((f, t))) => (*d, f, t, true),
                    _ => (*d, 0, 0, false),
                })
                .collect()
        });
        let disks = disks
            .into_iter()
            .map(|(d, s)| {
                (
                    d,
                    s.map(|mut s| {
                        s.all_disks = Some(report.clone());
                        Arc::new(s)
                    }),
                )
            })
            .collect();
        DiskServers { key, disks, states, my_servers: Default::default() }
    }

    /// What answers a guest's device (Op::Servers); set once
    pub fn set_my_servers(&self, m: Arc<crate::my_servers::MyServers>) {
        let _ = self.my_servers.set(m);
    }

    fn up(&self, disk: u64) -> bool {
        healthy(state_of(&self.states, disk))
    }

    // the servers of the disks that are up, disk 0 first
    pub fn servers(&self) -> Vec<Arc<PieceServer>> {
        self.disks.iter().filter_map(|(_, s)| s.clone()).collect()
    }
}

fn state_of(states: &[(u64, PathBuf)], disk: u64) -> Option<&Path> {
    states.iter().find(|(d, _)| *d == disk).map(|(_, p)| p.as_path())
}

pub fn disks_body(report: &[(u64, u64, u64, bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (d, f, t, up) in report {
        out.extend_from_slice(&d.to_le_bytes());
        out.extend_from_slice(&f.to_le_bytes());
        out.extend_from_slice(&t.to_le_bytes());
        out.extend_from_slice(&(*up as u64).to_le_bytes());
    }
    out
}

pub fn parse_disks(body: &[u8]) -> Option<Vec<(u64, u64, u64, bool)>> {
    if body.len() % 32 != 0 || body.len() > commonty_storage_core::disks::MAX_DISKS as usize * 32 {
        return None;
    }
    let n = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    let mut seen = [false; commonty_storage_core::disks::MAX_DISKS as usize];
    for chunk in body.chunks(32) {
        let id = n(&chunk[..8]);
        if id >= commonty_storage_core::disks::MAX_DISKS || seen[id as usize] || n(&chunk[24..]) > 1 { return None; }
        seen[id as usize] = true;
    }
    Some(
        body.chunks(32)
            .map(|c| (n(&c[0..8]), n(&c[8..16]), n(&c[16..24]), n(&c[24..32]) != 0))
            .collect(),
    )
}

impl Handle for DiskServers {
    fn handle(&self, frame: &[u8]) -> Vec<u8> {
        self.handle_seen(frame).0
    }

    // the request for another box refused before any disk answers it, so a
    // box is seen only by a request a disk of this box took
    fn handle_seen(&self, frame: &[u8]) -> (Vec<u8>, Option<Key>) {
        if frame.len() > MOST_FRAME {
            return (Answer::status(Status::Bad, "too large").seal(&self.key, &[0; 32]), None);
        }
        let (req, id) = match Request::open(frame) {
            Ok(r) => r,
            Err(e) => return (Answer::status(Status::Bad, &e.to_string()).seal(&self.key, &[0; 32]), None),
        };
        // a request for another box is answered as such, whatever its disk
        if req.to != self.key.verifying_key().to_bytes() {
            return (Answer::status(Status::Refused, "meant for another box").seal(&self.key, &id), None);
        }
        // no disk's: the network records answer, or nobody
        if req.op == Op::Servers {
            let a = match self.my_servers.get() {
                Some(m) => m.answer(&req),
                None => Answer::status(Status::Refused, "no game servers here"),
            };
            return (a.seal(&self.key, &id), None);
        }
        // the box's question goes to a disk that is up, which checks it as
        // any request; with none up, the box can serve nothing
        if req.op == Op::Disks && req.disk == 0 {
            return match self.disks.iter().filter(|(d, _)| self.up(*d)).find_map(|(_, s)| s.as_ref()) {
                Some(s) => s.answer_opened_seen(&Request { disk: s.disk(), ..req }, &id),
                None => (Answer::status(Status::Failed, "no disk is up").seal(&self.key, &id), None),
            };
        }
        match self.disks.iter().find(|(d, _)| *d == req.disk) {
            Some((d, Some(s))) if self.up(*d) => s.answer_opened_seen(&req, &id),
            Some(_) => (Answer::status(Status::Failed, "that disk is down").seal(&self.key, &id), None),
            None => (Answer::status(Status::NotFound, "no such disk").seal(&self.key, &id), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::now;
    use commonty_storage::boxes::DirStore;

    #[test]
    fn hostile_disk_inventories_cannot_expand_the_poll_cache() {
        assert!(parse_disks(&vec![0; (commonty_storage_core::disks::MAX_DISKS as usize + 1) * 32]).is_none());
        assert!(parse_disks(&disks_body(&[(0,1,2,true), (0,1,2,true)])).is_none());
        assert!(parse_disks(&disks_body(&[(16,1,2,true)])).is_none());
        assert_eq!(parse_disks(&disks_body(&[(0,1,2,true), (1,1,2,false)])).unwrap().len(), 2);
    }

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    // a box with two disks, the second gone; key 9 is a sibling box (a peer)
    fn two_disks(dir: &std::path::Path) -> DiskServers {
        let b = key(1);
        let peer = key(9).verifying_key().to_bytes();
        let s = PieceServer::new(Arc::new(DirStore::create(dir).unwrap()), b.clone(), &[], &[peer], &[], 1 << 20);
        DiskServers::new(b, vec![(0, Some(s)), (1, None)], vec![])
    }

    fn ask(d: &DiskServers, from: &SigningKey, to: [u8; 32], time: u64) -> Answer {
        let mut r = Request::new(Op::Disks, "", 0, 0, to, vec![]);
        let frame = r.seal(from, time).unwrap();
        let (_, id) = Request::open(&frame).unwrap();
        Answer::open(&d.handle(&frame), &key(1).verifying_key().to_bytes(), &id).unwrap()
    }

    #[test]
    fn the_disks_question_is_checked_as_any_request() {
        let dir = tempfile::tempdir().unwrap();
        let d = two_disks(dir.path());
        let me = key(1).verifying_key().to_bytes();
        // a server takes nothing signed in its first second
        let t = now() + 1;
        // a sibling box is told both, the gone one down
        let a = ask(&d, &key(9), me, t);
        assert_eq!(a.status, Status::Ok);
        let disks = parse_disks(&a.body).unwrap();
        assert_eq!(disks.iter().map(|x| (x.0, x.3)).collect::<Vec<_>>(), vec![(0, true), (1, false)]);
        // a stranger, a stale request and one meant for another box are not
        assert_eq!(ask(&d, &key(5), me, t).status, Status::Refused);
        assert_eq!(ask(&d, &key(9), me, 1).status, Status::Stale);
        assert_eq!(ask(&d, &key(9), key(7).verifying_key().to_bytes(), t).status, Status::Refused);
        // and a request to the gone disk says so
        let mut r = Request::new(Op::Get, "pieces/ab/x", 0, 0, me, vec![]);
        r.disk = 1;
        let frame = r.seal(&key(9), t).unwrap();
        let (_, id) = Request::open(&frame).unwrap();
        let a = Answer::open(&d.handle(&frame), &me, &id).unwrap();
        assert_eq!(a.status, Status::Failed);
    }

    // a sibling box counts as seen only by a fresh request for this box
    // that a disk took: never one meant for another box, a replay, a
    // stranger's, nor the Disks question of one
    #[test]
    fn a_box_is_seen_only_by_a_request_a_disk_took() {
        let dir = tempfile::tempdir().unwrap();
        let d = two_disks(dir.path());
        let (me, sib) = (key(1).verifying_key().to_bytes(), key(9).verifying_key().to_bytes());
        let t = now() + 1;
        let frame = |by: u8, to: [u8; 32], disk: u64| {
            let mut r = Request::new(Op::Free, "", 0, 0, to, vec![]);
            r.disk = disk;
            r.seal(&key(by), t).unwrap()
        };
        let f = frame(9, me, 0);
        assert_eq!(d.handle_seen(&f).1, Some(sib));
        assert_eq!(d.handle_seen(&f).1, None, "a replay");
        assert_eq!(d.handle_seen(&frame(9, key(7).verifying_key().to_bytes(), 0)).1, None, "for another box");
        assert_eq!(d.handle_seen(&frame(5, me, 0)).1, None, "a stranger");
        assert_eq!(d.handle_seen(&frame(9, me, 1)).1, None, "a disk that is gone");
    }

    #[test]
    fn a_disk_whose_pool_failed_is_down_and_the_others_serve() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        let state = dir.path().join("state");
        std::fs::write(&state, "ONLINE\n").unwrap();
        let b = key(1);
        let peer = key(9).verifying_key().to_bytes();
        let server = |p: &Path, d| {
            PieceServer::new(Arc::new(DirStore::create(p).unwrap()), b.clone(), &[], &[peer], &[], 1 << 20).on_disk(d)
        };
        let d = DiskServers::new(b.clone(), vec![(0, Some(server(&one, 0))), (1, Some(server(&two, 1)))], vec![(1, state.clone())]);
        let me = b.verifying_key().to_bytes();
        let t = now() + 1;
        let ups = |d: &DiskServers| {
            parse_disks(&ask(d, &key(9), me, t).body).unwrap().iter().map(|x| x.3).collect::<Vec<_>>()
        };
        assert_eq!(ups(&d), vec![true, true]);
        std::fs::write(&state, "SUSPENDED\n").unwrap();
        assert_eq!(ups(&d), vec![true, false]);
        let w = Watched { inner: Arc::new(DirStore::open(&two).unwrap()), state: state.clone() };
        assert!(w.free().is_err());
        std::fs::write(&state, "ONLINE\n").unwrap();
        assert!(w.free().is_ok());
    }

    #[test]
    fn no_disk_up_serves_nothing() {
        let d = DiskServers::new(key(1), vec![(0, None)], vec![]);
        let me = key(1).verifying_key().to_bytes();
        assert_eq!(ask(&d, &key(9), me, now() + 1).status, Status::Failed);
    }
}
