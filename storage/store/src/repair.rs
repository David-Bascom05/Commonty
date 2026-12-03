use crate::boxes::PieceStore;
use crate::erasure;
use crate::piece;
use crate::stripe::{parse_stripe_name, piece_name, Stripe};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::place::Place;
use commonty_storage_core::repair::{plan, tasks_for, Report as Seen, LOST};
use std::collections::BTreeSet;
use std::sync::Arc;

// The boxes as one box sees them: where each is, and a way to reach it (the
// relay, in the fleet). `stores[i]` belongs to `places[i]`.
pub struct Fleet {
    pub places: Vec<Place>,
    pub stores: Vec<Option<Arc<dyn PieceStore>>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub stripes: usize,
    pub rebuilt: usize,
    pub removed: usize,
    pub bad_pieces: usize,
    pub waiting: usize,
    pub stuck: usize,
    pub no_room: usize,
    // newer stripe records handed to siblings that had missed them
    pub records_sent: usize,
}

impl Report {
    pub fn changed(&self) -> bool {
        self.rebuilt + self.removed + self.bad_pieces + self.records_sent > 0
    }

    pub fn add(&mut self, o: &Report) {
        self.stripes += o.stripes;
        self.rebuilt += o.rebuilt;
        self.removed += o.removed;
        self.bad_pieces += o.bad_pieces;
        self.waiting += o.waiting;
        self.stuck += o.stuck;
        self.no_room += o.no_room;
        self.records_sent += o.records_sent;
    }
}

impl Fleet {
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> {
        let i = self.places.iter().position(|p| p.id == place)?;
        if !self.places[i].up {
            return None;
        }
        self.stores[i].as_ref()
    }
}

// a piece checked whole against the signed fingerprint
fn good_piece(store: &dyn PieceStore, st: &Stripe, piece: u32) -> Option<Vec<u8>> {
    let fp = st.fingerprints.get(piece as usize)?;
    let file = store.get(&piece_name(&st.bundle, st.k, st.m, piece)).ok()?;
    let (head, data) = piece::verify(&file, fp).ok()?;
    if head.len != st.piece_len || head.index != piece {
        return None;
    }
    Some(data.to_vec())
}

