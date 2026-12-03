use crate::order::compare_bytes;
use core::cmp::Ordering;

pub const DEFAULT_K: u64 = 2;
pub const DEFAULT_M: u64 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub folder: Vec<u8>,
    pub k: u64,
    pub m: u64,
}

// `folder` is a prefix of `path` ending at a `/`, or the whole path
pub fn in_folder(folder: &[u8], path: &[u8]) -> bool {
    if folder.is_empty() {
        return true;
    }
    if folder.len() > path.len() {
        return false;
    }
    let mut i = 0;
    while i < folder.len() {
        if folder[i] != path[i] {
            return false;
        }
        i += 1;
    }
    folder.len() == path.len() || folder[folder.len() - 1] == b'/' || path[folder.len()] == b'/'
}

// best after looking at rule i
fn pick(rules: &[Rule], path: &[u8], i: usize, best: Option<usize>) -> Option<usize> {
    if !(valid_ratio(rules[i].k, rules[i].m) && in_folder(&rules[i].folder, path)) {
        return best;
    }
    match best {
        None => Some(i),
        Some(b) => {
            if deeper_rule(&rules[i], &rules[b]) {
                Some(i)
            } else {
                Some(b)
            }
        }
    }
}

// a's folder is longer, or as long and lower
fn deeper_rule(a: &Rule, b: &Rule) -> bool {
    a.folder.len() > b.folder.len()
        || (a.folder.len() == b.folder.len()
            && matches!(compare_bytes(&a.folder, &b.folder), Ordering::Less))
}

// the ratio of the deepest valid folder rule covering `path`, else the default
pub fn ratio_for(rules: &[Rule], path: &[u8]) -> (u64, u64) {
    let mut best: Option<usize> = None;
    let mut i = 0;
    while i < rules.len() {
        best = pick(rules, path, i, best);
        i += 1;
    }
    match best {
        None => (DEFAULT_K, DEFAULT_M),
        Some(b) => (rules[b].k, rules[b].m),
    }
}

// the most pieces a stripe may have: the erasure code's limit, and small
// enough that every loop over pieces is short
pub const MAX_PIECES: u64 = 255;

pub fn valid_ratio(k: u64, m: u64) -> bool {
    k >= 1 && k <= MAX_PIECES && m <= MAX_PIECES - k
}

// The ratio a stripe can have on `disks` distinct disks, one piece per disk,
// for a target of k+m (n pieces). With n disks or more, the target. With
// fewer, a piece per disk and the data share kept proportional: the fewest
// data pieces whose overhead disks/k' stays within n/k, so
// k' = max(1, ceil(disks*k/n)) and the rest parity. Proved (the model
// effectiveProp, Storage/EffectiveRatio.lean) never to lose spare pieces as
// disks are added and to keep the target's overhead. One disk: 1+0, one whole
// encrypted copy. None for no disks or an invalid target.
pub fn effective_ratio(k: u64, m: u64, disks: u64) -> Option<(u64, u64)> {
    if !valid_ratio(k, m) || disks == 0 {
        return None;
    }
    let n = k + m;
    if disks >= n {
        return Some((k, m));
    }
    // disks < n <= 255 and k <= 255, so the product fits; data <= disks as k <= n
    let need = disks * k;
    let data = need / n + if need % n == 0 { 0 } else { 1 };
    let data = if data == 0 { 1 } else { data };
    Some((data, disks - data))
}

// bytes per piece for a bundle of `len` bytes: the bundle padded so each of
// the k data pieces is a multiple of 64 bytes and none is empty
// None for k = 0 or k beyond MAX_PIECES
pub fn piece_len(len: u64, k: u64) -> Option<u64> {
    if k == 0 || k > MAX_PIECES {
        return None;
    }
    let per = len / k + if len % k == 0 { 0 } else { 1 };
    // per is at most 2^64 / 1, so the 64-byte rounding is done in u128
    let rounded = (per as u128 / 64 + if per % 64 == 0 { 0 } else { 1 }) * 64;
    if rounded == 0 {
        Some(64)
    } else if rounded > u64::MAX as u128 {
        None
    } else {
        Some(rounded as u64)
    }
}

// Moving one stripe from an old ratio to a new one. New pieces are written
// first; old ones are dropped only once every new piece is in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    pub old_k: u64,
    pub old_m: u64,
    pub new_k: u64,
    pub new_m: u64,
    pub old_have: Vec<bool>,
    pub new_have: Vec<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    WriteNew(u64),
    DropOld(u64),
    Done,
}

fn filled(n: u64, value: bool) -> Vec<bool> {
    let mut v: Vec<bool> = Vec::new();
    let mut i = 0;
    while i < n {
        v.push(value);
        i += 1;
    }
    v
}

fn count_true(v: &[bool]) -> u64 {
    let mut n = 0;
    let mut i = 0;
    while i < v.len() {
        if v[i] {
            n += 1;
        }
        i += 1;
    }
    n
}

// None unless both ratios are valid
pub fn start(old_k: u64, old_m: u64, new_k: u64, new_m: u64) -> Option<Migration> {
    if !valid_ratio(old_k, old_m) || !valid_ratio(new_k, new_m) {
        return None;
    }
    Some(Migration {
        old_k,
        old_m,
        new_k,
        new_m,
        old_have: filled(old_k + old_m, true),
        new_have: filled(new_k + new_m, false),
    })
}

pub fn new_complete(m: &Migration) -> bool {
    count_true(&m.new_have) == m.new_have.len() as u64
}

// index of the first entry equal to `value`, or the length
fn first_with(v: &[bool], value: bool) -> usize {
    let mut i = 0;
    while i < v.len() {
        if v[i] == value {
            return i;
        }
        i += 1;
    }
    v.len()
}

pub fn next_step(m: &Migration) -> Step {
    let i = first_with(&m.new_have, false);
    if i < m.new_have.len() {
        return Step::WriteNew(i as u64);
    }
    let j = first_with(&m.old_have, true);
    if j < m.old_have.len() {
        return Step::DropOld(j as u64);
    }
    Step::Done
}

// Applying a step the caller chose. Dropping an old piece before the new set
// is complete is refused, so even a wrong caller cannot lose the stripe.
pub fn apply(m: &Migration, step: Step) -> Migration {
    let mut out = m.clone();
    match step {
        Step::WriteNew(i) => {
            if (i as usize) < out.new_have.len() {
                out.new_have[i as usize] = true;
            }
        }
        Step::DropOld(i) => {
            if new_complete(m) && (i as usize) < out.old_have.len() {
                out.old_have[i as usize] = false;
            }
        }
        Step::Done => {}
    }
    out
}

// a written new piece was lost before the switch (a crash, a failed box)
pub fn lose_new(m: &Migration, i: u64) -> Migration {
    let mut out = m.clone();
    if (i as usize) < out.new_have.len() {
        out.new_have[i as usize] = false;
    }
    out
}

pub fn readable(m: &Migration) -> bool {
    count_true(&m.old_have) >= m.old_k || count_true(&m.new_have) >= m.new_k
}

// the ratio readers should use: the new one once its set is complete
pub fn current(m: &Migration) -> (u64, u64) {
    if new_complete(m) {
        (m.new_k, m.new_m)
    } else {
        (m.old_k, m.old_m)
    }
}
