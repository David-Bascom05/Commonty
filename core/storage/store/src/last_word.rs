//! What a device told the boxes before it was taken off the account
//! (docs/design/storage.md, Revoking). Its last catalog is taken in around
//! the removal, whole, from each box that has the removal: from then on that
//! box refuses the device. One found later on a box that was away may have
//! been written after the removal, and nothing in it tells: a catalog is
//! sealed with keys all devices share, and a box does not say when it came.
//! So the files in it that nobody here knows go into one plain folder, "From
//! phone, removed Dec 23", under the names they had, those of apps too: no
//! app reads there, nothing is replaced and nothing deleted. As many as there
//! is room for; then the catalog goes from the box, unless some did not fit.
use super::*;

// a catalog still on a box this long after it was first seen there, though
// the box has the removal, was left behind: whoever removed the device takes
// it in and away within moments
const LEFT_AFTER: u64 = 3600;
// files taken from one at most: a list of names costs every device room too
const MOST_LEFT: usize = 10_000;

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
            self.find_coming();
            self.save()?;
        }
        Ok(())
    }

    // The places that refuse `device` from now on: the account they hold has
    // the link that took it off. It is this device's account, or goes on from
    // it (another device may have changed it since), or ends before it but
    // past that link. One that only does not list `device` may be from before
    // it was added: whoever brings the links in between is taken there
    pub(super) fn places_without(&self, device: u64) -> Vec<u64> {
        let without = |s: &Arc<dyn PieceStore>| {
            let Ok(a) = s.get(ACCOUNT).map_err(Error::from).and_then(|b| Account::decode(&b)) else { return false };
            let past = || self.account.dropped_at(device).is_some_and(|n| a.len() >= n) && self.account.extends(&a);
            a.devices().iter().all(|m| m.id != device) && ((a.extends(&self.account) && a.valid()) || past())
        };
        self.stores.iter().filter(|(_, s)| without(s)).map(|(p, _)| *p).collect()
    }

    // Whether a removed device's catalog at `place` is there to be taken in
    // and away: that box refuses the device by now, and nobody else did it
    pub(super) fn left_behind(&mut self, device: u64, place: u64) -> bool {
        let now = self.now();
        let first = *self.left_seen.entry((device, place)).or_insert(now);
        !self.reading_only && now.saturating_sub(first) >= LEFT_AFTER && self.places_without(device).contains(&place)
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
    // of each file it saved that nobody here knows of, into the folder.
    // Whether all of them are here now
    pub(super) fn add_from_removed(&mut self, c: &Catalog) -> bool {
        let known: BTreeSet<VersionId> = self.cat.index.versions.iter().map(|v| v.id).collect();
        let replaced: BTreeSet<VersionId> = c.index.versions.iter().filter_map(|v| v.parent).collect();
        let name = c.devices.get(&c.device).or_else(|| self.cat.devices.get(&c.device)).cloned().unwrap_or_default();
        let folder = folder_of(&name, self.now());
        // What came into such a folder before, on another day too, moved out
        // or deleted since: it does not come twice
        let earlier = folder.rsplit_once(' ').and_then(|f| f.0.rsplit_once(' ')).map_or("", |f| f.0);
        let mut came: BTreeSet<(Vec<u8>, Hash)> = BTreeSet::new();
        for v in self.cat.index.versions.iter().filter(|v| !v.deleted && v.path.starts_with(earlier.as_bytes())) {
            let Some(at) = v.path.iter().position(|b| *b == b'/') else { continue };
            let path = &v.path[at + 1..];
            came.insert((path.to_vec(), v.content));
            came.insert((without_number(path).to_vec(), v.content));
        }
        let mut all = true;
        let (mut added, mut room) = (0, self.limit.map(|l| l.saturating_sub(self.kept_bytes())));
        for v in &c.index.versions {
            if v.id.device != c.device || v.deleted || known.contains(&v.id) || replaced.contains(&v.id) || contains_id(&c.index.forgotten, &v.id) {
                continue;
            }
            let Some(path) = std::str::from_utf8(&v.path).ok().filter(|p| clean_path(p).is_ok_and(|q| q == **p)) else { continue };
            let Some(refs) = c.manifests.get(&v.content) else { continue };
            // the bundles it needs from the boxes; what never went up whole
            // is not to be had from any
            let mut bundles: BTreeMap<Hash, &BundleRec> = BTreeMap::new();
            let had = refs.iter().filter(|r| !self.has_chunk(&r.id)).all(|r| {
                let b = c.chunks.get(&r.id).and_then(|l| c.bundles.get(&l.bundle));
                let b = b.filter(|b| b.state == BundleState::Stored && !self.cat.gone.contains_key(&b.id) && !self.cat.condemned.contains_key(&b.id));
                let Some(b) = b else { return false };
                bundles.insert(b.id, b);
                true
            });
            // the same file is here already, at its place or from before
            let to = format!("{folder}/{path}");
            let here = self.heads_of(path).iter().any(|h| h.content == v.content && h.size == v.size);
            if !had || here || came.contains(&(v.path.clone(), v.content)) {
                continue;
            }
            bundles.retain(|id, _| !self.cat.bundles.contains_key(id));
            let takes = bundles.values().fold(0u64, |t, b| t.saturating_add(b.len));
            if added >= MOST_LEFT {
                return false;
            }
            // one that does not fit keeps no smaller one out
            if room.is_some_and(|r| takes > r) {
                all = false;
                continue;
            }
            (added, room) = (added + 1, room.map(|r| r - takes));
            for (id, b) in bundles {
                self.cat.bundles.insert(id, b.clone());
            }
            for r in refs.iter() {
                if let Some(l) = c.chunks.get(&r.id).filter(|_| !self.has_chunk(&r.id)) {
                    self.cat.chunks.insert(r.id, *l);
                }
            }
            if !self.cat.manifests.contains_key(&v.content) {
                self.cat.manifests.insert(v.content, refs.clone());
            }
            let to = (1u32..).map(|n| if n == 1 { to.clone() } else { format!("{to} ({n})") }).find(|p| self.versions_of(p).is_empty()).unwrap_or(to);
            let version = Version { id: self.cat.next_id(), path: to.into_bytes(), parent: None, ..v.clone() };
            self.insert_version(version);
        }
        all
    }

    // looked at again only after another hour
    pub(super) fn left_later(&mut self, device: u64, place: u64) {
        let now = self.now();
        self.left_seen.insert((device, place), now);
    }
}

