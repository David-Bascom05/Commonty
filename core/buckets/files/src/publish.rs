//! Making a bucket public: the list a box serves from (commonty_buckets::public),
//! made from the bucket's space. Each chunk carries an opener that reads it and
//! nothing else, so the box holds no key of the space.

use crate::{View, OWN};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_keys::content::{BoxStore, Content, Opener};
use commonty_accounts_limited::ordered;
use commonty_buckets::public::{Chunk, Chunks, File, List, Order, Signed, FRESH};
use commonty_buckets::store::Bucket;
use sha2::{Digest, Sha256};
use ed25519_dalek::SigningKey;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

/// The boxes as one reader key reaches them: each asked with reads signed by
/// it (`commonty_storage_net`'s `RemoteStore`, on a fleet).
pub type AsReader = dyn Fn(&[u8; 32]) -> Vec<BoxStore> + Send + Sync;

/// Where a public bucket's chunks are read from.
pub struct FromBoxes(pub Box<AsReader>);

impl Chunks for FromBoxes {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>> {
        let opener: Opener = serde_json::from_str(&chunk.key).ok()?;
        opener.read(&(self.0)(opener.reader())).ok()
    }
}

/// Signs `list` as the next one and has the users Worker order it as public:
/// a box serves it once it holds it, and no older one. `id` is the bucket's
/// 32 random bytes at the Worker.
pub fn publish(
    users: &Users,
    account: &[u8; 32],
    by: &dyn Speaker,
    id: &[u8; 32],
    member: &SigningKey,
    mut list: List,
) -> Result<Signed, String> {
    let (now, _) = users.read_list(account, id)?;
    list.number = now.map_or(0, |o| o.number).checked_add(1).ok_or("the list's numbers are used up")?;
    let signed = list.sign(member);
    users.order_list(account, by, id, &ordered::Order { number: list.number, digest: signed.digest(), public: true })?;
    Ok(signed)
}

/// Private again: within [`commonty_buckets::public::FRESH`] seconds no box
/// serves it, whatever the box holds.
pub fn withdraw(users: &Users, account: &[u8; 32], by: &dyn Speaker, id: &[u8; 32]) -> Result<(), String> {
    let (Some(now), _) = users.read_list(account, id)? else { return Ok(()) };
    if !now.public {
        return Ok(());
    }
    let number = now.number.checked_add(1).ok_or("the list's numbers are used up")?;
    users.order_list(account, by, id, &ordered::Order { number, digest: now.digest, public: false })
}

/// How long a box goes by an answer before it asks again: less than the
/// server's limit on one's age.
const ASK_AGAIN: Duration = Duration::from_secs(FRESH / 2);

/// A box's asking of the Worker about one bucket, for [`Public::new`]. No
/// answer: the last one, which the server drops once it is old.
///
/// [`Public::new`]: commonty_buckets::public::Public::new
pub struct Asked {
    users: Arc<Users>,
    account: [u8; 32],
    id: [u8; 32],
    last: Mutex<Option<(Instant, Order)>>,
}

impl Asked {
    pub fn new(users: Arc<Users>, account: [u8; 32], id: [u8; 32]) -> Asked {
        Asked { users, account, id, last: Mutex::default() }
    }

    pub fn order(&self) -> Option<Order> {
        let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((when, order)) = *last {
            if when.elapsed() < ASK_AGAIN {
                return Some(order);
            }
        }
        if let Ok((Some(o), at)) = self.users.read_list(&self.account, &self.id) {
            let order = Order { public: o.public, number: o.number, digest: o.digest, at };
            *last = Some((Instant::now(), order));
        }
        last.map(|(_, order)| order)
    }
}
