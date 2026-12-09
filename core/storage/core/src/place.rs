use crate::order::{contains_u64, count_u64, same_bool, sort_u64_descending};
use crate::ratio::MAX_PIECES;

// One disk of one box. Ids are unique at each level: two places share a region
// exactly when their `region` numbers are equal, and likewise for homes and
// boxes. A place is one disk, so `id` is the disk.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub id: u64,
    pub region: u64,
    pub home: u64,
    pub box_id: u64,
    pub free: u64,
    pub up: bool,
}

impl PartialEq for Place {
    fn eq(&self, o: &Place) -> bool {
        self.id == o.id
            && self.region == o.region
            && self.home == o.home
            && self.box_id == o.box_id
            && self.free == o.free
            && same_bool(self.up, o.up)
    }
}

impl Eq for Place {}

pub fn find_place(places: &[Place], id: u64) -> Option<usize> {
    let mut i = 0;
    while i < places.len() {
        if places[i].id == id {
            return Some(i);
        }
        i += 1;
    }
    None
}

// How crowded a candidate already is, compared lexicographically. Layers
// first, each the most separate place still to be had: a region holding no
// piece of the stripe yet, else a home holding none (in any region), else a
// box holding none (in any home), else any disk. Within a layer, the region,
// home and box holding the fewest pieces, then the emptiest disk. A disk
// already holding a piece of the stripe is never a candidate at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Crowding {
    region_used: u64,
    home_used: u64,
    box_used: u64,
    disk: u64,
    region: u64,
    home: u64,
    box_id: u64,
    free_left: u64,
    id: u64,
}

fn less_crowded(a: &Crowding, b: &Crowding) -> bool {
    if a.region_used != b.region_used {
        return a.region_used < b.region_used;
    }
    if a.home_used != b.home_used {
        return a.home_used < b.home_used;
    }
    if a.box_used != b.box_used {
        return a.box_used < b.box_used;
    }
    if a.region != b.region {
        return a.region < b.region;
    }
    if a.home != b.home {
        return a.home < b.home;
    }
    if a.box_id != b.box_id {
        return a.box_id < b.box_id;
    }
    if a.disk != b.disk {
        return a.disk < b.disk;
    }
    if a.free_left != b.free_left {
        return a.free_left > b.free_left;
    }
    a.id < b.id
}

fn crowding(used: &[Place], p: &Place, taken: u64, size: u64) -> Crowding {
    let mut c = Crowding {
        region_used: 0,
        home_used: 0,
        box_used: 0,
        disk: 0,
        region: 0,
        home: 0,
        box_id: 0,
        // has_room holds, so taken * size <= free (taken is 0: no disk twice)
        free_left: if size == 0 {
            p.free
        } else {
            p.free - taken * size
        },
        id: p.id,
    };
    let mut i = 0;
    while i < used.len() {
        let u = &used[i];
        if u.id == p.id {
            c.disk += 1;
        }
        if u.region == p.region {
            c.region += 1;
        }
        if u.home == p.home {
            c.home += 1;
        }
        if u.box_id == p.box_id {
            c.box_id += 1;
        }
        i += 1;
    }
    if c.region > 0 {
        c.region_used = 1;
    }
    if c.home > 0 {
        c.home_used = 1;
    }
    if c.box_id > 0 {
        c.box_used = 1;
    }
    c
}

// the disk already holds a piece of the stripe, from before or from this choice
fn disk_used(existing: &[u64], taken: u64, id: u64) -> bool {
    if contains_u64(existing, id) {
        return true;
    }
    taken > 0
}

pub fn has_room(free: u64, taken: u64, size: u64) -> bool {
    if size == 0 {
        return true;
    }
    taken < free / size
}

// Where `count` new pieces of `size` bytes go, given the places already
// holding pieces of the same stripe: each on a disk of its own, never one
// already used. None when there are not that many distinct disks with room,
// or for more than MAX_PIECES; `effective_ratio` says what fits instead.
pub fn choose(places: &[Place], existing: &[u64], count: u64, size: u64) -> Option<Vec<u64>> {
    if count > MAX_PIECES {
        return None;
    }
    let mut used: Vec<Place> = Vec::new();
    let mut i = 0;
    while i < existing.len() {
        if let Some(j) = find_place(places, existing[i]) {
            used.push(places[j]);
        }
        i += 1;
    }
    let mut chosen: Vec<u64> = Vec::new();
    while (chosen.len() as u64) < count {
        let mut best: Option<usize> = None;
        let mut best_crowding = Crowding {
            region_used: 0,
            home_used: 0,
            box_used: 0,
            disk: 0,
            region: 0,
            home: 0,
            box_id: 0,
            free_left: 0,
            id: 0,
        };
        let mut j = 0;
        while j < places.len() {
            let p = &places[j];
            let taken = count_u64(&chosen, p.id);
            if p.up && !disk_used(existing, taken, p.id) && has_room(p.free, taken, size) {
                let c = crowding(&used, p, taken, size);
                let first = match best {
                    None => true,
                    Some(_) => false,
                };
                if first || less_crowded(&c, &best_crowding) {
                    best = Some(j);
                    best_crowding = c;
                }
            }
            j += 1;
        }
        match best {
            None => return None,
            Some(j) => {
                chosen.push(places[j].id);
                used.push(places[j]);
            }
        }
    }
    Some(chosen)
}

