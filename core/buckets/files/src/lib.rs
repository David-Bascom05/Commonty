//! Buckets over Files (docs/design/buckets.md). A bucket is one shared space;
//! an object is a file in it. What S3 keeps about an object and Files does not
//! (ETag, content type, the key that wrote it) is in one file of the space,
//! committed in the same step as the object, so the entry's format does not
//! change.
//!
//! Every operation opens the space afresh, which syncs its keys and asks the
//! Worker for the newest head: a read sees the last write, and a write that
//! raced another fails at the head and is done again on the new one.

use commonty_accounts_keys::content::Content;
use commonty_buckets::md5::md5;
use commonty_buckets::store::{Bucket, Expect, Failed, Listed, Object, Store};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Names under this are the bucket's own.
pub const OWN: &str = ".bucket/";
const RECORD: &str = ".bucket/objects";
/// Commits tried before a write is given up.
const TRIES: usize = 4;

/// How a device or a box gets at its buckets' spaces.
pub trait Spaces: Send + Sync {
    /// Every bucket served.
    fn buckets(&self) -> Vec<Bucket>;
    /// Opens the bucket's space afresh and hands it to `f`. `writing`: `f`
    /// commits.
    fn open(&self, bucket: &Bucket, writing: bool, f: &mut dyn FnMut(&mut Content<'_>)) -> Result<(), Failed>;
}

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    /// The file this is about: another size or time, and Files changed it.
    size: u64,
    time: u64,
    etag: String,
    headers: BTreeMap<String, String>,
    writer: String,
}

type Record = BTreeMap<String, Kept>;

/// A file the record says nothing of, because Files wrote it. Its ETag has a
/// `-`, which clients read as "not the MD5 of the bytes".
fn unrecorded(name: &str, size: u64, time: u64) -> Kept {
    let etag = hex::encode(md5(format!("{name}\0{size}\0{time}").as_bytes())) + "-1";
    Kept { size, time, etag, headers: BTreeMap::new(), writer: String::new() }
}

/// The space's files and what the record says of each.
struct View {
    record: Record,
    files: BTreeMap<String, (u64, u64)>,
}

impl View {
    fn read(content: &Content<'_>) -> Result<View, Failed> {
        let files: BTreeMap<String, (u64, u64)> =
            content.entries().into_iter().map(|e| (e.name, (e.size, e.time))).collect();
        // a record that cannot be read is not written over
        let record = if files.contains_key(RECORD) {
            let bytes = content.get(RECORD).map_err(|_| Failed::Unavailable)?;
            serde_json::from_slice(&bytes).map_err(|_| Failed::Unavailable)?
        } else {
            Record::new()
        };
        Ok(View { record, files })
    }

    fn kept(&self, name: &str) -> Option<Kept> {
        if name.starts_with(OWN) {
            return None;
        }
        let &(size, time) = self.files.get(name)?;
        Some(match self.record.get(name) {
            Some(k) if (k.size, k.time) == (size, time) => k.clone(),
            _ => unrecorded(name, size, time),
        })
    }

