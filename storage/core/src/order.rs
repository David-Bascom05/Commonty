use core::cmp::Ordering;

// bool equality spelled out (derived `==` on bools reaches std code Aeneas lacks)
pub fn same_bool(a: bool, b: bool) -> bool {
    if a {
        b
    } else {
        !b
    }
}

pub fn compare_u64(a: u64, b: u64) -> Ordering {
    if a < b {
        Ordering::Less
    } else if a > b {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

pub fn compare_bytes(a: &[u8], b: &[u8]) -> Ordering {
    let mut i = 0;
    while i < a.len() && i < b.len() {
        if a[i] < b[i] {
            return Ordering::Less;
        }
        if a[i] > b[i] {
            return Ordering::Greater;
        }
        i += 1;
    }
    compare_u64(a.len() as u64, b.len() as u64)
}

pub type Hash = [u8; 32];

pub fn compare_hash(a: &Hash, b: &Hash) -> Ordering {
    let mut i = 0;
    while i < 32 {
        if a[i] < b[i] {
            return Ordering::Less;
        }
        if a[i] > b[i] {
            return Ordering::Greater;
        }
        i += 1;
    }
    Ordering::Equal
}

// true when `a` is sorted ascending with no repeats
pub fn hashes_strictly_sorted(a: &[Hash]) -> bool {
    let mut i = 1;
    while i < a.len() {
        if !matches!(compare_hash(&a[i - 1], &a[i]), Ordering::Less) {
            return false;
        }
        i += 1;
    }
    true
}

pub fn contains_hash(sorted: &[Hash], h: &Hash) -> bool {
    let mut lo = 0;
    let mut hi = sorted.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match compare_hash(&sorted[mid], h) {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => return true,
        }
    }
    false
}

pub fn contains_u64(list: &[u64], x: u64) -> bool {
    let mut i = 0;
    while i < list.len() {
        if list[i] == x {
            return true;
        }
        i += 1;
    }
    false
}

pub fn count_u64(list: &[u64], x: u64) -> u64 {
    let mut n = 0;
    let mut i = 0;
    while i < list.len() {
        if list[i] == x {
            n += 1;
        }
        i += 1;
    }
    n
}

// ascending insertion sort: the lists it sees are a handful of pieces long
pub fn sort_u64(list: &mut [u64]) {
    let mut i = 1;
    while i < list.len() {
        let mut j = i;
        while j > 0 && list[j - 1] > list[j] {
            list.swap(j - 1, j);
            j -= 1;
        }
        i += 1;
    }
}

pub fn sort_u64_descending(list: &mut [u64]) {
    let mut i = 1;
    while i < list.len() {
        let mut j = i;
        while j > 0 && list[j - 1] < list[j] {
            list.swap(j - 1, j);
            j -= 1;
        }
        i += 1;
    }
}

pub fn distinct_u64(list: &[u64]) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < list.len() {
        if !contains_u64(&out, list[i]) {
            out.push(list[i]);
        }
        i += 1;
    }
    sort_u64(&mut out);
    out
}
