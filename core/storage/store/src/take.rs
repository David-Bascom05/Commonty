//! A file taken in from a reader in short steps (storage.md, Taking in a
//! large file): read, cut and sealed with no client; the client only to ask
//! which chunks are new, to enter at most `STEP` bytes of them, and at the
//! end to add the file. Each step is on the disk when it ends, so a lock or a
//! crash leaves no file, and the same file taken in again finds what was
//! entered: nothing of it is stored or sent a second time.
use super::*;

/// The most sealed bytes one step enters while it holds the client (one
/// chunk more where a chunk ends past it).
pub const STEP: usize = 4 << 20;

/// What a file is refused with when a part of it went while it was taken in,
/// and its bytes are nowhere any more: read again from its start, it goes in
pub const CLEANED_UP: &str = "part of the file was cleaned up meanwhile";

/// One step: what is done with the client while it is held.
pub type TakeStep<'a> = dyn FnMut(&mut Client) -> Result<(), Error> + 'a;

/// How a caller lends its client to each step, and takes it back after.
pub type Held<'a> = dyn FnMut(&mut TakeStep<'_>) -> Result<(), Error> + 'a;

fn ask<T>(held: &mut Held<'_>, f: impl FnOnce(&mut Client) -> Result<T, Error>) -> Result<T, Error> {
    let (mut f, mut out) = (Some(f), None);
    held(&mut |c| {
        let f = f.take().ok_or_else(|| Error::Refused("a step run twice".into()))?;
        out = Some(f(c)?);
        Ok(())
    })?;
    out.ok_or_else(|| Error::Refused("a step not run".into()))
}

/// `reader` saved as `path`, the client borrowed through `held` for one short
/// step at a time.
pub fn take_reader(path: &str, reader: impl Read, held: &mut Held<'_>) -> Result<VersionId, Error> {
    take_at(clean_path(path)?, reader, Base::Head, held)
}

/// The same on top of the version it is based on, None for a new file: what
/// stands there by its end, a sync's between two steps too, stays beside it
pub fn take_reader_on(path: &str, reader: impl Read, base: Option<VersionId>, held: &mut Held<'_>) -> Result<VersionId, Error> {
    take_at(clean_path(path)?, reader, Base::On(base), held)
}

/// The same, with what it enters noted under `parts` (parts.rs): when it does
/// not end, whoever began it says whether they are let go of or kept for
/// another try. `new`: as `take_reader_on` with None, otherwise `take_reader`
pub fn take_reader_noted(path: &str, reader: impl Read, new: bool, parts: &Parts, held: &mut Held<'_>) -> Result<VersionId, Error> {
    noted(clean_path(path)?, reader, if new { Base::On(None) } else { Base::Head }, parts, held)
}

pub(super) fn take_at(path: String, reader: impl Read, base: Base, held: &mut Held<'_>) -> Result<VersionId, Error> {
    noted(path, reader, base, &Parts::new()?, held)
}

fn noted(path: String, reader: impl Read, base: Base, parts: &Parts, held: &mut Held<'_>) -> Result<VersionId, Error> {
    let _under_way = parts.under_way();
    let mut pinned = Vec::new();
    let done = steps(path, reader, base, held, &mut pinned, parts);
    if done.is_err() && !pinned.is_empty() {
        // no save uses them now. Locked meanwhile: they run out by themselves
        let _ = ask(held, |c| {
            c.unpin(&pinned);
            Ok(())
        });
    }
    done
}

fn steps(path: String, mut reader: impl Read, base: Base, held: &mut Held<'_>, pinned: &mut Vec<Hash>, parts: &Parts) -> Result<VersionId, Error> {
    // what stood there as it began: a save made meanwhile stays beside the
    // file rather than under it
    let was = match base {
        Base::Head => ask(held, |c| Ok(c.head_of(&path).map(|v| v.id)))?,
        _ => None,
    };
    let onto = |c: &Client| match base {
        Base::Head if c.head_of(&path).map(|v| v.id) != was => Base::On(was),
        base => base,
    };
    let mut refs: Vec<ChunkRef> = Vec::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; pipeline::SEGMENT];
    loop {
        let mut filled = 0;
        while filled < buf.len() {
            let n = reader.read(&mut buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            break;
        }
        let data = &buf[..filled];
        // all of it in one step
        if size == 0 && filled <= STEP {
            return ask(held, |c| {
                let base = onto(c);
                c.put_at(path.clone(), data, base)
            });
        }
        let cuts = pipeline::cut(data);
        let naming = ask(held, |c| Ok(*c.ring.naming()))?;
        let ids = pipeline::name_chunks(&naming, data, &cuts);
        // pinned before the dedup check: cleanup cannot take a chunk this save reuses
        let known: HashSet<Hash> = ask(held, |c| {
            c.pin(&ids);
            pinned.extend_from_slice(&ids);
            Ok(ids.iter().filter(|id| c.has_chunk(id)).copied().collect())
        })?;
        let prepared = pipeline::prepare(data, &cuts, &ids, &|id| known.contains(id))?;
        let mut at = 0;
        let mut prepared = prepared.into_iter().peekable();
        while prepared.peek().is_some() {
            let (mut step, mut bytes) = (Vec::new(), 0);
            while bytes < STEP {
                let Some(p) = prepared.next() else { break };
                bytes += p.sealed.as_ref().map_or(0, Vec::len);
                step.push(p);
            }
            let part = &cuts[at..at + step.len()];
            at += step.len();
            refs.extend(ask(held, |c| {
                // one that was known and is marked for cleanup since (another
                // device's mark, taken in between two steps) is sealed here
                for (p, &(o, l)) in step.iter_mut().zip(part) {
                    if p.sealed.is_none() && known.contains(&p.id) && !c.has_chunk(&p.id) {
                        if let Some(again) = pipeline::prepare(data, &[(o, l)], &[p.id], &|_| false)?.pop() {
                            *p = again;
                        }
                    }
                }
                // what this one enters itself, noted before it is there
                let own: Vec<Hash> = step.iter().filter(|p| p.sealed.is_some() && !c.has_chunk(&p.id)).map(|p| p.id).collect();
                c.note_parts(parts, &own)?;
                let refs = c.append_chunks(step)?;
                c.settle()?;
                Ok(refs)
            })?);
        }
        size += filled as u64;
        if filled < buf.len() {
            break;
        }
    }
    // Another device's cleanup may have marked, or taken, what was entered:
    // nothing used it yet. A marked one's bytes are still there, and go into
    // another bundle, a step at a time; then it is looked at again
    loop {
        let done = ask(held, |c| {
            let gone: Vec<Hash> = refs.iter().map(|r| r.id).filter(|id| !c.has_chunk(id)).collect();
            if gone.is_empty() {
                let base = onto(c);
                let v = c.commit_on(&path, refs.clone(), size, false, base)?;
                c.unpin(pinned);
                c.forget_parts(parts);
                return Ok(Some(v));
            }
            c.enter_again(&gone, parts)?;
            Ok(None)
        })?;
        if let Some(v) = done {
            return Ok(v);
        }
    }
}
