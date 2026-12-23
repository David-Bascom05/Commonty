//! What a box keeps to serve public buckets: the sites it was given, and each
//! one's signed list in a directory. A list is served only while the users
//! Worker says it is the current one (`publish::Asked`), so a stale or planted
//! file serves nothing. The pieces are read as `publish::FromBoxes` reads them.

use crate::publish::Asked;
use commonty_accounts::Users;
use commonty_buckets::public::{Public, Signed};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A list larger than this is not read.
const MOST: u64 = 64 << 20;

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
fn host_ok(host: &str) -> bool {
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
    let new = dir.join(format!(".{host}.new"));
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
    if all.len() < 64 || all.len() as u64 > MOST {
        return None;
    }
    let bytes = all.split_off(64);
    Some(Signed { signature: all.try_into().ok()?, bytes })
}

pub struct Serving {
    pub public: Arc<Public>,
    lists: PathBuf,
    hosts: Vec<String>,
}

impl Serving {
    /// `admins` may take content down. A site whose name is not a host's is
    /// left out.
    pub fn new(users: Arc<Users>, admins: Vec<[u8; 32]>, sites: Vec<Site>, lists: PathBuf) -> Serving {
        let sites: Vec<Site> = sites.into_iter().filter(|s| host_ok(&s.host)).collect();
        let asked: BTreeMap<String, Asked> =
            sites.iter().map(|s| (s.host.clone(), Asked::new(users.clone(), s.account, s.id))).collect();
        let public = Public::new(admins, move |host| asked.get(host)?.order());
        for s in &sites {
            public.add(&s.host, s.member, s.cap);
        }
        Serving { public: Arc::new(public), lists, hosts: sites.into_iter().map(|s| s.host).collect() }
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