// One box's round: for each stripe it holds a piece of, ask the siblings,
// let the core plan, and do the part the plan gives this box. It reads and
// writes only encrypted pieces and signed records; it holds no key.
pub fn run_box(fleet: &Fleet, me: usize, owner: &[u8; 32], silence: &dyn Fn(u64) -> u64) -> Report {
    let mut report = Report::default();
    let Some(mine) = fleet.stores[me].clone() else {
        return report;
    };
    let my_place = fleet.places[me].id;
    let names = mine.list("stripes/").unwrap_or_default();
    for name in names {
        if parse_stripe_name(&name).is_none() {
            continue;
        }
        let Ok(bytes) = mine.get(&name) else { continue };
        let Ok(mut st) = Stripe::decode(&bytes) else {
            continue;
        };
        if !st.valid(owner) {
            continue;
        }
        report.stripes += 1;
        let mut changed = false;
        // my own copies are checked in full; a bad one is thrown away
        for h in st.holders.clone() {
            let name = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
            if h.place == my_place
                && good_piece(mine.as_ref(), &st, h.piece as u32).is_none()
                && mine.exists(&name).unwrap_or(false)
            {
                report.bad_pieces += 1;
                let _ = mine.delete(&name);
            }
        }
        let mut seen: Vec<Seen> = Vec::new();
        for h in &st.holders {
            let report_for = match fleet.store(h.place) {
                Some(s) => {
                    let present = if h.place == my_place {
                        good_piece(s.as_ref(), &st, h.piece as u32).is_some()
                    } else {
                        s.exists(&piece_name(&st.bundle, st.k, st.m, h.piece as u32))
                            .unwrap_or(false)
                    };
                    Seen {
                        holder: *h,
                        alive: present,
                        silent_for: if present { 0 } else { LOST },
                    }
                }
                None => Seen {
                    holder: *h,
                    alive: false,
                    silent_for: silence(h.place),
                },
            };
            seen.push(report_for);
        }
        let size = (piece::header_size_for(st.piece_len) as u64).saturating_add(st.piece_len);
        let Some(p) = plan(st.k as u64, st.m as u64, &seen, &fleet.places, size) else {
            continue;
        };
        report.waiting += p.waiting.len();
        report.no_room += p.no_room as usize;
        if p.stuck {
            report.stuck += 1;
        }
        let tasks = tasks_for(&p, my_place);
        if !tasks.is_empty() {
            if let Some(all) = gather(fleet, &st, &seen) {
                for t in tasks {
                    let data = &all[t.piece as usize];
                    let (file, fp) = piece::make(&st.bundle, t.piece as u32, st.k, st.m, data);
                    if st.fingerprints.get(t.piece as usize) != Some(&fp) {
                        continue;
                    }
                    let Some(target) = fleet.store(t.target) else {
                        continue;
                    };
                    if target
                        .put(&piece_name(&st.bundle, st.k, st.m, t.piece as u32), &file)
                        .is_ok()
                    {
                        st.holders.push(Holder {
                            piece: t.piece,
                            place: t.target,
                            gen: t.gen,
                        });
                        report.rebuilt += 1;
                        changed = true;
                    }
                }
            }
        }
        // a copy rebuilt elsewhere while this box was away goes
        for r in &p.remove {
            if r.place == my_place {
                let _ = mine.delete(&piece_name(&st.bundle, st.k, st.m, r.piece as u32));
                st.holders.retain(|h| h != r);
                report.removed += 1;
                changed = true;
            }
        }
        // holders that answered without their piece, once it lives elsewhere
        let before = st.holders.len();
        let lost: Vec<Holder> = seen
            .iter()
            .filter(|s| !s.alive && s.silent_for == LOST && fleet.store(s.holder.place).is_some())
            .map(|s| s.holder)
            .collect();
        let alive_pieces: BTreeSet<u64> = seen
            .iter()
            .filter(|s| s.alive)
            .map(|s| s.holder.piece)
            .collect();
        let all = st.holders.clone();
        st.holders.retain(|h| {
            let replaced = alive_pieces.contains(&h.piece)
                || all.iter().any(|o| o.piece == h.piece && o.gen > h.gen);
            !(lost.contains(h) && replaced)
        });
        changed |= st.holders.len() != before;
        if changed {
            st.rev += 1;
            let bytes = st.encode();
            let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
            for place in places {
                if let Some(s) = fleet.store(place) {
                    let _ = s.put(&name, &bytes);
                }
            }
            if !st.holders.iter().any(|h| h.place == my_place) {
                let _ = mine.delete(&name);
            }
        } else {
            // a sibling that was away has an older record: give it this one
            let places: BTreeSet<u64> = st
                .holders
                .iter()
                .map(|h| h.place)
                .filter(|p| *p != my_place)
                .collect();
            for place in places {
                let Some(s) = fleet.store(place) else {
                    continue;
                };
                let theirs = s.get(&name).ok().and_then(|b| Stripe::decode(&b).ok());
                if theirs.is_none_or(|t| t.rev < st.rev) && s.put(&name, &st.encode()).is_ok() {
                    report.records_sent += 1;
                }
            }
        }
    }
    report
}

// every piece of a stripe, rebuilt from any k good ones the siblings hold
fn gather(fleet: &Fleet, st: &Stripe, seen: &[Seen]) -> Option<Vec<Vec<u8>>> {
    let (k, m) = (st.k as usize, st.m as usize);
    let mut pieces: Vec<Option<Vec<u8>>> = vec![None; k + m];
    let mut have = 0;
    for s in seen.iter().filter(|s| s.alive) {
        let i = s.holder.piece as usize;
        if i >= k + m || pieces[i].is_some() {
            continue;
        }
        if let Some(store) = fleet.store(s.holder.place) {
            if let Some(data) = good_piece(store.as_ref(), st, i as u32) {
                pieces[i] = Some(data);
                have += 1;
                if have == k {
                    break;
                }
            }
        }
    }
    erasure::restore(&pieces, k, m, st.piece_len as usize).ok()
}