// How far apart a stripe's pieces are, and how many whole regions, homes,
// boxes or disks can be lost at once without losing more than `m` pieces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spread {
    pub pieces: u64,
    pub regions: u64,
    pub homes: u64,
    pub boxes: u64,
    pub disks: u64,
    pub region_failures: u64,
    pub home_failures: u64,
    pub box_failures: u64,
    pub disk_failures: u64,
}

const LEVEL_REGION: u8 = 0;
const LEVEL_HOME: u8 = 1;
const LEVEL_BOX: u8 = 2;
const LEVEL_DISK: u8 = 3;

fn level_key(p: &Place, level: u8) -> u64 {
    if level == LEVEL_REGION {
        p.region
    } else if level == LEVEL_HOME {
        p.home
    } else if level == LEVEL_BOX {
        p.box_id
    } else {
        p.id
    }
}

// pieces per group at one level, largest first
fn group_sizes(used: &[Place], level: u8) -> Vec<u64> {
    let mut keys: Vec<u64> = Vec::new();
    let mut sizes: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < used.len() {
        let key = level_key(&used[i], level);
        let mut j = 0;
        let mut found = false;
        while j < keys.len() {
            if keys[j] == key {
                sizes[j] += 1;
                found = true;
            }
            j += 1;
        }
        if !found {
            keys.push(key);
            sizes.push(1);
        }
        i += 1;
    }
    sort_u64_descending(&mut sizes);
    sizes
}

// the most groups that can fail together, worst case, losing at most m pieces
pub fn survivable(sizes_descending: &[u64], m: u64) -> u64 {
    let mut lost = 0;
    let mut t = 0;
    while t < sizes_descending.len() && sizes_descending[t] <= m && lost <= m - sizes_descending[t]
    {
        lost += sizes_descending[t];
        t += 1;
    }
    t as u64
}

// `chosen` lists a place per piece; places missing from `places` count as a
// region, home, box and disk of their own
pub fn spread(places: &[Place], chosen: &[u64], m: u64) -> Spread {
    let mut used: Vec<Place> = Vec::new();
    let mut i = 0;
    while i < chosen.len() {
        match find_place(places, chosen[i]) {
            Some(j) => used.push(places[j]),
            None => used.push(Place {
                id: chosen[i],
                region: u64::MAX - chosen[i],
                home: u64::MAX - chosen[i],
                box_id: u64::MAX - chosen[i],
                free: 0,
                up: false,
            }),
        }
        i += 1;
    }
    let regions = group_sizes(&used, LEVEL_REGION);
    let homes = group_sizes(&used, LEVEL_HOME);
    let boxes = group_sizes(&used, LEVEL_BOX);
    let disks = group_sizes(&used, LEVEL_DISK);
    Spread {
        pieces: chosen.len() as u64,
        regions: regions.len() as u64,
        homes: homes.len() as u64,
        boxes: boxes.len() as u64,
        disks: disks.len() as u64,
        region_failures: survivable(&regions, m),
        home_failures: survivable(&homes, m),
        box_failures: survivable(&boxes, m),
        disk_failures: survivable(&disks, m),
    }
}

// Distinct up places, and how many of them there are at each level: with
// fewer disks than pieces, pieces must share and the owner is told.
pub fn up_disks(places: &[Place]) -> u64 {
    let mut ids: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < places.len() {
        if places[i].up && !contains_u64(&ids, places[i].id) {
            ids.push(places[i].id);
        }
        i += 1;
    }
    ids.len() as u64
}

pub fn up_regions(places: &[Place]) -> u64 {
    let mut ids: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < places.len() {
        if places[i].up && !contains_u64(&ids, places[i].region) {
            ids.push(places[i].region);
        }
        i += 1;
    }
    ids.len() as u64
}

pub fn up_boxes(places: &[Place]) -> u64 {
    let mut ids: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < places.len() {
        if places[i].up && !contains_u64(&ids, places[i].box_id) {
            ids.push(places[i].box_id);
        }
        i += 1;
    }
    ids.len() as u64
}

// up places with room for one piece of `size` bytes: the distinct disks a
// stripe can use
pub fn roomy_disks(places: &[Place], size: u64) -> u64 {
    let mut ids: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < places.len() {
        let p = &places[i];
        if p.up && has_room(p.free, 0, size) && !contains_u64(&ids, p.id) {
            ids.push(p.id);
        }
        i += 1;
    }
    ids.len() as u64
}

