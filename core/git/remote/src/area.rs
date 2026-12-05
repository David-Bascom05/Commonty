// Where a repository's records and packs are kept. A private repository is
// files in the owner's storage, encrypted on the device like any other file
// (git/<repo>/...). A public one is published unencrypted, on purpose, to
// every box the device reaches (git/pub/<repo>/... in the owner's space),
// where boxes serve it (git.md).

use commonty_storage::boxes::PieceStore;
use commonty_storage::client::Client;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

// a part of a public pack: one box request carries one (wire::MOST_FRAME)
pub const PART: usize = 16 << 20;

pub trait Area {
    // the names in a directory of the repository ("tips", "meta", "packs")
    fn names(&mut self, dir: &str) -> Vec<String>;
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String>;
    // a pack's whole bytes
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String>;
    // the packs kept whole
    fn packs(&mut self) -> Vec<String>;
    // Written in order: packs before the records that need them. Anything
    // that fails stops the rest where it failed, so no place ever holds a
    // record whose objects it lacks.
    fn put_all(&mut self, pack: Option<(&str, &Path)>, records: &[(String, Vec<u8>)]) -> Result<(), String>;
    fn delete(&mut self, name: &str) -> Result<(), String>;
    // finished: uploaded where it can be
    fn done(&mut self) -> Result<(), String>;
}

pub struct Private<'a> {
    pub c: &'a mut Client,
    base: String,
}

impl<'a> Private<'a> {
    pub fn new(c: &'a mut Client, repo: &str) -> Private<'a> {
        Private {
            c,
            base: format!("git/{repo}/"),
        }
    }
}

impl Area for Private<'_> {
    fn names(&mut self, dir: &str) -> Vec<String> {
        let under = format!("{}{dir}/", self.base);
        self.c
            .list()
            .into_iter()
            .filter(|l| !l.conflict)
            .filter_map(|l| l.path.strip_prefix(&under).map(str::to_string))
            .filter(|n| !n.contains('/'))
            .collect()
    }
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.c
            .get(&format!("{}{name}", self.base))
            .map_err(|e| e.to_string())
    }
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String> {
        self.get(&format!("packs/{id}.pack"))
    }
    fn packs(&mut self) -> Vec<String> {
        self.names("packs")
            .into_iter()
            .filter_map(|n| n.strip_suffix(".pack").map(str::to_string))
            .collect()
    }
    fn put_all(&mut self, pack: Option<(&str, &Path)>, records: &[(String, Vec<u8>)]) -> Result<(), String> {
        if let Some((id, file)) = pack {
            let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
            self.c
                .put_reader(&format!("{}packs/{id}.pack", self.base), f)
                .map_err(|e| e.to_string())?;
        }
        for (name, bytes) in records {
            self.c
                .put(&format!("{}{name}", self.base), bytes)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        self.c
            .delete(&format!("{}{name}", self.base))
            .map_err(|e| e.to_string())
    }
    fn done(&mut self) -> Result<(), String> {
        // saved on the device already; uploaded now if a box answers, else
        // at the next sync
        self.c.sync().map(|_| ()).map_err(|e| e.to_string())
    }
}

pub struct Public {
    pub stores: Vec<Arc<dyn PieceStore>>,
    base: String,
    // stores a write did not reach
    pub missed: usize,
}

impl Public {
    pub fn new(stores: Vec<Arc<dyn PieceStore>>, repo: &str) -> Public {
        Public {
            stores,
            base: format!("git/pub/{repo}/"),
            missed: 0,
        }
    }

    pub fn of(c: &Client, repo: &str) -> Public {
        let stores = c
            .cat
            .boxes
            .iter()
            .filter_map(|b| c.store(b.place).cloned())
            .collect();
        Public::new(stores, repo)
    }

