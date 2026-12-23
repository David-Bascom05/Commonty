//! What this person's earlier storage on this device never sent, taken into
//! the one it has now (a device set up again): each file as it last was
//! there, on the version it was made from, so a change another device made
//! meanwhile stands beside it and nothing is written over.
use super::*;

/// What came of it
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TakenIn {
    /// files taken in, or deleted, as they were there
    pub taken: usize,
    /// files whose content could not be read there: the old storage is kept
    pub unread: Vec<String>,
}

// plain bytes of a file held at once
const AT_ONCE: u64 = 16 << 20;

impl Client {
    /// Takes in what `old` saved and nobody has. Only once this storage has
    /// been synced: what it lacks is what was never sent. Stopped anywhere and
    /// run again it takes nothing twice
    pub fn take_unsent(&mut self, old: &Client) -> Result<TakenIn, Error> {
        let me = old.cat.device;
        let mut out = TakenIn::default();
        let known: BTreeSet<VersionId> = self.cat.index.versions.iter().map(|v| v.id).collect();
        let paths: BTreeSet<Vec<u8>> = old.cat.index.versions.iter().filter(|v| v.id.device == me && !known.contains(&v.id)).map(|v| v.path.clone()).collect();
        for path in paths {
            let path = String::from_utf8_lossy(&path).into_owned();
            let versions = old.versions_of(&path);
            // the version it was made from, as far as this storage knows it
            let base = |v: &Version| {
                let mut at = v.parent;
                while let Some(id) = at.filter(|id| !known.contains(id)) {
                    at = versions.iter().find(|p| p.id == id).and_then(|p| p.parent);
                }
                at
            };
            let heads: Vec<Version> = old.heads_of(&path).into_iter().filter(|v| v.id.device == me && !known.contains(&v.id)).collect();
            for v in &heads {
                let live = self.heads_of(&path);
                // the same content is here already: from another device, or
                // from a try that was stopped
                if live.iter().any(|h| h.content == v.content && h.size == v.size) {
                    continue;
                }
                match self.take_one(old, &path, v, base(v)) {
                    Ok(()) => out.taken += 1,
                    Err(Taking::Unread(e)) => {
                        eprintln!("storage: {path} was not sent and does not read in the old storage: {e}");
                        out.unread.push(path.clone());
                    }
                    Err(Taking::Failed(e)) => return Err(e),
                }
            }
            // deleted there last, and unchanged since: deleted here too
            let gone = versions.iter().filter(|v| v.deleted && v.id.device == me && !known.contains(&v.id)).max_by_key(|v| v.id.seq);
            if let (true, Some(gone)) = (old.heads_of(&path).is_empty(), gone) {
                let live = self.heads_of(&path);
                if live.len() == 1 && Some(live[0].id) == base(gone) {
                    self.delete(&path)?;
                    out.taken += 1;
                }
            }
        }
        Ok(out)
    }

    fn take_one(&mut self, old: &Client, path: &str, v: &Version, base: Option<VersionId>) -> Result<(), Taking> {
        let refs = old.cat.manifests.get(&v.content).cloned().ok_or(Taking::Unread(Error::Corrupt("manifest")))?;
        let mut rest = &refs[..];
        while !rest.is_empty() {
            // some chunks at a time: a film is not held whole
            let mut held = 0;
            let n = rest.iter().take_while(|r| { held += r.len; held <= AT_ONCE }).count().max(1);
            let (now, later) = rest.split_at(n);
            rest = later;
            let (mut data, mut cuts, mut ids) = (Vec::new(), Vec::new(), Vec::new());
            for r in now {
                let plain = old.read_chunk(r).map_err(Taking::Unread)?;
                cuts.push((data.len(), plain.len()));
                ids.push(r.id);
                data.extend(plain);
            }
            let prepared = pipeline::prepare(&data, &cuts, &ids, &|id: &Hash| self.has_chunk(id)).map_err(Taking::Failed)?;
            self.append_chunks(prepared).map_err(Taking::Failed)?;
        }
        self.pending.push(Entry::Manifest(v.content, refs.clone()));
        self.cat.manifests.insert(v.content, refs);
        let id = self.cat.next_id();
        let new = Version { id, path: path.as_bytes().to_vec(), parent: base, content: v.content, size: v.size, time: v.time, deleted: false };
        self.pending.push(Entry::Version(new.clone()));
        self.pending.push(Entry::Seq(self.cat.seq));
        self.insert_version(new);
        self.commit_log().map_err(Taking::Failed)
    }
}

enum Taking {
    // the old storage does not give it
    Unread(Error),
    // this one does not take it: nothing more is tried
    Failed(Error),
}
