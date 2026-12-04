use crate::durable::Holder;
use crate::order::{contains_u64, same_bool, sort_u64};
use crate::place::{choose, Place};
use crate::ratio::valid_ratio;

// seconds of silence before a missing piece is rebuilt
pub const URGENT_AFTER: u64 = 600;
pub const RELAXED_AFTER: u64 = 86_400;
// a piece known to be gone (its box answered without it, or failed its check)
pub const LOST: u64 = u64::MAX;

// What a checking box knows about one sibling: whether its holder answered
// with the piece intact, and if not, for how long it has been silent.
#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub holder: Holder,
    pub alive: bool,
    pub silent_for: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    pub piece: u64,
    pub repairer: u64,
    pub target: u64,
    pub gen: u64,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub tasks: Vec<Task>,
    // missing pieces not yet due
    pub waiting: Vec<u64>,
    // copies a returning box still holds that were rebuilt elsewhere
    pub remove: Vec<Holder>,
    // fewer than k pieces answer: nothing can be rebuilt until boxes return
    pub stuck: bool,
    // due pieces with nowhere to go
    pub no_room: u64,
    pub spare: u64,
}

fn alive_places(reports: &[Report], n: u64) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < reports.len() {
        let r = &reports[i];
        if r.alive && r.holder.piece < n && !contains_u64(&out, r.holder.place) {
            out.push(r.holder.place);
        }
        i += 1;
    }
    sort_u64(&mut out);
    out
}

fn piece_alive(reports: &[Report], piece: u64) -> bool {
    let mut i = 0;
    while i < reports.len() {
        if reports[i].alive && reports[i].holder.piece == piece {
            return true;
        }
        i += 1;
    }
    false
}

// the shortest silence among a piece's holders; LOST when nobody holds it
fn piece_silence(reports: &[Report], piece: u64) -> u64 {
    let mut s = LOST;
    let mut i = 0;
    while i < reports.len() {
        if reports[i].holder.piece == piece && reports[i].silent_for < s {
            s = reports[i].silent_for;
        }
        i += 1;
    }
    s
}

fn max_gen(reports: &[Report]) -> u64 {
    let mut g = 0;
    let mut i = 0;
    while i < reports.len() {
        if reports[i].holder.gen > g {
            g = reports[i].holder.gen;
        }
        i += 1;
    }
    g
}

impl PartialEq for Report {
    fn eq(&self, o: &Report) -> bool {
        self.holder == o.holder && same_bool(self.alive, o.alive) && self.silent_for == o.silent_for
    }
}

impl Eq for Report {}

pub fn threshold(spare: u64) -> u64 {
    if spare == 0 {
        URGENT_AFTER
    } else {
        RELAXED_AFTER
    }
}

// The fixed rule for who rebuilds a piece: the live holders sorted by place,
// taking turns by piece number. Every box with the same reports picks the same.
// None when no holder is alive.
pub fn repairer(alive: &[u64], piece: u64) -> Option<u64> {
    if alive.is_empty() {
        return None;
    }
    Some(alive[(piece % alive.len() as u64) as usize])
}

// the newest live copy of a piece, by (gen, place)
fn kept_copy(reports: &[Report], piece: u64) -> Option<Holder> {
    let mut best: Option<Holder> = None;
    let mut i = 0;
    while i < reports.len() {
        let r = &reports[i];
        if r.alive && r.holder.piece == piece {
            best = match best {
                None => Some(r.holder),
                Some(b) => {
                    if r.holder.gen > b.gen || (r.holder.gen == b.gen && r.holder.place > b.place) {
                        Some(r.holder)
                    } else {
                        Some(b)
                    }
                }
            };
        }
        i += 1;
    }
    best
}

