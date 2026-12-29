//! Which public records of a device that left count, for those who have no key
//! (docs/design/storage.md, What a device that left had signed): the same line
//! beside the records it is of, in the clear. A box reads it, serves it, and
//! another person's app checks it against the account itself. It says only
//! hashes of files that are there in the clear already.
use crate::area::Public;
use crate::record::{hex, id_of, unhex32};
use crate::repo::Loaded;
use crate::storage::Storage;
use commonty_git_core::tips::Id;
use commonty_storage::account::Account;
use commonty_storage::boxes::PieceStore;
use commonty_storage::client::Client;
use commonty_storage::keys::Signers;
use commonty_storage::left::{Line, Stays, MOST};
use std::collections::{BTreeMap, BTreeSet};

/// The folder, beside "meta", "tips" and the like
pub const DIR: &str = "left";
// a place has a few; more are none this app made
const MOST_LINES: usize = 1000;
// what an answer of lines may take
const MOST_ANSWER: u64 = 16 << 20;

/// The lines beside the records under `base` ("git/pub/<repo>/") that a device
/// listed in `now` signed, as stored, by their hashes
pub fn lines(s: &dyn PieceStore, base: &str, now: &Signers) -> BTreeMap<String, Vec<u8>> {
    let dir = format!("{base}{DIR}/");
    let mut names = s.list(&dir).unwrap_or_default();
    names.sort();
    let (mut out, mut size) = (BTreeMap::new(), 0);
    for n in names.into_iter().take(MOST_LINES) {
        let Some((id, h)) = n.strip_prefix(&dir).and_then(|h| Some((unhex32(h)?, h.to_string()))) else { continue };
        let Some(b) = s.get(&n).ok().filter(|b| id_of(b) == id && b.len() <= 32 * MOST + 204) else { continue };
        if Line::decode(&b).is_some_and(|l| now.accepts(&l.signer) && l.holds(&now.owner)) {
            size += 2 * b.len() as u64 + 4;
            if size > MOST_ANSWER {
                break;
            }
            out.insert(h, b);
        }
    }
    out
}

/// `now`, with what these lines say of the devices that left
pub fn with<'a>(now: &Signers, lines: impl Iterator<Item = &'a Vec<u8>>) -> Signers {
    let lines: Vec<Line> = lines.filter_map(|b| Line::decode(b)).filter(|l| l.holds(&now.owner)).collect();
    Signers { left: Stays::of(lines.iter(), now), ..now.clone() }
}

/// Who signs for the account as a reader got it from a site, with the lines
/// the site served beside it (hex)
pub fn read(account: &Account, served: &serde_json::Value) -> Signers {
    let lines: Vec<Vec<u8>> = served.as_array().into_iter().flatten().take(MOST_LINES).filter_map(|l| crate::stars::unhex(l.as_str()?)).collect();
    with(&account.signers(), lines.iter())
}

/// The lines a site serves of one who writes there; asked for only where the
/// site says it has some
pub fn fetch(site: &str, username: &str, repo: &str, who: &str) -> Result<serde_json::Value, String> {
    let url = format!("{site}/api/v1/repos/{username}/{repo}/left/{who}");
    crate::may_reach(&url)?;
    let mut r = ureq::get(&url).call().map_err(|e| e.to_string())?;
    let b = r.body_mut().with_config().limit(MOST_ANSWER + 1024).read_to_vec().map_err(|e| e.to_string())?;
    serde_json::from_slice(&b).map_err(|e| e.to_string())
}

/// Says in the clear what this account's own lines say already, for the
/// records of its public repositories and of what it wrote to other people's:
/// for each place on the boxes, the hashes that lie there. A box that lacks a
/// line gets it. Nothing where there is nothing to say; how many files were
/// written. Read on `c`, a copy; `put` has the boxes only
pub fn publish(c: &Client) -> Result<usize, String> {
    if c.left_lines() == 0 {
        return Ok(0);
    }
    let now = c.signers_and_left();
    let stores: Vec<_> = Storage::boxes(c).iter().filter(|b| !Storage::removed(c, b.place)).filter_map(|b| Storage::store(c, b.place).cloned()).collect();
    // by place, what every box together holds there
    let mut at: BTreeMap<String, BTreeSet<Id>> = BTreeMap::new();
    for s in &stores {
        for n in ["git/pub/", "git/talk/"].iter().flat_map(|d| s.list(d).unwrap_or_default()) {
            if let Some((_, _, id)) = crate::left_out::in_the_clear(&n) {
                let base = n.rsplitn(3, '/').nth(2).unwrap_or_default();
                at.entry(format!("{base}/")).or_default().insert(id);
            }
        }
    }
    let (key, link) = (c.device_key(), c.account().len() as u64);
    let mut written = 0;
    for (base, ids) in at {
        let of = |d: &[u8; 32]| -> BTreeSet<Id> { ids.iter().filter(|id| now.left.has(d, id)).copied().collect() };
        let stay: Vec<([u8; 32], BTreeSet<Id>)> = now.left.devices().map(|d| (*d, of(d))).filter(|(_, r)| !r.is_empty()).collect();
        if stay.is_empty() {
            continue;
        }
        let held: Vec<BTreeMap<String, Vec<u8>>> = stores.iter().map(|s| lines(s.as_ref(), &base, &now)).collect();
        let mut all: BTreeMap<String, Vec<u8>> = held.iter().flatten().map(|(n, b)| (n.clone(), b.clone())).collect();
        let said = with(&now, all.values()).left;
        for (device, records) in stay {
            let new: Vec<Id> = records.into_iter().filter(|r| !said.has(&device, r)).collect();
            for part in new.chunks(MOST) {
                let b = Line::sign(now.owner, device, link, &part.iter().copied().collect(), key.as_ref()).map_err(|e| e.to_string())?.encode();
                all.insert(hex(&id_of(&b)), b);
            }
        }
        if held.iter().all(|h| h.len() == all.len()) {
            continue;
        }
        // of one that went private only its records remain there
        if let Some(repo) = base.strip_prefix("git/pub/").map(|r| r.trim_end_matches('/')) {
            let l = Loaded::load(&mut Public::new(stores.clone(), repo), &now.owner, repo, &now);
            if !l.meta.is_some_and(|(_, m)| m.public) {
                continue;
            }
        }
        for (s, has) in stores.iter().zip(&held) {
            for (n, b) in all.iter().filter(|(n, _)| !has.contains_key(*n)) {
                // a box that does not take it now gets it another time
                written += usize::from(s.put(&format!("{base}{DIR}/{n}"), b).is_ok());
            }
        }
    }
    Ok(written)
}

/// The names of the lines there: a box looks again at what it passed over
/// once there is another
pub fn names(s: &dyn PieceStore, base: &str) -> Vec<String> {
    let mut n = s.list(&format!("{base}{DIR}/")).unwrap_or_default();
    n.sort();
    n
}