    fn listed(&self, s: &dyn PieceStore, dir: &str) -> Vec<String> {
        let under = format!("{}{dir}/", self.base);
        s.list(&under)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|n| n.strip_prefix(&under).map(str::to_string))
            .filter(|n| !n.contains('/'))
            .collect()
    }

    // every part of a pack, by pack: (parts it has, parts there are)
    fn parts(&self) -> BTreeMap<String, (BTreeSet<u32>, u32)> {
        let mut out: BTreeMap<String, (BTreeSet<u32>, u32)> = BTreeMap::new();
        for s in &self.stores {
            for n in self.listed(s.as_ref(), "packs") {
                if let Some((id, total, i)) = part_name(&n) {
                    let e = out.entry(id).or_insert((BTreeSet::new(), total));
                    if e.1 == total {
                        e.0.insert(i);
                    }
                }
            }
        }
        out
    }
}

// "<id>.<parts>.<i>"
pub fn part_name(n: &str) -> Option<(String, u32, u32)> {
    let mut p = n.split('.');
    let id = p.next()?;
    let total: u32 = p.next()?.parse().ok()?;
    let i: u32 = p.next()?.parse().ok()?;
    if p.next().is_some() || id.len() != 64 || i >= total || total == 0 {
        return None;
    }
    Some((id.to_string(), total, i))
}

impl Area for Public {
    fn names(&mut self, dir: &str) -> Vec<String> {
        let mut all = BTreeSet::new();
        for s in &self.stores {
            all.extend(self.listed(s.as_ref(), dir));
        }
        all.into_iter().collect()
    }
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let full = format!("{}{name}", self.base);
        let mut last = "no box answered".to_string();
        for s in &self.stores {
            match s.get(&full) {
                Ok(b) => return Ok(b),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String> {
        let (_, total) = self
            .parts()
            .remove(id)
            .ok_or_else(|| format!("no box holds pack {id}"))?;
        let mut out = Vec::new();
        for i in 0..total {
            out.extend(self.get(&format!("packs/{id}.{total}.{i}"))?);
        }
        // the name is the pack's hash: a box that changed a byte is found here
        if crate::record::hex(blake3::hash(&out).as_bytes()) != id {
            return Err(format!("pack {id} does not match its name"));
        }
        Ok(out)
    }
    fn packs(&mut self) -> Vec<String> {
        self.parts()
            .into_iter()
            .filter(|(_, (have, total))| have.len() as u32 == *total)
            .map(|(id, _)| id)
            .collect()
    }
    fn put_all(&mut self, pack: Option<(&str, &Path)>, records: &[(String, Vec<u8>)]) -> Result<(), String> {
        let mut parts = Vec::new();
        if let Some((id, file)) = pack {
            let mut f = std::fs::File::open(file).map_err(|e| e.to_string())?;
            let len = f.metadata().map_err(|e| e.to_string())?.len();
            let total = len.div_ceil(PART as u64).max(1) as u32;
            for i in 0..total {
                let mut buf = Vec::with_capacity(PART);
                (&mut f)
                    .take(PART as u64)
                    .read_to_end(&mut buf)
                    .map_err(|e| e.to_string())?;
                parts.push((format!("packs/{id}.{total}.{i}"), buf));
            }
        }
        let mut reached = 0;
        self.missed = 0;
        for s in &self.stores {
            let mut ok = true;
            for (name, bytes) in parts.iter().chain(records) {
                let full = format!("{}{name}", self.base);
                // a part the box already holds is not sent again
                if name.starts_with("packs/") && s.exists(&full).unwrap_or(false) {
                    continue;
                }
                if s.put(&full, bytes).is_err() {
                    ok = false;
                    break;
                }
            }
            if ok {
                reached += 1;
            } else {
                self.missed += 1;
            }
        }
        if reached == 0 {
            return Err("no box took it: a public repository needs a box to push to".into());
        }
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        let full = format!("{}{name}", self.base);
        for s in &self.stores {
            let _ = s.delete(&full);
        }
        Ok(())
    }
    fn done(&mut self) -> Result<(), String> {
        Ok(())
    }
}
