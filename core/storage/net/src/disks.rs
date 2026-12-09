// A box serving all its data disks: one piece server a disk, each a place of
// its own (commonty_storage_core::disks), behind one key and one address. A
// request names its disk (wire.rs: CSQ1 is disk 0, CSQ2 any other); the
// Disks question is the box's, answered here. A disk that failed or is gone
// answers for itself only: the others keep serving.
use crate::server::PieceServer;
use crate::wire::{Answer, Op, Request, Status, MOST_FRAME};
use ed25519_dalek::SigningKey;
use std::sync::Arc;

pub trait Handle: Send + Sync {
    fn handle(&self, frame: &[u8]) -> Vec<u8>;
}

impl Handle for PieceServer {
    fn handle(&self, frame: &[u8]) -> Vec<u8> {
        PieceServer::handle(self, frame)
    }
}

// each disk's number, free and total bytes, and whether it is up
pub type Report = Arc<dyn Fn() -> Vec<(u64, u64, u64, bool)> + Send + Sync>;

pub struct DiskServers {
    key: SigningKey,
    // each disk's number and its server, None where it could not be opened
    disks: Vec<(u64, Option<Arc<PieceServer>>)>,
}

impl DiskServers {
    // Each server answers the Disks question with the whole box's disks, once
    // the request passed every check a server makes (destination, caller,
    // freshness, policy): servers are given the report before they serve
    pub fn new(key: SigningKey, disks: Vec<(u64, Option<PieceServer>)>) -> DiskServers {
        let stores: Vec<(u64, Option<Arc<commonty_storage::boxes::DirStore>>)> =
            disks.iter().map(|(d, s)| (*d, s.as_ref().map(|s| s.store.clone()))).collect();
        let report: Report = Arc::new(move || {
            stores
                .iter()
                .map(|(d, s)| match s.as_ref().map(|s| commonty_storage::boxes::PieceStore::space(s.as_ref())) {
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
        DiskServers { key, disks }
    }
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
    if body.len() % 32 != 0 {
        return None;
    }
    let n = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    Some(
        body.chunks(32)
            .map(|c| (n(&c[0..8]), n(&c[8..16]), n(&c[16..24]), n(&c[24..32]) != 0))
            .collect(),
    )
}

impl Handle for DiskServers {
    fn handle(&self, frame: &[u8]) -> Vec<u8> {
        if frame.len() > MOST_FRAME {
            return Answer::status(Status::Bad, "too large").seal(&self.key, &[0; 32]);
        }
        let (req, id) = match Request::open(frame) {
            Ok(r) => r,
            Err(e) => return Answer::status(Status::Bad, &e.to_string()).seal(&self.key, &[0; 32]),
        };
        // the box's question goes to a disk that is up, which checks it as
        // any request; with none up, the box can serve nothing
        if req.op == Op::Disks && req.disk == 0 {
            return match self.disks.iter().find_map(|(_, s)| s.as_ref()) {
                Some(s) => s.answer_opened(&Request { disk: s.disk(), ..req }, &id),
                None => Answer::status(Status::Failed, "no disk is up").seal(&self.key, &id),
            };
        }
        match self.disks.iter().find(|(d, _)| *d == req.disk) {
            Some((_, Some(s))) => s.answer_opened(&req, &id),
            Some((_, None)) => Answer::status(Status::Failed, "that disk is down").seal(&self.key, &id),
            None => Answer::status(Status::NotFound, "no such disk").seal(&self.key, &id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::now;
    use commonty_storage::boxes::DirStore;

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    // a box with two disks, the second gone; key 9 is a sibling box (a peer)
    fn two_disks(dir: &std::path::Path) -> DiskServers {
        let b = key(1);
        let peer = key(9).verifying_key().to_bytes();
        let s = PieceServer::new(Arc::new(DirStore::create(dir).unwrap()), b.clone(), &[], &[peer], &[], 1 << 20);
        DiskServers::new(b, vec![(0, Some(s)), (1, None)])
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

    #[test]
    fn no_disk_up_serves_nothing() {
        let d = DiskServers::new(key(1), vec![(0, None)]);
        let me = key(1).verifying_key().to_bytes();
        assert_eq!(ask(&d, &key(9), me, now() + 1).status, Status::Failed);
    }
}
