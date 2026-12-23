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

/// One entry: its kind and length with a sum of their own, so a bad length is
/// never taken for a short file, then the body and a sum over all of it
pub fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(kind);
    w.varint(body.len() as u64);
    let head = crate::hash(&w.0);
    w.raw(&head[..4]);
    w.raw(body);
    let sum = crate::hash(&w.0);
    w.raw(&sum[..8]);
    w.0
}

/// A journal as read
pub struct Entries<'a> {
    /// the whole entries, from the start
    pub found: Vec<(u8, &'a [u8])>,
    /// how many bytes they take
    pub good: usize,
    /// what follows them is not what a cut-off write leaves: the journal is
    /// damaged, and nothing may be cut from it
    pub damaged: bool,
}

enum Next<'a> {
    Entry(u8, &'a [u8], usize),
    /// the start of an entry, as a write that did not finish leaves it
    Torn,
    Damaged,
}

fn next(rest: &[u8]) -> Next<'_> {
    // a file grown but never written reads as zeros
    if rest.iter().all(|b| *b == 0) {
        return Next::Torn;
    }
    let mut r = Reader(rest);
    let short = |r: &Reader| if r.0.len() < 10 { Next::Torn } else { Next::Damaged };
    let Some(kind) = r.u8() else { return Next::Torn };
    let Some(len) = r.varint() else { return short(&r) };
    let head = rest.len() - r.0.len();
    let Some(sum) = r.raw(4) else { return Next::Torn };
    if sum != &crate::hash(&rest[..head])[..4] {
        return Next::Damaged;
    }
    let Some(body) = usize::try_from(len).ok().and_then(|len| r.raw(len)) else { return Next::Torn };
    let end = rest.len() - r.0.len();
    let Some(sum) = r.raw(8) else { return Next::Torn };
    if sum != &crate::hash(&rest[..end])[..8] {
        // the last entry with its sum never written
        return if r.done() && sum.iter().all(|b| *b == 0) { Next::Torn } else { Next::Damaged };
    }
    Next::Entry(kind, body, end + 8)
}

pub fn entries(journal: &[u8]) -> Entries<'_> {
    let mut out = Entries { found: Vec::new(), good: 0, damaged: false };
    while out.good < journal.len() {
        match next(&journal[out.good..]) {
            Next::Entry(kind, body, len) => {
                out.found.push((kind, body));
                out.good += len;
            }
            Next::Torn => break,
            Next::Damaged => {
                out.damaged = true;
                break;
            }
        }
    }
    out
}
