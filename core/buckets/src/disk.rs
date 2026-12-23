//! A bucket a box keeps itself, as plain files on its own disk: one copy,
//! nothing of it in Commonty's storage, for what can be made again, as a
//! build cache (docs/design/build-cache.md). An object appears whole or not
//! at all: its bytes are written and synced under a new name, then the small
//! file that names them is renamed into place.

use crate::store::{Bucket, Expect, Failed, Listed, Object, Store};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Serialize, Deserialize)]
struct Meta {
    bucket: Bucket,
    name: String,
    /// The file that holds the bytes.
    data: String,
    size: u64,
    etag: String,
    modified: u64,
    headers: BTreeMap<String, String>,
    writer: String,
}

#[derive(Default)]
struct Index {
    objects: BTreeMap<(Bucket, String), Meta>,
    by: HashMap<String, u64>,
}

pub struct Disk {
    dir: PathBuf,
    index: Mutex<Index>,
}

fn random_name() -> Result<String, Failed> {
    let mut random = [0; 16];
    getrandom::getrandom(&mut random).map_err(|_| Failed::Unavailable)?;
    Ok(hex::encode(random))
}

/// Writes `bytes` to `to`, whole or not at all.
pub fn write_whole(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let partial = to.with_extension("partial");
    let mut file = fs::File::create(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&partial, to)?;
    if let Some(dir) = to.parent() {
        fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

impl Disk {
    /// Reads what is there, and removes what an interrupted write left.
    pub fn open(dir: &Path) -> std::io::Result<Disk> {
        let (names, data) = (dir.join("names"), dir.join("data"));
        fs::create_dir_all(&names)?;
        fs::create_dir_all(&data)?;
        let mut index = Index::default();
        for entry in fs::read_dir(&names)? {
            let path = entry?.path();
            // only whole files have this ending
            if path.extension().is_none_or(|e| e != "json") {
                fs::remove_file(path)?;
                continue;
            }
            let meta: Meta = serde_json::from_slice(&fs::read(&path)?)?;
            if fs::metadata(data.join(&meta.data)).is_ok_and(|m| m.len() == meta.size) {
                *index.by.entry(meta.writer.clone()).or_default() += meta.size;
                index.objects.insert((meta.bucket, meta.name.clone()), meta);
            } else {
                fs::remove_file(path)?;
            }
        }
        let used: HashSet<&str> = index.objects.values().map(|m| m.data.as_str()).collect();
        for entry in fs::read_dir(&data)? {
            let entry = entry?;
            if !entry.file_name().to_str().is_some_and(|n| used.contains(n)) {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(Disk { dir: dir.into(), index: Mutex::new(index) })
    }

    fn index(&self) -> MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn names(&self, bucket: &Bucket, name: &str) -> PathBuf {
        let mut hash = Sha256::new();
        hash.update(bucket);
        hash.update(name.as_bytes());
        self.dir.join("names").join(format!("{}.json", hex::encode(hash.finalize())))
    }

    /// The file of an object's bytes and their number, to send without
    /// holding them: what is opened stays readable if the object goes.
    pub fn file(&self, bucket: &Bucket, name: &str) -> Option<(fs::File, u64)> {
        let index = self.index();
        let meta = index.objects.get(&(*bucket, name.into()))?;
        Some((fs::File::open(self.dir.join("data").join(&meta.data)).ok()?, meta.size))
    }

    fn drop_data(&self, index: &mut Index, old: &Meta) {
        if let Some(n) = index.by.get_mut(&old.writer) {
            *n = n.saturating_sub(old.size);
        }
        // left behind if this fails, and removed at the next start
        let _ = fs::remove_file(self.dir.join("data").join(&old.data));
    }
}

impl Store for Disk {
    fn get(&self, bucket: &Bucket, name: &str) -> Result<Option<Object>, Failed> {
        let (meta, bytes) = {
            let index = self.index();
            let Some(meta) = index.objects.get(&(*bucket, name.into())) else { return Ok(None) };
            let bytes = fs::read(self.dir.join("data").join(&meta.data)).map_err(|_| Failed::Unavailable)?;
            (meta.clone(), bytes)
        };
        Ok(Some(Object { data: Arc::new(bytes), etag: meta.etag, modified: meta.modified, headers: meta.headers, writer: meta.writer }))
    }

    fn put(&self, bucket: &Bucket, name: &str, object: Object, expect: &Expect) -> Result<bool, Failed> {
        let meta = Meta {
            bucket: *bucket,
            name: name.into(),
            data: random_name()?,
            size: object.data.len() as u64,
            etag: object.etag,
            modified: object.modified,
            headers: object.headers,
            writer: object.writer,
        };
        let data = self.dir.join("data").join(&meta.data);
        // the bytes first, without holding up anyone
        write_whole(&data, &object.data).map_err(|_| Failed::Unavailable)?;
        let mut index = self.index();
        let at = (*bucket, name.to_string());
        let holds = match (expect, index.objects.get(&at)) {
            (Expect::Any, _) | (Expect::Absent, None) => true,
            (Expect::Etag(e), Some(o)) => *e == o.etag,
            _ => false,
        };
        let named = holds
            && serde_json::to_vec(&meta).ok().is_some_and(|m| write_whole(&self.names(bucket, name), &m).is_ok());
        if !named {
            let _ = fs::remove_file(data);
            return if holds { Err(Failed::Unavailable) } else { Ok(false) };
        }
        *index.by.entry(meta.writer.clone()).or_default() += meta.size;
        if let Some(old) = index.objects.insert(at, meta) {
            self.drop_data(&mut index, &old);
        }
        Ok(true)
    }

    fn delete(&self, bucket: &Bucket, name: &str) -> Result<(), Failed> {
        let mut index = self.index();
        let at = (*bucket, name.to_string());
        if index.objects.contains_key(&at) {
            fs::remove_file(self.names(bucket, name)).map_err(|_| Failed::Unavailable)?;
            if let Some(old) = index.objects.remove(&at) {
                self.drop_data(&mut index, &old);
            }
        }
        Ok(())
    }

    fn list(&self, bucket: &Bucket, prefix: &str, after: &str, most: usize) -> Result<Vec<(String, Listed)>, Failed> {
        let index = self.index();
        let from = if after < prefix { prefix } else { after };
        Ok(index.objects
            .range((*bucket, from.to_string())..)
            .take_while(|((b, n), _)| b == bucket && n.starts_with(prefix))
            .filter(|((_, n), _)| n.as_str() > after)
            .take(most)
            .map(|((_, n), m)| (n.clone(), Listed { size: m.size, etag: m.etag.clone(), modified: m.modified }))
            .collect())
    }

    fn stored_by(&self, key: &str) -> Result<u64, Failed> {
        Ok(self.index().by.get(key).copied().unwrap_or(0))
    }
}
