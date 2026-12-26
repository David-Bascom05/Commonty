// The front of a large repository (docs/design/git.md, Pages). A pack made
// before packs had their order (`Git::pack`) has a repository's folders and
// small files behind its large ones, so a new device sees them only with the
// whole copy. A device that has the whole copy writes them once more, as one
// small pack: a new device fetches small packs first. It is a pack like any
// other, so whatever reads the repository reads it as before; nothing that is
// there is changed or removed, and a repository gets it once
use crate::app::Local;
use crate::early::{MOST as AHEAD, SMALL};
use crate::gitcli::Git;
use crate::record::hex;
use crate::repo;
use crate::storage::Storage;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

/// At most this much, and a twentieth of the repository
const MOST: u64 = 10_000_000;
/// A file larger than this is no part of the front
const FILE: u64 = 256 << 10;

/// The pack to add: its name and bytes
pub struct Front {
    id: String,
    bytes: Vec<u8>,
}

impl Front {
    pub fn id(&self) -> &str {
        &self.id
    }
}

fn most(whole: u64) -> u64 {
    // one that is not small is fetched with the large ones: of no use
    (whole / 20).min(MOST).min(SMALL)
}

impl Local {
    /// The front `repo` is still to get, read beside whatever has the client;
    /// none when it has one or needs none, or this device has no whole copy.
    /// Private repositories only: a public one is written in the clear, which
    /// is for what a person asks alone (repo.rs, Fresh)
    pub fn front(&self, c: &mut dyn Storage, repo: &str) -> Result<Option<Front>, String> {
        let Some(large) = self.may_front(c, repo)? else { return Ok(None) };
        let (kept, mut a) = (self.kept(repo), repo::area(c, repo, false));
        let looked = large.join("\n").into_bytes();
        if commonty_storage::kept::read(&kept.join("front")).map_err(|e| e.to_string())?.as_ref() == Some(&looked) {
            return Ok(None);
        }
        let whole = a.pack_sizes().values().map(|(n, _)| n).sum();
        drop(a);
        let Some(branch) = self.shown_branch(repo) else { return Ok(None) };
        let Ok(tip) = Git::at(&self.bare(repo)).rev_parse(&format!("refs/heads/{branch}")) else { return Ok(None) }; // nothing pushed there
        let made = made(&self.bare(repo), &tip, most(whole))?;
        if made.is_none() {
            self.fronted(repo, &looked)?;
        }
        Ok(made)
    }

    /// Writes it, unless the repository changed meanwhile in a way that
    /// matters: the client is held for this alone
    pub fn keep_front(&self, c: &mut dyn Storage, repo: &str, front: &Front) -> Result<bool, String> {
        let Some(large) = self.may_front(c, repo)? else { return Ok(false) };
        let mut a = repo::area(c, repo, false);
        a.put_all(Some((&front.id, &front.bytes)), &[])?;
        a.done()?;
        drop(a);
        self.fronted(repo, large.join("\n").as_bytes())?;
        Ok(true)
    }

    // The large packs of a repository this device may add to and has every
    // pack of
    fn may_front(&self, c: &mut dyn Storage, repo: &str) -> Result<Option<Vec<String>>, String> {
        let (meta, public) = repo::locate(c, repo);
        if public || meta.is_none() || !c.signers().devices.contains(&c.device_key().public()) || self.cold(repo) {
            return Ok(None);
        }
        let had = commonty_storage::kept::read(&self.kept(repo).join("packs")).map_err(|e| e.to_string())?.unwrap_or_default();
        let had: BTreeSet<&str> = std::str::from_utf8(&had).map_err(|e| e.to_string())?.lines().collect();
        let mut a = repo::area(c, repo, false);
        let sizes = a.pack_sizes();
        let packs = a.packs();
        if packs.iter().any(|p| !had.contains(p.as_str())) {
            return Ok(None);
        }
        let large: BTreeSet<String> = packs.into_iter().filter(|p| sizes.get(p).is_some_and(|(n, _)| *n > AHEAD as u64)).collect();
        Ok((!large.is_empty()).then(|| large.into_iter().collect()))
    }

    // looked at with these large packs: not again until there is another
    fn fronted(&self, repo: &str, large: &[u8]) -> Result<(), String> {
        commonty_storage::boxes::atomic_write(&self.kept(repo), "front", large, None).map_err(|e| e.to_string())
    }
}

