use crate::order::{compare_bytes, compare_hash, compare_u64, Hash};
use core::cmp::Ordering;

// a version is named by the device that made it and that device's counter
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VersionId {
    pub device: u64,
    pub seq: u64,
}

// One save of one path. A delete is a version with `deleted`; a rename is a
// delete at the old path and a version at the new one, both children of the
// old version. `content` names the file's chunk list.
#[derive(Debug)]
pub struct Version {
    pub id: VersionId,
    pub path: Vec<u8>,
    pub parent: Option<VersionId>,
    pub content: Hash,
    pub size: u64,
    pub time: u64,
    pub deleted: bool,
}

fn copy_parent(p: &Option<VersionId>) -> Option<VersionId> {
    match p {
        None => None,
        Some(x) => Some(VersionId {
            device: x.device,
            seq: x.seq,
        }),
    }
}

// written out rather than derived: the derives reach std code Aeneas has no model of
impl Clone for Version {
    fn clone(&self) -> Version {
        Version {
            id: self.id,
            path: self.path.clone(),
            parent: copy_parent(&self.parent),
            content: self.content,
            size: self.size,
            time: self.time,
            deleted: self.deleted,
        }
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Version) -> bool {
        matches!(compare_version(self, other), Ordering::Equal)
    }
}

impl Eq for Version {}

impl Default for Index {
    fn default() -> Index {
        Index {
            versions: Vec::new(),
            forgotten: Vec::new(),
        }
    }
}

// An owner's file index: every version seen, and the versions history
// thinning or a confirmed purge let go. Both only grow, so merging is a union.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub versions: Vec<Version>,
    pub forgotten: Vec<VersionId>,
}

pub fn compare_id(a: &VersionId, b: &VersionId) -> Ordering {
    match compare_u64(a.device, b.device) {
        Ordering::Equal => compare_u64(a.seq, b.seq),
        o => o,
    }
}

fn compare_parent(a: &Option<VersionId>, b: &Option<VersionId>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) => compare_id(x, y),
    }
}

// the canonical order: by path, then id, then every other field
pub fn compare_version(a: &Version, b: &Version) -> Ordering {
    match compare_bytes(&a.path, &b.path) {
        Ordering::Equal => {}
        o => return o,
    }
    match compare_id(&a.id, &b.id) {
        Ordering::Equal => {}
        o => return o,
    }
    match compare_parent(&a.parent, &b.parent) {
        Ordering::Equal => {}
        o => return o,
    }
    match compare_hash(&a.content, &b.content) {
        Ordering::Equal => {}
        o => return o,
    }
    match compare_u64(a.size, b.size) {
        Ordering::Equal => {}
        o => return o,
    }
    match compare_u64(a.time, b.time) {
        Ordering::Equal => {}
        o => return o,
    }
    compare_u64(a.deleted as u64, b.deleted as u64)
}

pub fn versions_canonical(v: &[Version]) -> bool {
    let mut i = 1;
    while i < v.len() {
        if !matches!(compare_version(&v[i - 1], &v[i]), Ordering::Less) {
            return false;
        }
        i += 1;
    }
    true
}

pub fn ids_canonical(v: &[VersionId]) -> bool {
    let mut i = 1;
    while i < v.len() {
        if !matches!(compare_id(&v[i - 1], &v[i]), Ordering::Less) {
            return false;
        }
        i += 1;
    }
    true
}

pub fn canonical(idx: &Index) -> bool {
    versions_canonical(&idx.versions) && ids_canonical(&idx.forgotten)
}

// sorted union of two canonical lists
pub fn merge_versions(a: &[Version], b: &[Version]) -> Vec<Version> {
    let mut out: Vec<Version> = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < a.len() && j < b.len() {
        match compare_version(&a[i], &b[j]) {
            Ordering::Less => {
                out.push(a[i].clone());
                i += 1;
            }
            Ordering::Greater => {
                out.push(b[j].clone());
                j += 1;
            }
            Ordering::Equal => {
                out.push(a[i].clone());
                i += 1;
                j += 1;
            }
        }
    }
    while i < a.len() {
        out.push(a[i].clone());
        i += 1;
    }
    while j < b.len() {
        out.push(b[j].clone());
        j += 1;
    }
    out
}

pub fn merge_ids(a: &[VersionId], b: &[VersionId]) -> Vec<VersionId> {
    let mut out: Vec<VersionId> = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < a.len() && j < b.len() {
        match compare_id(&a[i], &b[j]) {
            Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    while i < a.len() {
        out.push(a[i]);
        i += 1;
    }
    while j < b.len() {
        out.push(b[j]);
        j += 1;
    }
    out
}

pub fn merge(a: &Index, b: &Index) -> Index {
    Index {
        versions: merge_versions(&a.versions, &b.versions),
        forgotten: merge_ids(&a.forgotten, &b.forgotten),
    }
}

// bottom-up merge sort that also drops repeats: any list becomes canonical
pub fn sort_versions(v: &[Version]) -> Vec<Version> {
    let mut runs: Vec<Vec<Version>> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        runs.push(vec![v[i].clone()]);
        i += 1;
    }
    while runs.len() > 1 {
        let mut next: Vec<Vec<Version>> = Vec::new();
        let mut j = 0;
        while j + 1 < runs.len() {
            next.push(merge_versions(&runs[j], &runs[j + 1]));
            j += 2;
        }
        if j < runs.len() {
            next.push(runs[j].clone());
        }
        runs = next;
    }
    if runs.len() == 1 {
        runs[0].clone()
    } else {
        Vec::new()
    }
}

pub fn sort_ids(v: &[VersionId]) -> Vec<VersionId> {
    let mut runs: Vec<Vec<VersionId>> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        runs.push(vec![v[i]]);
        i += 1;
    }
    while runs.len() > 1 {
        let mut next: Vec<Vec<VersionId>> = Vec::new();
        let mut j = 0;
        while j + 1 < runs.len() {
            next.push(merge_ids(&runs[j], &runs[j + 1]));
            j += 2;
        }
        if j < runs.len() {
            next.push(runs[j].clone());
        }
        runs = next;
    }
    if runs.len() == 1 {
        runs[0].clone()
    } else {
        Vec::new()
    }
}

