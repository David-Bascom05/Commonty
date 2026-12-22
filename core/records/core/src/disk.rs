//! The device's own journal: entries appended, then synced. A write is
//! confirmed only after `sync`; a crash may lose or tear what came after the
//! last one.
use crate::codec::{Reader, Writer};
use std::io;

pub trait Disk {
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn sync(&mut self) -> io::Result<()>;
    fn read(&self) -> io::Result<Vec<u8>>;
    /// swaps the whole journal at once: after a crash it is the old or the new
    fn replace(&mut self, bytes: &[u8]) -> io::Result<()>;
}

/// One entry, framed so a torn tail is told from a whole one
pub fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(kind);
    w.bytes(body);
    let sum = crate::hash(&w.0);
    w.raw(&sum[..8]);
    w.0
}

/// The whole entries of a journal, stopping at the first torn or altered one,
/// and how many bytes they take
pub fn entries(journal: &[u8]) -> (Vec<(u8, &[u8])>, usize) {
    let mut out = Vec::new();
    let mut r = Reader(journal);
    let mut good = 0;
    while !r.done() {
        let start = journal.len() - r.0.len();
        let Some((kind, body)) = r.u8().and_then(|k| Some((k, r.bytes()?))) else { break };
        let end = journal.len() - r.0.len();
        let Some(sum) = r.raw(8) else { break };
        if sum != &crate::hash(&journal[start..end])[..8] {
            break;
        }
        out.push((kind, body));
        good = end + 8;
    }
    (out, good)
}