    /// Writes the record, without what is gone, and commits.
    fn commit(mut self, content: &mut Content<'_>, time: u64) -> Result<(), Failed> {
        let files: BTreeMap<String, u64> = content.entries().into_iter().map(|e| (e.name, e.size)).collect();
        self.record.retain(|name, _| files.contains_key(name));
        let bytes = serde_json::to_vec(&self.record).map_err(|_| Failed::Unavailable)?;
        content.put(RECORD, &bytes, time).map_err(|_| Failed::Unavailable)?;
        content.commit().map(|_| ()).map_err(|_| Failed::Unavailable)
    }
}

/// What a file of Files can be named.
fn name_ok(name: &str) -> bool {
    !name.starts_with(OWN)
        && name.len() <= 4096
        && !name.contains(['\\', '\0'])
        && name.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

pub struct Files<S>(pub S);

pub mod boxserve;
pub mod publish;
pub mod serving;

impl<S: Spaces> Files<S> {
    fn with<T>(&self, bucket: &Bucket, writing: bool, f: impl FnOnce(&mut Content<'_>) -> Result<T, Failed>) -> Result<T, Failed> {
        let mut f = Some(f);
        let mut answer = Err(Failed::Unavailable);
        self.0.open(bucket, writing, &mut |content| {
            if let Some(f) = f.take() {
                answer = f(content);
            }
        })?;
        answer
    }
}

impl<S: Spaces> Store for Files<S> {
    fn get(&self, bucket: &Bucket, name: &str) -> Result<Option<Object>, Failed> {
        self.with(bucket, false, |content| {
            let Some(kept) = View::read(content)?.kept(name) else { return Ok(None) };
            let data = content.get(name).map_err(|_| Failed::Unavailable)?;
            Ok(Some(Object {
                data: Arc::new(data),
                etag: kept.etag,
                modified: kept.time,
                headers: kept.headers,
                writer: kept.writer,
            }))
        })
    }

    fn put(&self, bucket: &Bucket, name: &str, object: Object, expect: &Expect) -> Result<bool, Failed> {
        if !name_ok(name) {
            return Err(Failed::Name);
        }
        for again in 0..TRIES {
            let done = self.with(bucket, true, |content| {
                let mut view = View::read(content)?;
                let there = view.kept(name);
                // an earlier try landed and its answer was lost
                let ours = |k: &Kept| k.etag == object.etag && k.writer == object.writer && k.time == object.modified;
                if again > 0 && there.as_ref().is_some_and(ours) {
                    return Ok(true);
                }
                let holds = match (expect, &there) {
                    (Expect::Any, _) | (Expect::Absent, None) => true,
                    (Expect::Etag(e), Some(k)) => *e == k.etag,
                    _ => false,
                };
                if !holds {
                    return Ok(false);
                }
                content.put(name, &object.data, object.modified).map_err(|_| Failed::Unavailable)?;
                let kept = Kept {
                    size: object.data.len() as u64,
                    time: object.modified,
                    etag: object.etag.clone(),
                    headers: object.headers.clone(),
                    writer: object.writer.clone(),
                };
                view.record.insert(name.to_string(), kept);
                view.commit(content, object.modified)?;
                Ok(true)
            });
            match done {
                Err(Failed::Unavailable) => continue,
                done => return done,
            }
        }
        Err(Failed::Unavailable)
    }

    fn delete(&self, bucket: &Bucket, name: &str) -> Result<(), Failed> {
        for _ in 0..TRIES {
            let done = self.with(bucket, true, |content| {
                let view = View::read(content)?;
                let Some(kept) = view.kept(name) else { return Ok(()) };
                content.remove(name).map_err(|_| Failed::Unavailable)?;
                view.commit(content, kept.time)
            });
            match done {
                Err(Failed::Unavailable) => continue,
                done => return done,
            }
        }
        Err(Failed::Unavailable)
    }

    fn list(&self, bucket: &Bucket, prefix: &str, after: &str, most: usize) -> Result<Vec<(String, Listed)>, Failed> {
        self.with(bucket, false, |content| {
            let view = View::read(content)?;
            let from = if after < prefix { prefix } else { after };
            Ok(view
                .files
                .range(from.to_string()..)
                .take_while(|(n, _)| n.starts_with(prefix))
                .filter(|(n, _)| n.as_str() > after)
                .filter_map(|(n, _)| view.kept(n).map(|k| (n.clone(), Listed { size: k.size, etag: k.etag, modified: k.time })))
                .take(most)
                .collect())
        })
    }

    fn stored_by(&self, key: &str) -> Result<u64, Failed> {
        let mut total = 0u64;
        for bucket in self.0.buckets() {
            total += self.with(&bucket, false, |content| {
                let view = View::read(content)?;
                let mine = view.files.keys().filter_map(|n| view.kept(n)).filter(|k| k.writer == key);
                Ok(mine.map(|k| k.size).sum::<u64>())
            })?;
        }
        Ok(total)
    }
}