// What a repository's page, folders and code are drawn from, of `tip`, as a
// pack of at most `most` bytes; none when a small pack has it already or it
// stands at the start of a large one
fn made(bare: &Path, tip: &str, most: u64) -> Result<Option<Front>, String> {
    let git = Git::at(bare);
    let (mut small, mut large): (Vec<HashSet<String>>, HashMap<String, u64>) = (vec![], HashMap::new());
    for e in std::fs::read_dir(bare.join("objects/pack")).map_err(|e| e.to_string())? {
        let at = e.map_err(|e| e.to_string())?.path();
        if at.extension().is_none_or(|x| x != "idx") {
            continue;
        }
        let size = std::fs::metadata(at.with_extension("pack")).map_err(|e| e.to_string())?.len();
        let listed = String::from_utf8(git.fed(&["show-index"], std::fs::read(&at).map_err(|e| e.to_string())?)?).map_err(|e| e.to_string())?;
        // <where> <id> (<checksum>)
        let of = listed.lines().filter_map(|l| { let mut f = l.split(' '); Some((f.next()?.parse::<u64>().ok()?, f.next()?.to_string())) });
        if size <= SMALL {
            small.push(of.map(|(_, id)| id).collect());
        } else {
            for (n, id) in of {
                large.entry(id).and_modify(|o| *o = n.min(*o)).or_insert(n);
            }
        }
    }
    // one with nothing of its own is a front: a push sends only what is new
    if small.iter().any(|s| !s.is_empty() && s.iter().all(|id| large.contains_key(id))) {
        return Ok(None);
    }
    let mut first = vec![];
    let mut files = vec![];
    first.extend(git.lines(&["rev-list", tip])?);
    first.push(git.rev_parse(&format!("{tip}^{{tree}}"))?);
    for e in git.fed(&["ls-tree", "-r", "-t", "-l", "-z", tip], vec![])?.split(|b| *b == 0) {
        // <mode> <kind> <id> <size>\t<path>
        let e = String::from_utf8_lossy(e);
        let Some((f, path)) = e.split_once('\t') else { continue };
        let f: Vec<&str> = f.split_whitespace().collect();
        match f[..] {
            [_, "tree", id, _] => first.push(id.to_string()),
            [_, "blob", id, size] => {
                let size = size.parse::<u64>().map_err(|e| e.to_string())?;
                let readme = !path.contains('/') && path.get(..6).is_some_and(|n| n.eq_ignore_ascii_case("readme"));
                if size <= FILE { files.push((if readme { 0 } else { size + 1 }, id.to_string())) }
            }
            _ => {}
        }
    }
    files.sort();
    let mut seen = HashSet::new();
    let ids: Vec<String> = first.iter().cloned().chain(files.into_iter().map(|(_, id)| id))
        .filter(|id| seen.insert(id.clone()) && !small.iter().any(|s| s.contains(id))).collect();
    let first: HashSet<&String> = first.iter().collect();
    // read early in a large pack: nothing waits for the rest of it
    if ids.iter().all(|id| large.get(id).is_some_and(|at| *at <= AHEAD as u64)) {
        return Ok(None);
    }
    // as many files as there is room for, by what they take here; what is a
    // change of another takes more in a pack of its own, so it is measured
    let asked: String = ids.iter().map(|id| format!("{id}\n")).collect();
    let sizes = String::from_utf8(git.fed(&["cat-file", "--batch-check=%(objectsize:disk)"], asked.into_bytes())?).map_err(|e| e.to_string())?;
    let sizes = sizes.lines().map(|l| l.parse::<u64>().map_err(|_| format!("git cat-file said {l}"))).collect::<Result<Vec<_>, _>>()?;
    if sizes.len() != ids.len() {
        return Err("git cat-file said too little".into());
    }
    for room in [most, most / 2, most / 4, 0] {
        let mut left = room;
        let mut take = String::new();
        for (id, n) in ids.iter().zip(&sizes) {
            if !first.contains(id) {
                if *n > left { break }
                left -= n;
            }
            take.push_str(id);
            take.push('\n');
        }
        let bytes = git.fed(&["pack-objects", "--stdout", "-q", "--delta-base-offset"], take.into_bytes())?;
        if bytes.len() as u64 <= most {
            return Ok(Some(Front { id: hex(blake3::hash(&bytes).as_bytes()), bytes }));
        }
    }
    // its commits and folders alone are too much
    Ok(None)
}

#[cfg(test)]
mod tests {
    #[test]
    fn at_most_a_twentieth_and_small() {
        assert_eq!(super::most(40_000_000), 2_000_000);
        assert!(super::most(u64::MAX) <= super::MOST && super::most(u64::MAX) <= super::SMALL);
    }
}
