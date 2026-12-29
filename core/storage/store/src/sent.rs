//! What the folder a person writes in sent and has no answer to yet
//! (docs/design/files-drive.md, What a quit leaves), kept in `sent/` on this
//! device so a program that stops there can ask what became of it. Each entry
//! is on the disk before the change it tells of is made. It holds names, so it
//! is sealed as a file saved while locked is (inbox.rs), to a key a locked
//! device has.
use crate::boxes::atomic_write;
use crate::codec::{Reader, Writer};
use crate::inbox::locked_key;
use crate::keys::{seal_to, Ring};
use crate::Error;
use commonty_storage_core::inbox::takes;
use std::fs;
use std::path::Path;

pub const SENT: &str = "sent";
const MAGIC: &[u8; 8] = b"CTYSENT1";

// each entry's file is named by its place in the order
fn entries(dir: &Path) -> Result<Vec<u64>, Error> {
    let mut all: Vec<u64> = match fs::read_dir(dir.join(SENT)) {
        Ok(rd) => rd.collect::<Result<Vec<_>, _>>()?.iter().filter_map(|e| u64::from_str_radix(e.file_name().to_str()?, 16).ok()).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e.into()),
    };
    all.sort_unstable();
    Ok(all)
}

fn name(n: u64) -> String {
    format!("{SENT}/{n:016x}")
}

/// One entry after those there, on the disk when this returns
pub fn add(dir: &Path, entry: &[u8]) -> Result<(), Error> {
    let (gen, public) = locked_key(dir)?;
    let mut w = Writer::default();
    w.raw(MAGIC);
    w.u64(gen);
    w.raw(&seal_to(&public, entry)?);
    let n = entries(dir)?.last().map_or(0, |n| n.saturating_add(1));
    Ok(atomic_write(dir, &name(n), &w.buf, None)?)
}

/// Every entry, in the order they were added; one that does not open is empty.
/// What it told of is then as never sent, which can leave a copy too many and
/// never one too few
pub(crate) fn read(dir: &Path, ring: &Ring) -> Result<Vec<Vec<u8>>, Error> {
    let mut out = Vec::new();
    for n in entries(dir)? {
        let bytes = fs::read(dir.join(name(n)))?;
        out.push(open(ring, &bytes).unwrap_or_default());
    }
    Ok(out)
}

fn open(ring: &Ring, bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(bytes);
    if r.raw(8)? != MAGIC {
        return Err(Error::Corrupt("sent"));
    }
    let gen = r.u64()?;
    if !takes(ring.current().0, gen) {
        return Err(Error::Refused("sealed to keys newer than this device's".into()));
    }
    ring.gen(gen)?.inbox_open(&bytes[16..])
}

/// All answered: nothing here is asked about again. The newest goes first, so
/// one stopped in the middle never leaves an entry without those before it
pub fn clear(dir: &Path) -> Result<(), Error> {
    for n in entries(dir)?.into_iter().rev() {
        fs::remove_file(dir.join(name(n)))?;
    }
    Ok(())
}
