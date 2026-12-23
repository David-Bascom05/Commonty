//! What another device saved and this one cannot read yet: its list of files
//! can name a version before the version's contents are on the boxes (a sync
//! publishes before it uploads; older releases always did). Every reader goes
//! through here (`list`, `resolve`, `get`, `read`): such a version is "still
//! on its way", the reader has the last one it can read, and a save made on
//! top of that one stands beside the newer one when it arrives (two versions,
//! kept, as any two devices' saves are), never over it.

use super::*;

/// What `read` gives
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub bytes: Vec<u8>,
    /// a newer version is saved on another device and still on its way
    pub newer_coming: bool,
}

/// The versions a reader does not see, and the older ones it sees instead
#[derive(Clone, Default)]
pub(super) struct Coming {
    // not readable yet, or replaced by a version that is
    pub(super) unread: BTreeSet<VersionId>,
    // replaced only by versions on their way: still the reader's newest
    pub(super) still_newest: BTreeSet<VersionId>,
}

impl Client {
    // whether every chunk of `v` can be had: in a bundle this device knows
    // (its own, or one stored on the boxes), or kept here. This device's own
    // saves are never on their way: one whose bundle was lost here says so
    // when read
    fn arrived(&self, v: &Version) -> bool {
        v.deleted
            || v.id.device == self.cat.device
            || self.cat.manifests.get(&v.content).is_some_and(|refs| {
                refs.iter().all(|r| {
                    self.cat.chunks.get(&r.id).is_some_and(|l| self.cat.bundles.contains_key(&l.bundle)) || self.dir.join(KEEP).join(hex(&r.id)).exists()
                })
            })
    }

    /// How many files have a newest version that is still on its way: `list`
    /// has the one before it, or nothing
    pub fn on_their_way(&self) -> usize {
        let versions = &self.cat.index.versions;
        let replaced: BTreeSet<VersionId> = versions.iter().filter_map(|v| v.parent).collect();
        versions.iter().filter(|v| !replaced.contains(&v.id) && !self.arrived(v)).count()
    }

    // After the catalog took in another's: which versions are on their way
    pub(super) fn find_coming(&mut self) {
        let versions = &self.cat.index.versions;
        let coming: BTreeSet<VersionId> = versions.iter().filter(|v| !self.arrived(v)).map(|v| v.id).collect();
        if coming.is_empty() {
            self.coming = Default::default();
            return;
        }
        let parent: BTreeMap<VersionId, VersionId> = versions.iter().filter_map(|v| v.parent.map(|p| (v.id, p))).collect();
        // every ancestor of a readable version is replaced by it
        let mut replaced = BTreeSet::new();
        for v in versions.iter().filter(|v| !coming.contains(&v.id)) {
            let mut at = v.parent;
            while let Some(p) = at.filter(|p| replaced.insert(*p)) {
                at = parent.get(&p).copied();
            }
        }
        let mut still_newest = BTreeSet::new();
        for c in &coming {
            let mut at = parent.get(c).copied();
            // bounded: a hostile catalog's parents could make a ring
            for _ in 0..versions.len() {
                match at {
                    Some(p) if coming.contains(&p) => at = parent.get(&p).copied(),
                    _ => break,
                }
            }
            if let Some(p) = at.filter(|p| !replaced.contains(p) && !coming.contains(p)) {
                still_newest.insert(p);
            }
        }
        let readable_child: BTreeSet<VersionId> = versions.iter().filter(|v| !coming.contains(&v.id)).filter_map(|v| v.parent).collect();
        let mut unread = coming;
        unread.extend(replaced.into_iter().filter(|p| !readable_child.contains(p)));
        self.coming = Arc::new(Coming { unread, still_newest });
    }

    /// Whether a newer version of the file at `path` is on its way from
    /// another device
    pub fn on_its_way(&self, path: &str) -> bool {
        let Ok(path) = clean_path(path) else { return false };
        !self.coming.unread.is_empty()
            && self.cat.index.versions[self.path_range(&path)].iter().any(|v| self.coming.unread.contains(&v.id) && !self.parents.contains(&v.id))
    }

    /// The file's last version this device can read, and whether a newer one
    /// is on its way. `Error::OnItsWay`: it is new, and none can be read yet
    pub fn read(&self, name: &str) -> Result<Read, Error> {
        let v = self.resolve(name)?;
        let path = String::from_utf8_lossy(&v.path).into_owned();
        Ok(Read { bytes: self.read_version(v)?, newer_coming: self.on_its_way(&path) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a bundle this device lost (a failed log append) is an error on its own
    // file, not a wait for another device
    #[test]
    fn a_save_of_this_device_is_never_on_its_way() {
        let dir = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&dir.path().join("c"), "laptop").unwrap();
        c.put("a.txt", b"mine").unwrap();
        c.cat.bundles.clear();
        c.find_coming();
        assert!(c.list().iter().any(|l| l.path == "a.txt"), "hidden");
        assert!(!c.on_its_way("a.txt"));
        assert!(!matches!(c.get("a.txt"), Err(Error::OnItsWay(_))));
    }
}