// None for an invalid ratio (k = 0, or more than MAX_PIECES pieces).
// `reserved` lists places already receiving a rebuilt piece of this stripe,
// so a new rebuild does not land on top of one still in flight.
pub fn plan(
    k: u64,
    m: u64,
    reports: &[Report],
    places: &[Place],
    piece_size: u64,
    reserved: &[u64],
) -> Option<Plan> {
    if !valid_ratio(k, m) {
        return None;
    }
    let n = k + m;
    let alive = alive_places(reports, n);
    let mut surviving = 0;
    let mut missing: Vec<u64> = Vec::new();
    let mut p = 0;
    while p < n {
        if piece_alive(reports, p) {
            surviving += 1;
        } else {
            missing.push(p);
        }
        p += 1;
    }
    let stuck = surviving < k;
    let spare = if stuck { 0 } else { surviving - k };
    let wait = threshold(spare);
    let top = max_gen(reports);
    let gen = if top == u64::MAX { top } else { top + 1 };
    let mut tasks: Vec<Task> = Vec::new();
    let mut waiting: Vec<u64> = Vec::new();
    let mut no_room = 0;
    let mut existing = alive.clone();
    let mut r = 0;
    while r < reserved.len() {
        existing.push(reserved[r]);
        r += 1;
    }
    let mut i = 0;
    while i < missing.len() {
        let piece = missing[i];
        let by = repairer(&alive, piece);
        let no_repairer = match by {
            None => true,
            Some(_) => false,
        };
        if stuck || no_repairer || piece_silence(reports, piece) < wait {
            waiting.push(piece);
        } else {
            match (choose(places, &existing, 1, piece_size), by) {
                (Some(target), Some(by)) if !target.is_empty() => {
                    tasks.push(Task {
                        piece,
                        repairer: by,
                        target: target[0],
                        gen,
                    });
                    existing.push(target[0]);
                }
                _ => {
                    waiting.push(piece);
                    no_room += 1;
                }
            }
        }
        i += 1;
    }
    let mut remove: Vec<Holder> = Vec::new();
    let mut j = 0;
    while j < reports.len() {
        let r = reports[j];
        if r.alive && r.holder.piece < n {
            if let Some(kept) = kept_copy(reports, r.holder.piece) {
                if kept.place != r.holder.place && !contains_holder(&remove, &r.holder) {
                    remove.push(r.holder);
                }
            }
        }
        j += 1;
    }
    Some(Plan {
        tasks,
        waiting,
        remove,
        stuck,
        no_room,
        spare,
    })
}

fn contains_holder(list: &[Holder], h: &Holder) -> bool {
    let mut i = 0;
    while i < list.len() {
        if list[i] == *h {
            return true;
        }
        i += 1;
    }
    false
}

// The place a box at `me` may drop its copy of `piece` for: the highest place
// the owner's signed record keeps the piece at, if the record does not keep
// it at `me` and that place is higher. Copies only give way to higher places,
// so two boxes never drop for each other, whatever records each has read.
pub fn give_way_to(kept: &[Holder], piece: u64, me: u64) -> Option<u64> {
    let mut best = me;
    let mut i = 0;
    while i < kept.len() {
        if kept[i].piece == piece {
            if kept[i].place == me {
                return None;
            }
            if kept[i].place > best {
                best = kept[i].place;
            }
        }
        i += 1;
    }
    if best > me {
        Some(best)
    } else {
        None
    }
}

pub fn tasks_for(plan: &Plan, place: u64) -> Vec<Task> {
    let mut out: Vec<Task> = Vec::new();
    let mut i = 0;
    while i < plan.tasks.len() {
        if plan.tasks[i].repairer == place {
            out.push(plan.tasks[i]);
        }
        i += 1;
    }
    out
}

// a rebuilt piece written: the sibling list gains its new holder
pub fn apply_task(holders: &[Holder], task: &Task) -> Vec<Holder> {
    let mut out: Vec<Holder> = Vec::new();
    let mut i = 0;
    while i < holders.len() {
        out.push(holders[i]);
        i += 1;
    }
    out.push(Holder {
        piece: task.piece,
        place: task.target,
        gen: task.gen,
    });
    out
}

// a duplicate removed: the sibling list loses exactly that holder
pub fn apply_remove(holders: &[Holder], gone: &Holder) -> Vec<Holder> {
    let mut out: Vec<Holder> = Vec::new();
    let mut i = 0;
    while i < holders.len() {
        if holders[i] != *gone {
            out.push(holders[i]);
        }
        i += 1;
    }
    out
}
