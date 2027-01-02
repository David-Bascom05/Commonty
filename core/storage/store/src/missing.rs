//! Bundles recorded as stored whose pieces are not all on the boxes. App 0.13
//! and before deleted pieces of an upload when a sync ran beside it, and
//! recorded it as stored all the same (upload.rs, 2026-12-23). Neither the
//! catalog nor the boxes' records say so: the catalog holds the upload for
//! done, and a box left with no piece of a stripe drops its record. So the
//! boxes are asked which pieces they hold: names, never bytes, one request at
//! a time (`Look`), with no client held.
//!
//! What this device still has in its cache goes up again as it was: the same
//! pieces under the same signed record (`Resend`). The state stays Stored: set
//! back, the next sync would take Stored from another device again. What is in
//! no cache here and too short to rebuild is a file to name to the person, but
//! never after one look: another device may be sending it, a box may have
//! answered wrongly (`note_look`).
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

const FOUND: &str = "pieces-short";
/// Two looks this far apart have to find a file short before it is named.
pub const LOOKS_APART: u64 = 86_400;
const PAGE: usize = 1024;
const SHARDS: u16 = 256;

/// One look at every box: which pieces it holds, by name. Memory: 16 bytes a
/// piece, so some 32 MB for a million of them.
pub struct Look {
    stores: Vec<Arc<dyn PieceStore>>,
    // the bundles stored when it began: one stored since may be on a box
    // already passed
    bundles: HashSet<Hash>,
    box_at: usize,
    // a box with more than a page is asked folder by folder (pieces/<2 hex>/):
    // one from before pages answers every page with its whole folder
    shard: Option<u16>,
    after: String,
    held: HashSet<[u8; 16]>,
    pub requests: usize,
}

fn mark(name: &str) -> [u8; 16] {
    let mut out = [0; 16];
    out.copy_from_slice(&blake3::hash(name.as_bytes()).as_bytes()[..16]);
    out
}

impl Look {
    /// One request. Whether there is more to ask; an error ends the look: with
    /// a box not answering nothing can be said to be missing.
    pub fn step(&mut self) -> Result<bool, Error> {
        let Some(store) = self.stores.get(self.box_at) else { return Ok(false) };
        let folder = self.shard.map_or("pieces/".to_string(), |s| format!("pieces/{s:02x}/"));
        self.requests += 1;
        let page = store.list_page(&folder, &self.after, PAGE)?;
        // a page that does not get past the last one is from a box that knows
        // no pages: it gave all it has
        let last = page.iter().max().cloned().unwrap_or_default();
        let full = page.len() >= PAGE && last > self.after;
        self.after = last;
        self.held.extend(page.iter().map(|n| mark(n)));
        match (self.shard, full) {
            (None, true) => {
                self.shard = Some(0);
                self.after.clear();
            }
            (Some(_), true) => {}
            (Some(s), false) if s + 1 < SHARDS => {
                self.shard = Some(s + 1);
                self.after.clear();
            }
            _ => {
                self.box_at += 1;
                self.shard = None;
                self.after.clear();
            }
        }
        Ok(self.box_at < self.stores.len())
    }

    pub fn done(&self) -> bool {
        self.box_at >= self.stores.len()
    }
}

/// A stored bundle with pieces on no box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortBundle {
    pub bundle: Hash,
    pub missing: Vec<u32>,
    /// enough pieces are left to make the others again
    pub rebuildable: bool,
    /// this device still has its bytes
    pub cached: bool,
}

/// A short bundle going up again: nothing of the client is held.
pub struct Resend {
    stripe: Stripe,
    missing: Vec<u32>,
    path: Option<PathBuf>,
    rebuildable: bool,
    stores: HashMap<u64, Arc<dyn PieceStore>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Found {
    // when the last whole look was, and what it found short beyond help from
    // here: the bundle, and when a look first found it so
    looked_at: u64,
    lost: BTreeMap<String, u64>,
    // something could have gone up again and did not (a box away since)
    unsent: bool,
}

/// The places that did not tell all they hold in the time they had: those that
/// do not answer, and those that did and were not finished
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Untold {
    pub silent: Vec<u64>,
    pub unfinished: Vec<u64>,
}

impl Client {
    /// A look at every box this device knows; none while one of them is not
    /// attached.
    pub fn look_for_pieces(&self) -> Option<Look> {
        let places: Vec<u64> = self.cat.boxes.iter().map(|b| b.place).chain(self.disk_places.iter().map(|(p, _)| *p)).collect();
        let stores: Option<Vec<_>> = places.iter().map(|p| self.stores.get(p).cloned()).collect();
        Some(Look {
            stores: stores.filter(|s| !s.is_empty())?,
            bundles: self.cat.bundles.values().filter(|b| b.state == BundleState::Stored).map(|b| b.id).collect(),
            box_at: 0,
            shard: None,
            after: String::new(),
            held: HashSet::new(),
            requests: 0,
        })
    }