pub fn insert(idx: &Index, v: &Version) -> Index {
    let one = vec![v.clone()];
    Index {
        versions: merge_versions(&idx.versions, &one),
        forgotten: idx.forgotten.clone(),
    }
}

pub fn forget(idx: &Index, ids: &[VersionId]) -> Index {
    Index {
        versions: idx.versions.clone(),
        forgotten: merge_ids(&idx.forgotten, &sort_ids(ids)),
    }
}

pub fn contains_id(sorted: &[VersionId], id: &VersionId) -> bool {
    let mut lo = 0;
    let mut hi = sorted.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match compare_id(&sorted[mid], id) {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => return true,
        }
    }
    false
}

// every id some version names as its parent, sorted
pub fn parents(idx: &Index) -> Vec<VersionId> {
    let mut ps: Vec<VersionId> = Vec::new();
    let mut i = 0;
    while i < idx.versions.len() {
        if let Some(p) = idx.versions[i].parent {
            ps.push(p);
        }
        i += 1;
    }
    sort_ids(&ps)
}

// a head is a version nothing has replaced yet
pub fn heads(idx: &Index) -> Vec<bool> {
    let ps = parents(idx);
    let mut out: Vec<bool> = Vec::new();
    let mut i = 0;
    while i < idx.versions.len() {
        out.push(!contains_id(&ps, &idx.versions[i].id));
        i += 1;
    }
    out
}

// One row of the listing: `at` points into `versions`. A conflict row is
// shown beside the winner under conflict_name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub at: u64,
    pub conflict: bool,
}

// which of two competing heads keeps the name: the later save, then the id
fn wins_over(a: &Version, b: &Version) -> bool {
    if a.time != b.time {
        return a.time > b.time;
    }
    matches!(compare_id(&a.id, &b.id), Ordering::Greater)
}

fn listed(idx: &Index, is_head: &[bool], i: usize) -> bool {
    is_head[i] && !idx.versions[i].deleted && !contains_id(&idx.forgotten, &idx.versions[i].id)
}

// The files as the owner sees them: per path, every live head, the winner
// first. Paths come in canonical order. Assumes a canonical index.
pub fn listing(idx: &Index) -> Vec<Entry> {
    let is_head = heads(idx);
    let mut out: Vec<Entry> = Vec::new();
    let mut start = 0;
    while start < idx.versions.len() {
        let mut end = start + 1;
        while end < idx.versions.len()
            && matches!(
                compare_bytes(&idx.versions[end].path, &idx.versions[start].path),
                Ordering::Equal
            )
        {
            end += 1;
        }
        let mut winner: Option<usize> = None;
        let mut i = start;
        while i < end {
            if listed(idx, &is_head, i) {
                winner = match winner {
                    None => Some(i),
                    Some(w) => {
                        if wins_over(&idx.versions[i], &idx.versions[w]) {
                            Some(i)
                        } else {
                            Some(w)
                        }
                    }
                };
            }
            i += 1;
        }
        if let Some(w) = winner {
            out.push(Entry {
                at: w as u64,
                conflict: false,
            });
            let mut j = start;
            while j < end {
                if j != w && listed(idx, &is_head, j) {
                    out.push(Entry {
                        at: j as u64,
                        conflict: true,
                    });
                }
                j += 1;
            }
        }
        start = end;
    }
    out
}

fn in_history(idx: &Index, path: &[u8], i: usize) -> bool {
    let v = &idx.versions[i];
    matches!(compare_bytes(&v.path, path), Ordering::Equal) && !contains_id(&idx.forgotten, &v.id)
}

// versions of one path still kept, oldest id first
pub fn history(idx: &Index, path: &[u8]) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    let mut i = 0;
    while i < idx.versions.len() {
        if in_history(idx, path, i) {
            out.push(i as u64);
        }
        i += 1;
    }
    out
}

// "dir/report.pdf" from "laptop" -> "dir/report (conflict from laptop).pdf"
pub fn conflict_name(path: &[u8], device: &[u8]) -> Vec<u8> {
    let mut name_start = 0;
    let mut i = 0;
    while i < path.len() {
        if path[i] == b'/' {
            name_start = i + 1;
        }
        i += 1;
    }
    let mut dot = path.len();
    let mut j = name_start + 1;
    while j < path.len() {
        if path[j] == b'.' {
            dot = j;
        }
        j += 1;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut a = 0;
    while a < dot {
        out.push(path[a]);
        a += 1;
    }
    let tag = b" (conflict from ";
    let mut b = 0;
    while b < tag.len() {
        out.push(tag[b]);
        b += 1;
    }
    let mut c = 0;
    while c < device.len() {
        out.push(device[c]);
        c += 1;
    }
    out.push(b')');
    let mut d = dot;
    while d < path.len() {
        out.push(path[d]);
        d += 1;
    }
    out
}