// `From phone, removed Dec 23`: the day it was found
fn folder_of(device: &str, now: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let device: String = device.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { ' ' } else { c }).take(40).collect();
    let device = if device.trim().is_empty() { "a device" } else { device.trim() };
    // the day and month of a count of days (years from March on)
    let days = now / 86_400 + 719_468;
    let doe = days % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    format!("From {device}, removed {} {}", MONTHS[(mp as usize + 2) % 12], doy - (153 * mp + 2) / 5 + 1)
}

// `list (2)` as `list`
fn without_number(path: &[u8]) -> &[u8] {
    let number = |p: &[u8]| {
        let at = p.windows(2).rposition(|w| w == b" (")?;
        let n = p[at + 2..].strip_suffix(b")")?;
        (!n.is_empty() && n.iter().all(u8::is_ascii_digit)).then_some(at)
    };
    number(path).map_or(path, |at| &path[..at])
}

fn index_name(device: u64) -> String {
    format!("index/{device:016x}")
}

#[cfg(test)]
mod tests {
    use super::{folder_of, without_number};

    #[test]
    fn a_number_at_the_end_is_not_the_name() {
        for (path, name) in [("a/list (2)", "a/list"), ("a (x)", "a (x)"), ("a ()", "a ()"), ("a (2) b", "a (2) b"), ("a", "a")] {
            assert_eq!(without_number(path.as_bytes()), name.as_bytes());
        }
    }

    #[test]
    fn the_folder_is_named_after_the_device_and_the_day() {
        assert_eq!(folder_of("phone", 1_798_000_000), "From phone, removed Dec 23");
        assert_eq!(folder_of("a/b\n", 951_782_400), "From a b, removed Feb 29");
        assert_eq!(folder_of(" ", 951_868_800), "From a device, removed Mar 1");
    }
}
