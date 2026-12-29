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

/// What was read of a file whose taking in stopped: what of it storage has
/// already, and the rest, which it has not
#[derive(Default)]
pub struct SoFar {
    refs: Vec<ChunkRef>,
    data: Vec<u8>,
    // how much of `data` is in `refs`
    entered: usize,
}

impl SoFar {
    /// All that was read of it, from its beginning; its reader goes on after it
    pub fn reader(self, c: &Client) -> impl Read + '_ {
        let mut rest = std::io::Cursor::new(self.data);
        rest.set_position(self.entered as u64);
        crate::reader::FileReader::of(c, self.refs).chain(rest)
    }
}

/// `take_reader` that can stop at any step (an error of `held`), told in
/// `so_far` what it had read, so the rest can be kept elsewhere
pub fn take_reader_so_far(path: &str, reader: impl Read, held: &mut Held<'_>, so_far: &mut SoFar) -> Result<VersionId, Error> {
    let mut pinned = Vec::new();
    // what it pinned runs out by itself if it stops: the client is not asked
    steps(clean_path(path)?, reader, Base::Head, held, &mut pinned, so_far)
}

impl Client {
    /// Whether a version of `path` that stands has the very content `open`
    /// reads (each call from its beginning): by what its chunks are named,
    /// with nothing read from a box. One named under two generations of keys
    /// at once counts as another's
    pub fn has_content<R: Read>(&self, path: &str, open: impl Fn() -> Result<R, Error>) -> Result<bool, Error> {
        let stand = self.heads_of(path);
        for keys in self.ring.gens.values().rev() {
            if stand.is_empty() {
                break;
            }
            let (mut from, mut ids, mut size, mut data) = (open()?, Vec::new(), 0u64, Vec::new());
            loop {
                data.clear();
                (&mut from).take(pipeline::SEGMENT as u64).read_to_end(&mut data)?;
                ids.extend(pipeline::name_chunks(&keys.naming, &data, &pipeline::cut(&data)));
                size += data.len() as u64;
                if data.len() < pipeline::SEGMENT {
                    break;
                }
            }
            if stand.iter().all(|v| v.size != size) {
                break;
            }
            for v in &stand {
                if v.size == size && self.manifest(v)?.iter().map(|r| &r.id).eq(&ids) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Whether the boxes have what `path` is now, and told of it: a device set
    /// up anew has it from them
    pub fn safe_on_boxes(&mut self, path: &str) -> bool {
        let Ok(v) = self.resolve(path) else { return false };
        let id = v.id;
        let stored = self.manifest(v).is_ok_and(|refs| {
            refs.iter().all(|r| self.cat.chunks.get(&r.id).and_then(|c| self.cat.bundles.get(&c.bundle)).is_some_and(|b| b.state == BundleState::Stored && b.stripe.is_some()))
        });
        stored && self.heard_of(id)
    }
}

pub(super) fn take_at(path: String, reader: impl Read, base: Base, held: &mut Held<'_>) -> Result<VersionId, Error> {
    let mut pinned = Vec::new();
    let done = steps(path, reader, base, held, &mut pinned, &mut SoFar::default());
    if done.is_err() && !pinned.is_empty() {
        // no save uses them now. Locked meanwhile: they run out by themselves
        let _ = ask(held, |c| {
            c.unpin(&pinned);
            Ok(())
        });
    }
    done
}

fn steps(path: String, mut reader: impl Read, base: Base, held: &mut Held<'_>, pinned: &mut Vec<Hash>, so_far: &mut SoFar) -> Result<VersionId, Error> {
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
    let SoFar { refs, data, entered } = so_far;
    let mut size = 0u64;
    loop {
        data.clear();
        *entered = 0;
        (&mut reader).take(pipeline::SEGMENT as u64).read_to_end(data)?;
        let filled = data.len();
        if filled == 0 {
            break;
        }
        let data = &data[..];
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
                let refs = c.append_chunks(step)?;
                c.settle()?;
                Ok(refs)
            })?);
            *entered = part.last().map_or(*entered, |(o, l)| o + l);
        }
        size += filled as u64;
        if filled < pipeline::SEGMENT {
            break;
        }
    }
    ask(held, |c| {
        if let Some(r) = refs.iter().find(|r| !c.has_chunk(&r.id)) {
            return Err(Error::Refused(format!("part of the file ({}) was cleaned up meanwhile: save it again", &hex(&r.id)[..12])));
        }
        let base = onto(c);
        let v = c.commit_on(&path, std::mem::take(refs), size, false, base)?;
        c.unpin(pinned);
        Ok(v)
    })
}
