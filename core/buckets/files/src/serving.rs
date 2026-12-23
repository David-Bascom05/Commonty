//! What a box keeps to serve public buckets: the sites it was given, and each
//! one's signed list in a directory. A list is served only while the users
//! Worker says it is the current one (`publish::Asked`), so a stale or planted
//! file serves nothing. The pieces are read as `publish::FromBoxes` reads them.
//!
//! A member's device sends a new list to the site itself (`upload`). No
//! credential goes with it: the box wants the list the Worker last ordered,
//! which only the member can have made.

use crate::publish::Asked;
use commonty_accounts::Users;
use commonty_buckets::public::{Public, Signed};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// A list larger than this is not read.
pub const MOST: u64 = 64 << 20;
/// Where a site takes a new list: this, then the list's SHA-256 in hex. No
/// bucket's file is served under `.commonty/`.
pub const UPLOAD: &str = "/.commonty/list/";

/// The path and body of the request that gives a site its new list.
pub fn upload(signed: &Signed) -> (String, Vec<u8>) {
    let mut body = signed.signature.to_vec();
    body.extend_from_slice(&signed.bytes);
    (format!("{UPLOAD}{}", hex::encode(signed.digest())), body)
}

fn open_body(mut all: Vec<u8>) -> Option<Signed> {
    if all.len() < 64 || all.len() as u64 > MOST {
        return None;
    }
    let bytes = all.split_off(64);
    Some(Signed { signature: all.try_into().ok()?, bytes })
}

/// One public bucket a box is to serve.
#[derive(Clone, Debug)]
pub struct Site {
    /// Its name on the sites domain.
    pub host: String,
    /// What the member signs its lists with.
    pub member: [u8; 32],
    /// The member's account and the bucket's id at the users Worker.
    pub account: [u8; 32],
    pub id: [u8; 32],
    /// Bytes a month, 0 for no cap.
    pub cap: u64,
}

/// A host name that is also a safe file name.
pub fn host_ok(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        && !host.starts_with('.')
        && !host.contains("..")
}

fn path(dir: &Path, host: &str) -> PathBuf {
    dir.join(format!("{host}.list"))
}

/// Puts `signed` where a box serving `host` from `dir` reads it: whole or not
/// at all.
pub fn put_list(dir: &Path, host: &str, signed: &Signed) -> io::Result<()> {
    if !host_ok(host) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a site's name"));
    }
    // two sent at once do not write into one file
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let new = dir.join(format!(".{host}.{}.{}.new", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let mut file = std::fs::File::create(&new)?;
    file.write_all(&signed.signature)?;
    file.write_all(&signed.bytes)?;
    file.sync_all()?;
    std::fs::rename(new, path(dir, host))?;
    std::fs::File::open(dir)?.sync_all()
}

fn get_list(dir: &Path, host: &str) -> Option<Signed> {
    let mut all = Vec::new();
    std::fs::File::open(path(dir, host)).ok()?.take(MOST + 1).read_to_end(&mut all).ok()?;
    open_body(all)
}

pub struct Serving {
    pub public: Arc<Public>,
    lists: PathBuf,
    hosts: Vec<String>,
    asked: Arc<BTreeMap<String, Asked>>,
}

impl Serving {
    /// `admins` may take content down. A site whose name is not a host's is
    /// left out.
    pub fn new(users: Arc<Users>, admins: Vec<[u8; 32]>, sites: Vec<Site>, lists: PathBuf) -> Serving {
        let sites: Vec<Site> = sites.into_iter().filter(|s| host_ok(&s.host)).collect();
        let asked: BTreeMap<String, Asked> =
            sites.iter().map(|s| (s.host.clone(), Asked::new(users.clone(), s.account, s.id))).collect();
        let asked = Arc::new(asked);
        let of = asked.clone();
        let public = Public::new(admins, move |host| of.get(host)?.order());
        for s in &sites {
            public.add(&s.host, s.member, s.cap);
        }
        Serving { public: Arc::new(public), lists, hosts: sites.into_iter().map(|s| s.host).collect(), asked }
    }

    /// Whether `host` waits for the list with this digest: asked before any
    /// of it is read.
    pub fn wants(&self, host: &str, digest: &[u8; 32]) -> bool {
        self.asked.get(host).and_then(Asked::order).is_some_and(|o| o.public && o.digest == *digest)
    }

    /// Keeps and serves a list a device sent: only the one `wants` names, and
    /// only if the site's member signed it. Anything else leaves the list that
    /// is there.
    pub fn receive(&self, host: &str, body: Vec<u8>) -> io::Result<bool> {
        let Some(signed) = open_body(body).filter(|s| self.wants(host, &s.digest())) else { return Ok(false) };
        if !self.public.take(host, &signed) {
            return Ok(false);
        }
        put_list(&self.lists, host, &signed)?;
        Ok(true)
    }

    /// Takes up the lists now in the directory: call at start and every few
    /// seconds. How many were taken.
    pub fn load(&self) -> usize {
        self.hosts
            .iter()
            .filter(|host| get_list(&self.lists, host).is_some_and(|l| self.public.take(host, &l)))
            .count()
    }
}
