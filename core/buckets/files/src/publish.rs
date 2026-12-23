//! Making a bucket public: the list a box serves from (commonty_buckets::public),
//! made from the bucket's space. Each chunk carries an opener that reads it and
//! nothing else, so the box holds no key of the space.

use crate::{View, OWN};
use commonty_accounts_keys::content::{BoxStore, Content, Opener};
use commonty_buckets::public::{Chunk, Chunks, File, List};
use commonty_buckets::store::Bucket;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// The list of everything in the bucket. `content` is its space, open. `last`
/// is the list published before: a chunk it names is not read again for its
/// hash. The bucket's space holds the bucket alone, which openers require.
pub fn list(
    content: &Content<'_>,
    bucket: &Bucket,
    number: u64,
    listing: bool,
    immutable: bool,
    last: Option<&List>,
) -> Result<List, String> {
    let view = View::read(content).map_err(|_| "the bucket cannot be read")?;
    let known: HashMap<&str, &str> = last
        .iter()
        .flat_map(|l| l.files.values())
        .flat_map(|f| &f.chunks)
        .map(|c| (c.key.as_str(), c.hash.as_str()))
        .collect();
    let mut files = std::collections::BTreeMap::new();
    for name in view.files.keys().filter(|n| !n.starts_with(OWN)) {
        let Some(kept) = view.kept(name) else { continue };
        let file = content.range_file(name)?;
        let mut chunks = Vec::new();
        let mut at = 0u64;
        for opener in file.openers() {
            let key = serde_json::to_string(&opener).map_err(|e| e.to_string())?;
            let len = opener.size() as u64;
            let hash = match known.get(key.as_str()) {
                Some(hash) => hash.to_string(),
                None => hex::encode(Sha256::digest(file.read_range(at, len)?)),
            };
            at += len;
            chunks.push(Chunk { hash, len, key });
        }
        if at != file.size() {
            return Err("a file's chunks do not add up to its size".into());
        }
        let kind = kept.headers.get("content-type").cloned().unwrap_or_else(|| "application/octet-stream".into());
        files.insert(name.clone(), File { size: at, etag: kept.etag, modified: kept.time, kind, chunks });
    }
    Ok(List { bucket: hex::encode(bucket), number, listing, immutable, files })
}

/// The boxes a public bucket's chunks are read from.
pub struct FromBoxes(pub Vec<BoxStore>);

impl Chunks for FromBoxes {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        let opener: Opener = serde_json::from_str(&chunk.key).ok()?;
        opener.read(&self.0).ok()
    }
}
