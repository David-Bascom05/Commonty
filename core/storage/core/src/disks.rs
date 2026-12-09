// A box with several data disks is several places, one a disk: no RAID inside
// a box, so placement can keep the pieces of a bundle on different boxes first
// and different disks always (place.rs).

// the most data disks a box counts as places
pub const MAX_DISKS: u64 = 16;

// odd, so that multiplying by it is one to one on u64 (mod 2^64)
const STEP: u64 = 0x9E37_79B9_7F4A_7C15;

// The place a box's disk is, from the box's own place id (the hash of its key,
// as before disks were places). Disk 0 is the box's own id, so every holder
// record from before stays valid; the others differ from it and each other.
pub fn disk_place(base: u64, disk: u64) -> u64 {
    if disk == 0 {
        base
    } else {
        base.wrapping_add(disk.wrapping_mul(STEP))
    }
}

// Which of a box's disks below MAX_DISKS a place is, if any
pub fn disk_of(base: u64, id: u64) -> Option<u64> {
    let mut d = 0;
    while d < MAX_DISKS {
        if disk_place(base, d) == id {
            return Some(d);
        }
        d += 1;
    }
    None
}

// Which box (its index in `bases`, the boxes' own place ids) and which of its
// disks a place is: the first box that names it
pub fn box_of_place(bases: &[u64], id: u64) -> Option<(usize, u64)> {
    let mut i = 0;
    while i < bases.len() {
        match disk_of(bases[i], id) {
            Some(d) => return Some((i, d)),
            None => {}
        }
        i += 1;
    }
    None
}

// Whether a place is among `taken`
fn is_taken(taken: &[u64], id: u64) -> bool {
    let mut i = 0;
    while i < taken.len() {
        if taken[i] == id {
            return true;
        }
        i += 1;
    }
    false
}

// One more disk a box says it has, taken as a place only when its number is
// 1..MAX_DISKS and its place is none already known (`taken`: every box's and
// disk's place in use): a box cannot put one of its disks on another's place,
// nor say one disk twice. The place, or None.
pub fn admit_disk(taken: &[u64], base: u64, disk: u64) -> Option<u64> {
    if disk == 0 || disk >= MAX_DISKS {
        return None;
    }
    let id = disk_place(base, disk);
    if is_taken(taken, id) {
        None
    } else {
        Some(id)
    }
}

// One disk of a box as the box tells it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskSpace {
    pub disk: u64,
    pub free: u64,
    pub total: u64,
    pub up: bool,
}

// A box's disks: what it said when asked, or, for a box from before disks were
// places (it does not know the question), one disk, number 0, with the space
// it says it has
pub fn disks_or_one(said: Option<&[DiskSpace]>, free: u64, total: u64) -> Vec<DiskSpace> {
    match said {
        Some(list) => {
            let mut out: Vec<DiskSpace> = Vec::new();
            let mut i = 0;
            while i < list.len() && (out.len() as u64) < MAX_DISKS {
                out.push(list[i]);
                i += 1;
            }
            out
        }
        None => {
            let mut out: Vec<DiskSpace> = Vec::new();
            out.push(DiskSpace {
                disk: 0,
                free,
                total,
                up: true,
            });
            out
        }
    }
}
