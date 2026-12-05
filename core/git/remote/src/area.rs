// Where a repository's records and packs are kept. A private repository is
// files in the owner's storage, encrypted on the device like any other file
// (git/<repo>/...). A public one is published unencrypted, on purpose, to
// every box the device reaches (git/pub/<repo>/... in the owner's space),
// where boxes serve it (git.md).

use commonty_storage::boxes::PieceStore;
use commonty_storage::client::Client;
use std::collections::{BTreeMap, BTreeSet};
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
    fn put_all(&mut self, pack: Option<(&str, &[u8])>, records: &[(String, Vec<u8>)]) -> Result<(), String>;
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
    fn put_all(&mut self, pack: Option<(&str, &[u8])>, records: &[(String, Vec<u8>)]) -> Result<(), String> {
        if let Some((id, bytes)) = pack {
            check_pack(bytes, id)?;
            self.c
                .put(&format!("{}packs/{id}.pack", self.base), bytes)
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

fn hash_hex(b: &[u8]) -> String {
    crate::record::hex(blake3::hash(b).as_bytes())
}

// A name that says what its bytes hash to: records ("tips/<id>",
// "meta/<id>") and pack parts ("packs/<pack>.<parts>.<i>.<part hash>").
// Bytes a box changed are found, and the next box is asked.
fn checks_out(name: &str, bytes: &[u8]) -> bool {
    let leaf = name.rsplit('/').next().unwrap_or("");
    let want = if name.starts_with("packs/") {
        match part_name(leaf) {
            Some(p) => p.hash,
            None => return false,
        }
    } else {
        leaf.to_string()
    };
    want.len() == 64 && hash_hex(bytes) == want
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

    // every pack's parts as boxes list them: by (pack, number of parts),
    // each part's possible hashes; a box may list a set of its own making,
    // so every complete set is a candidate and the pack's hash decides
    fn parts(&self) -> BTreeMap<(String, u32), BTreeMap<u32, BTreeSet<String>>> {
        let mut out: BTreeMap<(String, u32), BTreeMap<u32, BTreeSet<String>>> = BTreeMap::new();
        for s in &self.stores {
            for n in self.listed(s.as_ref(), "packs") {
                if let Some(p) = part_name(&n) {
                    out.entry((p.id, p.total))
                        .or_default()
                        .entry(p.index)
                        .or_default()
                        .insert(p.hash);
                }
            }
        }
        out.retain(|(_, total), have| have.len() as u32 == *total);
        out
    }
}

pub struct PartName {
    pub id: String,
    pub total: u32,
    pub index: u32,
    pub hash: String,
}

// "<pack>.<parts>.<i>.<part hash>"
pub fn part_name(n: &str) -> Option<PartName> {
    let mut p = n.split('.');
    let id = p.next()?;
    let total: u32 = p.next()?.parse().ok()?;
    let index: u32 = p.next()?.parse().ok()?;
    let hash = p.next()?;
    let hexy = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if p.next().is_some() || !hexy(id) || !hexy(hash) || index >= total || total == 0 {
        return None;
    }
    Some(PartName {
        id: id.to_string(),
        total,
        index,
        hash: hash.to_string(),
    })
}

impl Area for Public {
    fn names(&mut self, dir: &str) -> Vec<String> {
        let mut all = BTreeSet::new();
        for s in &self.stores {
            all.extend(self.listed(s.as_ref(), dir));
        }
        all.into_iter().collect()
    }
    // the first box's bytes that hash to the name; a box that withholds or
    // changes them costs a lookup at the next
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let full = format!("{}{name}", self.base);
        let mut last = "no box holds it".to_string();
        for s in &self.stores {
            match s.get(&full) {
                Ok(b) if checks_out(name, &b) => return Ok(b),
                Ok(_) => last = format!("{name}: a box answered with other bytes"),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String> {
        let sets: Vec<_> = self.parts().into_iter().filter(|((p, _), _)| p == id).collect();
        'sets: for ((_, total), have) in sets {
            let mut out = Vec::new();
            for (i, hashes) in &have {
                let got = hashes
                    .iter()
                    .find_map(|h| self.get(&format!("packs/{id}.{total}.{i}.{h}")).ok());
                match got {
                    Some(b) => out.extend(b),
                    None => continue 'sets,
                }
            }
            // the pack's name is its hash: the whole is checked too
            if hash_hex(&out) == id {
                return Ok(out);
            }
        }
        Err(format!("no box holds pack {id} whole"))
    }
    fn packs(&mut self) -> Vec<String> {
        self.parts()
            .into_keys()
            .map(|(id, _)| id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn put_all(&mut self, pack: Option<(&str, &[u8])>, records: &[(String, Vec<u8>)]) -> Result<(), String> {
        let mut parts = Vec::new();
        if let Some((id, bytes)) = pack {
            check_pack(bytes, id)?;
            let total = bytes.len().div_ceil(PART).max(1) as u32;
            for (i, chunk) in bytes.chunks(PART).enumerate() {
                parts.push((format!("packs/{id}.{total}.{i}.{}", hash_hex(chunk)), chunk.to_vec()));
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

// a pack is stored only under its own hash
pub fn check_pack(bytes: &[u8], id: &str) -> Result<(), String> {
    if hash_hex(bytes) != id {
        return Err("the pack changed on its way to storage".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::MemStore;

    fn two() -> (Arc<MemStore>, Arc<MemStore>, Public) {
        let (bad, good) = (Arc::new(MemStore::new(1 << 30)), Arc::new(MemStore::new(1 << 30)));
        let p = Public::new(vec![bad.clone() as Arc<dyn PieceStore>, good.clone()], "demo");
        (bad, good, p)
    }

    #[test]
    fn a_box_that_changes_or_withholds_is_passed_over() {
        let (bad, _good, mut p) = two();
        let pack: Vec<u8> = (0..(PART + 1000)).map(|i| (i * 31 % 251) as u8).collect();
        let id = hash_hex(&pack);
        let rec = b"a record".to_vec();
        let rid = hash_hex(&rec);
        p.put_all(Some((&id, &pack[..])), &[(format!("tips/{rid}"), rec.clone())]).unwrap();
        // the first box changes the record and one part, and makes up a set of parts
        let base = "git/pub/demo/";
        bad.put(&format!("{base}tips/{rid}"), b"another record").unwrap();
        let names = bad.list(&format!("{base}packs/")).unwrap();
        bad.put(&names[0], b"garbage").unwrap();
        let fake = vec![9u8; 10];
        bad.put(&format!("{base}packs/{id}.1.0.{}", hash_hex(&fake)), &fake).unwrap();
        assert_eq!(p.get(&format!("tips/{rid}")).unwrap(), rec);
        assert_eq!(p.packs(), vec![id.clone()]);
        assert_eq!(p.get_pack(&id).unwrap(), pack);
        // it withholds instead
        bad.wipe();
        assert_eq!(p.get(&format!("tips/{rid}")).unwrap(), rec);
        assert_eq!(p.get_pack(&id).unwrap(), pack);
        // bytes that are not the pack named are not sent
        assert!(p.put_all(Some((&id, &b"not that pack"[..])), &[]).is_err());
    }
}
