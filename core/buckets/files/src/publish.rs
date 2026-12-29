//! Making a bucket public: the list a box serves from (commonty_buckets::public),
//! made from the bucket's space. Each chunk carries an opener that reads it and
//! nothing else, so the box holds no key of the space.

use crate::boxserve::SiteConfig;
use crate::serving::{host_ok, upload};
use crate::{View, OWN};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_keys::content::{BoxStore, Content, Opener};
use commonty_accounts_limited::ordered;
use commonty_buckets::public::{Chunk, Chunks, File, List, Order, Signed, FRESH};
use commonty_buckets::store::Bucket;
use sha2::{Digest, Sha256};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A file's chunks, each with what opens it alone, and the file's size.
/// `known` gives a chunk's hash by [`Opener::chunk`]: it is then not read
/// again, also when the space's reader key has moved since.
pub fn chunks(content: &Content<'_>, name: &str, known: &HashMap<String, &str>) -> Result<(Vec<Chunk>, u64), String> {
    let file = content.range_file(name)?;
    let mut chunks = Vec::new();
    let mut at = 0u64;
    for opener in file.openers() {
        let key = serde_json::to_string(&opener).map_err(|e| e.to_string())?;
        let len = opener.size() as u64;
        let hash = match known.get(&opener.chunk()) {
            Some(hash) => hash.to_string(),
            None => hex::encode(Sha256::digest(file.read_range(at, len)?)),
        };
        at += len;
        chunks.push(Chunk { hash, len, key });
    }
    if at != file.size() {
        return Err("a file's chunks do not add up to its size".into());
    }
    Ok((chunks, at))
}

/// The hashes in chunks made before, for [`chunks`].
pub fn hashes<'a>(made: impl Iterator<Item = &'a Chunk>) -> HashMap<String, &'a str> {
    made.filter_map(|c| Some((serde_json::from_str::<Opener>(&c.key).ok()?.chunk(), c.hash.as_str()))).collect()
}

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
    let known = hashes(last.iter().flat_map(|l| l.files.values()).flat_map(|f| &f.chunks));
    let mut files = std::collections::BTreeMap::new();
    for name in view.files.keys().filter(|n| !n.starts_with(OWN)) {
        let Some(kept) = view.kept(name) else { continue };
        let (chunks, at) = chunks(content, name, &known)?;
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

/// What a member's device keeps to publish one bucket: where it is served, the
/// key that signs its lists and its id at the users Worker. Kept sealed.
#[derive(Clone, Serialize, Deserialize)]
pub struct Publication {
    pub host: String,
    seed: Zeroizing<[u8; 32]>,
    pub id: [u8; 32],
    pub listing: bool,
    /// Whether the last thing ordered was public.
    pub public: bool,
}

impl Publication {
    /// `seed` and `id` are 32 random bytes each. None for a name that is not
    /// a host's.
    pub fn new(host: &str, listing: bool, seed: [u8; 32], id: [u8; 32]) -> Option<Publication> {
        host_ok(host).then(|| Publication { host: host.into(), seed: Zeroizing::new(seed), id, listing, public: false })
    }

    /// Moves it to another site. False for a name that is not a host's.
    pub fn serve_at(&mut self, host: &str) -> bool {
        let ok = host_ok(host);
        if ok {
            self.host = host.into();
        }
        ok
    }

    pub fn member(&self) -> SigningKey {
        SigningKey::from_bytes(&self.seed)
    }

    /// What the box's settings need for this site: nothing secret.
    pub fn site(&self, account: &[u8; 32]) -> SiteConfig {
        SiteConfig {
            host: self.host.clone(),
            member: hex::encode(self.member().verifying_key().to_bytes()),
            account: hex::encode(account),
            id: hex::encode(self.id),
            cap: 0,
        }
    }
}

/// Gives a site its new list: `put` sends one request (path and body) and says
/// the status. A box asks the Worker again within seconds, so a list it does
/// not yet take is sent again. A site that cannot be reached is said at once.
pub fn send(
    signed: &Signed,
    attempts: u32,
    wait: Duration,
    mut put: impl FnMut(&str, &[u8]) -> Result<u16, String>,
) -> Result<(), String> {
    let (path, body) = upload(signed);
    let mut said = String::from("not sent");
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(wait);
        }
        said = match put(&path, &body) {
            Ok(204) => return Ok(()),
            Ok(404) => "the site does not take it: is the box set up for it?".into(),
            Ok(429) => "the site is busy".into(),
            Ok(status) => return Err(format!("the site answered {status}")),
            Err(e) => return Err(e),
        };
    }
    Err(said)
}