    /// How far apart the pieces of the stored files are where the boxes hold
    /// them now, the least of them all: a box rebuilds a piece without this
    /// device hearing of it. A place that has not told all in `within` counts
    /// with what the catalog puts there, and is named: then the count is not
    /// confirmed. All places are asked side by side.
    pub fn spread_held(&self, within: Duration) -> Option<(Spread, Untold)> {
        let places = self.places();
        let stored = || self.cat.bundles.values().filter(|b| b.state == BundleState::Stored).filter_map(|b| b.stripe.as_ref());
        // of all a box names, only these are kept
        let known: Arc<HashSet<[u8; 16]>> = Arc::new(stored().flat_map(|st| (0..st.n()).map(|i| mark(&piece_name(&st.bundle, st.k, st.m, i)))).collect());
        let began = Instant::now();
        let asked: Vec<_> = places
            .iter()
            .map(|p| {
                let (say, said) = std::sync::mpsc::channel();
                let answers = Arc::new(AtomicBool::new(false));
                if let Some(s) = self.stores.get(&p.id).filter(|_| p.up).cloned() {
                    let (known, answers) = (known.clone(), answers.clone());
                    // left behind when it hangs; it asks nothing more once the
                    // time is over
                    let behind = crate::boxes::behind();
                    std::thread::spawn(move || crate::boxes::as_behind(behind, || {
                        let mut look = Look { stores: vec![s], bundles: HashSet::new(), box_at: 0, shard: None, after: String::new(), held: HashSet::new(), requests: 0 };
                        let mut has = HashSet::new();
                        while began.elapsed() < within {
                            let step = look.step();
                            answers.store(step.is_ok(), SeqCst);
                            let Ok(more) = step else { return };
                            has.extend(look.held.drain().filter(|n| known.contains(n)));
                            if !more {
                                return drop(say.send(has));
                            }
                        }
                    }));
                }
                (p.id, said, answers)
            })
            .collect();
        let mut untold = Untold::default();
        let mut held: Vec<(u64, Option<HashSet<[u8; 16]>>)> = Vec::new();
        for (p, said, answers) in asked {
            let all = said.recv_timeout(within.saturating_sub(began.elapsed())).ok();
            if all.is_none() {
                let of = if answers.load(SeqCst) { &mut untold.unfinished } else { &mut untold.silent };
                of.push(p);
            }
            held.push((p, all));
        }
        stored()
            .map(|st| {
                let at: Vec<Vec<u64>> = (0..st.n())
                    .map(|i| {
                        let name = mark(&piece_name(&st.bundle, st.k, st.m, i));
                        let known = |p: u64| st.holders.iter().any(|h| h.piece == i as u64 && h.place == p);
                        held.iter().filter(|(p, has)| has.as_ref().map_or_else(|| known(*p), |h| h.contains(&name))).map(|(p, _)| *p).collect()
                    })
                    .collect();
                let boxes: Vec<Vec<u64>> = at.iter().map(|c| c.iter().map(|p| repair::box_of(&places, *p)).collect()).collect();
                let sits = repair::apart(&boxes);
                let chosen: Vec<u64> = at
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let own = sits.iter().find(|(_, x)| *x == i).map(|(b, _)| *b);
                        c.iter().find(|p| own.is_none_or(|b| b == repair::box_of(&places, **p))).copied().unwrap_or(u64::MAX - i as u64)
                    })
                    .collect();
                // a piece on no box is one lost already
                let gone = at.iter().filter(|c| c.is_empty()).count() as u64;
                let there: Vec<u64> = chosen.iter().zip(&at).filter(|(_, c)| !c.is_empty()).map(|(p, _)| *p).collect();
                spread(&places, &there, (st.m as u64).saturating_sub(gone))
            })
            .reduce(least)
            .map(|s| (s, untold))
    }

    /// The names of the boxes these places are in, each once.
    pub fn boxes_of(&self, places: &[u64]) -> Vec<String> {
        let base = |p: u64| self.disk_places.iter().find(|(d, _)| *d == p).map_or(p, |(_, b)| *b);
        let bases: BTreeSet<u64> = places.iter().map(|p| base(*p)).collect();
        self.cat.boxes.iter().filter(|b| bases.contains(&b.place)).map(|b| b.name.clone()).collect()
    }

    /// What a whole look found short, of every bundle the catalog still has:
    /// those of files, of their older versions and of deleted files not
    /// cleaned up yet.
    pub fn short_of(&self, look: &Look) -> Vec<ShortBundle> {
        if !look.done() {
            return Vec::new();
        }
        self.cat
            .bundles
            .values()
            .filter(|b| b.state == BundleState::Stored && look.bundles.contains(&b.id) && !upload::is_sending(&b.id))
            .filter_map(|b| {
                let st = b.stripe.as_ref()?;
                let has = |i: &u32| look.held.contains(&mark(&piece_name(&st.bundle, st.k, st.m, *i)));
                let missing: Vec<u32> = (0..st.n()).filter(|i| !has(i)).collect();
                (!missing.is_empty()).then(|| ShortBundle {
                    bundle: b.id,
                    rebuildable: st.n() - missing.len() as u32 >= st.k,
                    cached: fs::metadata(self.cache_path(&b.id)).is_ok_and(|m| m.len() >= b.len),
                    missing,
                })
            })
            .collect()
    }

    /// The way to make a short bundle whole again, if this device has one.
    pub fn resend(&self, s: &ShortBundle) -> Option<Resend> {
        let b = self.cat.bundles.get(&s.bundle).filter(|b| b.state == BundleState::Stored)?;
        (s.cached || s.rebuildable).then(|| Resend {
            stripe: b.stripe.clone().unwrap_or_else(|| unreachable!("a short bundle has its stripe")),
            missing: s.missing.clone(),
            path: s.cached.then(|| self.cache_path(&s.bundle)),
            rebuildable: s.rebuildable,
            stores: self.stores.clone(),
        })
    }

    /// Notes what a whole look found that nothing here can make whole, and
    /// whether all that could go up again did. A bundle no longer short is
    /// forgotten.
    pub fn note_look(&self, short: &[ShortBundle], all_sent: bool) -> Result<(), Error> {
        let before = self.found()?;
        let lost = short
            .iter()
            .filter(|s| !s.cached && !s.rebuildable)
            .map(|s| hex(&s.bundle))
            .map(|id| (id.clone(), before.lost.get(&id).copied().unwrap_or_else(|| self.now())))
            .collect();
        let found = Found { looked_at: self.now(), lost, unsent: !all_sent };
        let bytes = serde_json::to_vec(&found).map_err(|_| Error::Corrupt("list of short bundles"))?;
        Ok(atomic_write(&self.dir, FOUND, &bytes, None)?)
    }

    fn found(&self) -> Result<Found, Error> {
        match fs::read(self.dir.join(FOUND)) {
            Ok(b) => serde_json::from_slice(&b).map_err(|_| Error::Corrupt("list of short bundles")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Found::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Whether to look now: never done yet, a day after one that found
    /// something beyond help, an hour after one that could not send all, and
    /// a day after any while the cache holds a bundle the boxes do not show
    /// whole (`unsure`, `CachedStored::stored_safely`).
    pub fn look_due(&self, unsure: bool) -> bool {
        let Ok(f) = self.found() else { return true };
        let since = self.now().saturating_sub(f.looked_at);
        f.looked_at == 0 || (f.unsent && since >= 3600) || ((unsure || !f.lost.is_empty()) && since >= LOOKS_APART)
    }

    /// The files, by the name they are listed under, that two looks at least a
    /// day apart found too short on the boxes to be read, and this device
    /// cannot send again; and those with a chunk here that does not open and
    /// is on no box.
    pub fn files_not_on_boxes(&self) -> Vec<String> {
        self.files_not_on_boxes_read().unwrap_or_default()
    }

    /// The same, and an error when the list of short bundles cannot be read:
    /// never "none" for "not known"
    pub fn files_not_on_boxes_read(&self) -> Result<Vec<String>, Error> {
        let f = self.found()?;
        let mut lost: HashSet<Hash> = f
            .lost
            .iter()
            .filter(|(_, first)| f.looked_at.saturating_sub(**first) >= LOOKS_APART)
            .filter_map(|(id, _)| crate::stripe::unhex(id))
            .collect();
        lost.extend(self.cat.bundles.values().filter(|b| self.stays_here(b)).map(|b| b.id));
        if lost.is_empty() {
            return Ok(Vec::new());
        }
        let short = |refs: &[ChunkRef]| refs.iter().any(|r| self.cat.chunks.get(&r.id).is_some_and(|l| lost.contains(&l.bundle)));
        let contents: HashSet<&Hash> = self.cat.manifests.iter().filter(|(_, refs)| short(refs)).map(|(content, _)| content).collect();
        let gone: BTreeSet<VersionId> = self.cat.index.versions.iter().filter(|v| contents.contains(&v.content)).map(|v| v.id).collect();
        Ok(self.list().into_iter().filter(|l| gone.contains(&l.version)).map(|l| l.name).collect())
    }
}

impl Resend {
    pub fn bundle(&self) -> Hash {
        self.stripe.bundle
    }

    /// The missing pieces made again and put where the record lists them, and
    /// the record on every box that dropped it. Slow, and with no client.
    /// Tampered: this device's copy is damaged and the boxes have too few
    /// pieces, so it cannot be sent from here.
    pub fn send(&self) -> Result<(), Error> {
        let st = &self.stripe;
        // the very pieces the record was signed for, or none
        let cut = |bytes: &[u8]| -> Result<_, Error> {
            let (_, files) = pipeline::pieces(&st.bundle, bytes, st.k as usize, st.m as usize)?;
            Ok(Some(files).filter(|f| f.iter().map(|f| f.fingerprint).eq(st.fingerprints.iter().copied())))
        };
        let cached = match &self.path {
            Some(p) => fs::read(p)?.get(..st.len as usize).map(cut).transpose()?.flatten(),
            None => None,
        };
        let files = match cached {
            Some(files) => files,
            None if !self.rebuildable => return Err(Error::Tampered("a bundle's bytes here are not the ones sent")),
            None => {
                let pieces: Vec<Option<Vec<u8>>> = (0..st.n())
                    .map(|i| {
                        let of = st.holders.iter().filter(|h| h.piece == i as u64).map(|h| h.place);
                        let all = of.chain(self.stores.keys().copied());
                        all.filter_map(|p| self.stores.get(&p)).find_map(|s| repair::good_piece(s.as_ref(), st, i))
                    })
                    .collect();
                let data = erasure::restore_data(&pieces, st.k as usize, st.m as usize, st.piece_len as usize)?;
                cut(&erasure::join(&data, st.k as usize, st.len as usize))?
                    .ok_or(Error::Corrupt("pieces that do not make their bundle"))?
            }
        };
        for i in &self.missing {
            let name = piece_name(&st.bundle, st.k, st.m, *i);
            let to: Vec<&Arc<dyn PieceStore>> =
                st.holders.iter().filter(|h| h.piece == *i as u64).filter_map(|h| self.stores.get(&h.place)).collect();
            let store = to.first().ok_or(Error::Corrupt("place without a store"))?;
            let file = &files[*i as usize].file;
            crate::recovery::reserve_write(store.as_ref(), &name, file)?;
            store.put(&name, file)?;
        }
        let record = stripe_name(&st.bundle, st.k, st.m);
        let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
        for s in places.iter().filter_map(|p| self.stores.get(p)) {
            if !s.exists(&record)? {
                s.put(&record, &st.encode())?;
            }
        }
        Ok(())
    }
}

/// The less of two in everything.
pub(super) fn least(a: Spread, b: Spread) -> Spread {
    Spread {
        pieces: a.pieces.max(b.pieces),
        regions: a.regions.min(b.regions),
        homes: a.homes.min(b.homes),
        boxes: a.boxes.min(b.boxes),
        disks: a.disks.min(b.disks),
        region_failures: a.region_failures.min(b.region_failures),
        home_failures: a.home_failures.min(b.home_failures),
        box_failures: a.box_failures.min(b.box_failures),
        disk_failures: a.disk_failures.min(b.disk_failures),
    }
}
