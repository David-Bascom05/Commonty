//! A disk of named files, as a crash leaves it (docs/design/sim.md, What a
//! crash leaves).
use crate::Rng;
use std::collections::BTreeMap;

/// No room for the bytes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

#[derive(Clone, Debug, Default)]
struct File {
    data: Vec<u8>,
    // how much of `data` is durable
    synced: usize,
    // the durable contents under a `write` not yet synced
    old: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
enum NameOp {
    Create(String, u64),
    Rename(String, String),
    Remove(String),
}

fn apply(names: &mut BTreeMap<String, u64>, op: &NameOp) {
    match op {
        NameOp::Create(n, id) => {
            names.insert(n.clone(), *id);
        }
        NameOp::Rename(from, to) => {
            if let Some(id) = names.remove(from) {
                names.insert(to.clone(), id);
            }
        }
        NameOp::Remove(n) => {
            names.remove(n);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Disk {
    names: BTreeMap<String, u64>,
    durable: BTreeMap<String, u64>,
    pending: Vec<NameOp>,
    files: BTreeMap<u64, File>,
    next: u64,
    capacity: u64,
    used: u64,
}

impl Disk {
    pub fn new(capacity: u64) -> Disk {
        Disk { capacity, ..Disk::default() }
    }
    fn file(&self, name: &str) -> Option<&File> {
        self.files.get(self.names.get(name)?)
    }
    pub fn read(&self, name: &str) -> Option<&[u8]> {
        self.file(name).map(|f| f.data.as_slice())
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.keys().map(String::as_str)
    }
    pub fn used(&self) -> u64 {
        self.used
    }

    fn name_op(&mut self, op: NameOp) {
        apply(&mut self.names, &op);
        self.pending.push(op);
    }
    fn open(&mut self, name: &str) -> u64 {
        if let Some(id) = self.names.get(name) {
            return *id;
        }
        self.next += 1;
        let id = self.next;
        self.files.insert(id, File::default());
        self.name_op(NameOp::Create(name.into(), id));
        id
    }
    fn room(&self, more: u64) -> Result<(), Full> {
        if self.used.saturating_add(more) > self.capacity {
            Err(Full)
        } else {
            Ok(())
        }
    }

    /// Bytes added at the end, the file made if it is not there
    pub fn append(&mut self, name: &str, bytes: &[u8]) -> Result<(), Full> {
        self.room(bytes.len() as u64)?;
        let id = self.open(name);
        self.used += bytes.len() as u64;
        if let Some(f) = self.files.get_mut(&id) {
            f.data.extend_from_slice(bytes);
        }
        Ok(())
    }

    /// The contents replaced
    pub fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), Full> {
        let had = self.read(name).map_or(0, <[u8]>::len) as u64;
        self.room((bytes.len() as u64).saturating_sub(had))?;
        let id = self.open(name);
        self.used = self.used - had + bytes.len() as u64;
        if let Some(f) = self.files.get_mut(&id) {
            if f.old.is_none() {
                f.old = Some(f.data[..f.synced].to_vec());
            }
            f.data = bytes.to_vec();
            f.synced = 0;
        }
        Ok(())
    }

    /// `from` takes the name `to`, over what was there, in one step
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        if !self.names.contains_key(from) {
            return false;
        }
        if from != to {
            self.used -= self.read(to).map_or(0, <[u8]>::len) as u64;
            self.name_op(NameOp::Rename(from.into(), to.into()));
        }
        true
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let Some(f) = self.file(name) else { return false };
        self.used -= f.data.len() as u64;
        self.name_op(NameOp::Remove(name.into()));
        true
    }

    /// The file's bytes are durable
    pub fn sync(&mut self, name: &str) {
        let Some(id) = self.names.get(name) else { return };
        if let Some(f) = self.files.get_mut(id) {
            f.synced = f.data.len();
            f.old = None;
        }
    }

    /// Creations, renames and removals are durable
    pub fn sync_names(&mut self) {
        for op in self.pending.drain(..) {
            apply(&mut self.durable, &op);
        }
        self.forget_unnamed();
    }

    fn forget_unnamed(&mut self) {
        let named: std::collections::BTreeSet<u64> = self.names.values().chain(self.durable.values()).copied().collect();
        self.files.retain(|id, _| named.contains(id));
    }

    /// Power lost
    pub fn crash(&mut self, rng: &mut Rng) {
        let survive = rng.below(self.pending.len() as u64 + 1) as usize;
        for op in self.pending.drain(..).take(survive) {
            apply(&mut self.durable, &op);
        }
        self.names = self.durable.clone();
        self.forget_unnamed();
        for f in self.files.values_mut() {
            if let Some(old) = f.old.take() {
                // a write over the file: the old, the new cut short, or the new
                match rng.below(3) {
                    0 => f.data = old,
                    1 => {
                        let cut = rng.below(f.data.len() as u64 + 1) as usize;
                        f.data.truncate(cut);
                    }
                    _ => {}
                }
            } else if f.data.len() > f.synced {
                let cut = f.synced + rng.below((f.data.len() - f.synced) as u64 + 1) as usize;
                // the length may have reached the disk before the bytes did
                if rng.chance(200) {
                    f.data[cut..].fill(0);
                } else {
                    f.data.truncate(cut);
                }
            }
            f.synced = f.data.len();
        }
        self.used = self.names.values().filter_map(|id| self.files.get(id)).map(|f| f.data.len() as u64).sum();
    }

    /// One bit of one durable byte flips
    pub fn rot(&mut self, rng: &mut Rng) -> Option<String> {
        let held: Vec<(String, u64)> = self.names.iter().filter(|(_, id)| self.files.get(id).is_some_and(|f| f.synced > 0)).map(|(n, id)| (n.clone(), *id)).collect();
        let (name, id) = held.get(rng.below(held.len() as u64) as usize)?;
        let f = self.files.get_mut(id)?;
        let at = rng.below(f.synced as u64) as usize;
        f.data[at] ^= 1 << rng.below(8);
        Some(name.clone())
    }

    pub fn wipe(&mut self) {
        *self = Disk::new(self.capacity);
    }
}
