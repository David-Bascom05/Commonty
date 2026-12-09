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

pub struct DiskServers {
    key: SigningKey,
    // each disk's number and its server, None where it could not be opened
    disks: Vec<(u64, Option<Arc<PieceServer>>)>,
}

impl DiskServers {
    pub fn new(key: SigningKey, disks: Vec<(u64, Option<Arc<PieceServer>>)>) -> DiskServers {
        DiskServers { key, disks }
    }

    // each disk's number, free and total bytes, and whether it is up
    pub fn report(&self) -> Vec<(u64, u64, u64, bool)> {
        self.disks
            .iter()
            .map(|(d, s)| match s.as_ref().map(|s| s.space()) {
                Some(Ok((f, t))) => (*d, f, t, true),
                _ => (*d, 0, 0, false),
            })
            .collect()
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
        if req.op == Op::Disks && req.disk == 0 {
            return Answer::ok(disks_body(&self.report())).seal(&self.key, &id);
        }
        match self.disks.iter().find(|(d, _)| *d == req.disk) {
            Some((_, Some(s))) => s.answer_opened(&req, &id),
            Some((_, None)) => Answer::status(Status::Failed, "that disk is down").seal(&self.key, &id),
            None => Answer::status(Status::NotFound, "no such disk").seal(&self.key, &id),
        }
    }
}