// Large files put one data piece on a box in the owner's own home, for speed
// (docs/design/storage.md, Placement). Smaller files ignore ownership.
pub const LOCAL_FILE: u64 = 64 * 1024 * 1024;
// a box this full takes no local piece
pub const FILL_LIMIT_PERCENT: u64 = 90;

// A box in the owner's home has room for the local piece: it is not past its
// fill limit and not fuller than the fleet on average (used/total against
// fleet_used/fleet_total, compared exactly). A box of unknown size has none.
pub fn may_take_local(used: u64, total: u64, fleet_used: u64, fleet_total: u64) -> bool {
    if total == 0 {
        return false;
    }
    let u = used as u128;
    let t = total as u128;
    if u * 100 > t * (FILL_LIMIT_PERCENT as u128) {
        return false;
    }
    u * (fleet_total as u128) <= (fleet_used as u128) * t
}

// `a` spreads a stripe at least as far as `b`: the same pieces, and at every
// level at least as many groups and at least as many that can be lost
pub fn no_worse(a: &Spread, b: &Spread) -> bool {
    a.pieces == b.pieces
        && a.regions >= b.regions
        && a.homes >= b.homes
        && a.boxes >= b.boxes
        && a.disks >= b.disks
        && a.region_failures >= b.region_failures
        && a.home_failures >= b.home_failures
        && a.box_failures >= b.box_failures
        && a.disk_failures >= b.disk_failures
}

fn copy_ids(xs: &[u64]) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < xs.len() {
        out.push(xs[i]);
        i += 1;
    }
    out
}

// a data piece (index below k) is already on a local place
fn local_data(chosen: &[u64], k: u64, local: &[u64]) -> bool {
    let mut i = 0;
    while i < chosen.len() && (i as u64) < k {
        if contains_u64(local, chosen[i]) {
            return true;
        }
        i += 1;
    }
    false
}

// the first spare piece (index k or more) on a local place
fn local_parity(chosen: &[u64], k: u64, local: &[u64]) -> Option<usize> {
    let mut i = 0;
    while i < chosen.len() {
        if (i as u64) >= k && contains_u64(local, chosen[i]) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// a local place the stripe does not use yet, up and with room for a piece
fn fits_local(p: &Place, existing: &[u64], chosen: &[u64], size: u64, local: &[u64]) -> bool {
    p.up && has_room(p.free, 0, size)
        && contains_u64(local, p.id)
        && !contains_u64(chosen, p.id)
        && !contains_u64(existing, p.id)
}

// `id` in place of one piece, the first whose spread is no worse; in place
// of a spare piece, it then trades places with data piece 0
fn try_slots(
    places: &[Place],
    chosen: &[u64],
    k: u64,
    m: u64,
    id: u64,
    base: &Spread,
) -> Option<Vec<u64>> {
    let mut i = 0;
    while i < chosen.len() {
        let mut c = copy_ids(chosen);
        c[i] = id;
        if (i as u64) >= k {
            c.swap(0, i);
        }
        let s = spread(places, &c, m);
        if no_worse(&s, base) {
            return Some(c);
        }
        i += 1;
    }
    None
}

fn try_places(
    places: &[Place],
    existing: &[u64],
    chosen: &[u64],
    k: u64,
    m: u64,
    size: u64,
    local: &[u64],
    base: &Spread,
) -> Option<Vec<u64>> {
    let mut j = 0;
    while j < places.len() {
        if fits_local(&places[j], existing, chosen, size, local) {
            match try_slots(places, chosen, k, m, places[j].id, base) {
                Some(c) => return Some(c),
                None => {}
            }
        }
        j += 1;
    }
    None
}

// Which of the chosen places take the data pieces, for a large file: one on a
// `local` place (in the owner's home, with room) when that spreads the stripe
// no worse. `chosen` is what `choose` gave, piece i on chosen[i]; a local
// spare piece trades places with data piece 0, or else a local place the
// stripe does not use takes one piece's place (a spare's, then moved to 0). The spread rules come
// first: every change is checked against them, and kept only if no level
// loses a group or a loss it survives.
pub fn local_first(
    places: &[Place],
    existing: &[u64],
    chosen: &[u64],
    k: u64,
    m: u64,
    size: u64,
    local: &[u64],
) -> Vec<u64> {
    if k == 0 || local_data(chosen, k, local) {
        return copy_ids(chosen);
    }
    let base = spread(places, chosen, m);
    match local_parity(chosen, k, local) {
        Some(j) => {
            let mut c = copy_ids(chosen);
            c.swap(0, j);
            let s = spread(places, &c, m);
            if no_worse(&s, &base) {
                return c;
            }
        }
        None => {}
    }
    match try_places(places, existing, chosen, k, m, size, local, &base) {
        Some(c) => c,
        None => copy_ids(chosen),
    }
}
