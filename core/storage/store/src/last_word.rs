//! What a device told the boxes before it was taken off the account
//! (docs/design/storage.md, Revoking). Its last catalog is taken in around
//! the removal, whole, from each box that has the removal: from then on that
//! box refuses the device. One found later on a box that was away may have
//! been written after the removal, and nothing in it tells: a catalog is
//! sealed with keys all devices share, and a box does not say when it came.
//! So of that one only what adds is taken, never a delete, never one version
//! in another's place; then it goes from the box.
use super::*;

// a catalog still on a box this long after it was first seen there, though
// the box has the removal, was left behind: whoever removed the device takes
// it in and away within moments
const LEFT_AFTER: u64 = 3600;

impl Client {
    // a catalog sealed under any generation its device knew
    pub(super) fn open_catalog(&self, name: &str, sealed: &[u8]) -> Option<Catalog> {
        let plain = self.ring.gens.values().rev().find_map(|k| crypto::open(&k.index, name.as_bytes(), sealed).ok())?;
        Catalog::decode(&plain).ok()
    }

    // The catalog `device` last told, from `places`, as a sync takes one in.
    // `read`: those taken in already
    pub(super) fn take_last_catalog(&mut self, device: u64, places: &[u64], read: &mut BTreeSet<Hash>) -> Result<(), Error> {
        let mut any = false;
        for place in places {
            let Some(sealed) = self.stores.get(place).and_then(|s| s.get(&index_name(device)).ok()) else { continue };
            if !read.insert(*blake3::hash(&sealed).as_bytes()) {
                continue;
            }
            if let Some(c) = self.open_catalog(&index_name(device), &sealed).filter(|c| c.device == device) {
                self.cat.absorb(&c);
                any = true;
            }
        }
        if any {
            self.rebuild_parents();
            self.find_coming();
            self.save()?;
        }
        Ok(())
    }

    // the places that hold this device's account as it is now
    pub(super) fn places_with_account(&self) -> Vec<u64> {
        let now = self.account.encode();
        self.stores.iter().filter(|(_, s)| s.get(ACCOUNT).is_ok_and(|b| b == now)).map(|(p, _)| *p).collect()
    }

    // Whether a removed device's catalog at `place` is there to be taken in
    // and away: that box refuses the device by now, and nobody else did it
    pub(super) fn left_behind(&mut self, device: u64, place: u64) -> bool {
        let now = self.now();
        let first = *self.left_seen.entry((device, place)).or_insert(now);
        !self.reading_only && now.saturating_sub(first) >= LEFT_AFTER && self.places_with_account().contains(&place)
    }

    pub(super) fn last_catalog(&self, device: u64, place: u64) -> Option<Catalog> {
        let sealed = self.stores.get(&place)?.get(&index_name(device)).ok()?;
        self.open_catalog(&index_name(device), &sealed).filter(|c| c.device == device)
    }

    pub(super) fn delete_catalog(&self, device: u64, place: u64) {
        let Some(s) = self.stores.get(&place) else { return };
        let marks = format!("{device:016x}.");
        for n in s.list("index/").unwrap_or_default() {
            if n.strip_prefix(MARKS).is_some_and(|x| x.starts_with(&marks)) {
                let _ = s.delete(&n);
            }
        }
        let _ = s.delete(&index_name(device));
    }

    // whether the account's chain once listed this device and does no more
    pub(super) fn taken_off(&self, device: u64) -> bool {
        self.cat.retired.contains(&device) && !self.account.devices().iter().any(|m| m.id == device)
    }

    // Of a catalog found after its device was taken off: the newest version
    // of each file it saved that nobody here knows of. A new file at its own
    // name; a change to a file that is known here as a file of its own beside
    // it, so that no app and no person finds anything of theirs replaced.
    // Whether there was any
    pub(super) fn add_from_removed(&mut self, c: &Catalog) -> bool {
        let known: BTreeSet<VersionId> = self.cat.index.versions.iter().map(|v| v.id).collect();
        let replaced: BTreeSet<VersionId> = c.index.versions.iter().filter_map(|v| v.parent).collect();
        let stored = |id: &Hash| c.chunks.get(id).filter(|l| c.bundles.get(&l.bundle).is_some_and(|b| b.state == BundleState::Stored));
        let mut any = false;
        for v in &c.index.versions {
            if v.id.device != c.device || v.deleted || known.contains(&v.id) || replaced.contains(&v.id) || contains_id(&c.index.forgotten, &v.id) {
                continue;
            }
            let Some(path) = std::str::from_utf8(&v.path).ok().filter(|p| clean_path(p).is_ok_and(|q| q == **p)) else { continue };
            let Some(refs) = c.manifests.get(&v.content) else { continue };
            // what never went up whole is not to be had from any box
            if !refs.iter().all(|r| self.has_chunk(&r.id) || stored(&r.id).is_some_and(|l| !self.cat.gone.contains(&l.bundle))) {
                continue;
            }
            let (at, version) = if v.parent.is_none() && self.versions_of(path).is_empty() {
                (path.to_string(), v.clone())
            } else {
                let name = c.devices.get(&c.device).or_else(|| self.cat.devices.get(&c.device)).cloned().unwrap_or_else(|| "a removed device".into());
                let at = beside(path, &name);
                let version = Version { id: self.cat.next_id(), path: at.clone().into_bytes(), parent: None, ..v.clone() };
                (at, version)
            };
            if [path, &at].iter().any(|p| self.heads_of(p).iter().any(|h| h.content == v.content && h.size == v.size)) {
                continue;
            }
            for r in refs {
                if let Some(l) = stored(&r.id).filter(|_| !self.has_chunk(&r.id)) {
                    self.cat.bundles.entry(l.bundle).or_insert_with(|| c.bundles[&l.bundle].clone());
                    self.cat.chunks.insert(r.id, *l);
                }
            }
            self.cat.manifests.entry(v.content).or_insert_with(|| refs.clone());
            self.insert_version(version);
            any = true;
        }
        any
    }
}

fn index_name(device: u64) -> String {
    format!("index/{device:016x}")
}

// `notes/list (from phone).txt` for `notes/list.txt`
fn beside(path: &str, device: &str) -> String {
    let device: String = device.chars().map(|c| if c == '/' || c.is_control() { ' ' } else { c }).take(40).collect();
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(d, n)| (d, n));
    let (stem, end) = name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    let name = format!("{stem} (from {}){end}", device.trim());
    if dir.is_empty() { name } else { format!("{dir}/{name}") }
}

#[cfg(test)]
mod tests {
    use super::beside;

    #[test]
    fn a_name_beside() {
        assert_eq!(beside("notes/list.txt", "phone"), "notes/list (from phone).txt");
        assert_eq!(beside("a.b/README", "a/b\n"), "a.b/README (from a b)");
        assert_eq!(beside(".env", "phone"), ".env (from phone)");
    }
}
