// A public job's source (docs/design/ci.md, Carrying a public job): the box
// bundles the repository at the job's commit itself, from the records and
// packs in the owner's space in its own store, and only when the commit is
// reachable from a tip one of the space's signing devices signed. The guest
// checks the commit out by its hash, which is the source's integrity.

use commonty_git::area::{Area, Public};
use commonty_git::gitcli::Git;
use commonty_git::record::Key;
use commonty_git::repo::Loaded;
use commonty_git_core::name::repo_ok;
use commonty_storage::account::{Account, ACCOUNT};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage_net::service::signers_in;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

fn commit_ok(c: &str) -> bool {
    c.len() == 40 && c.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The bundle of `repo` in `owner`'s space of the store at `data`, holding
/// `commit` (a ref of its own), written to `out`; `work` is an empty folder
/// for the bare repository it is made in
pub fn bundle(data: &Path, owner: &Key, repo: &str, commit: &str, work: &Path, out: &Path) -> Result<(), String> {
    if !repo_ok(repo.as_bytes()) || !commit_ok(commit) {
        return Err("not a repository name and commit".into());
    }
    let root: Arc<dyn PieceStore> = Arc::new(DirStore::reading(data).map_err(|e| e.to_string())?);
    // the owner's space, o/<owner>/; or a directory box's own top, when its
    // account is the owner's (as the scanner reads them)
    let top = root.list("git/pub/").is_ok_and(|names| !names.is_empty())
        && root.get(ACCOUNT).ok().and_then(|b| Account::decode(&b).ok()).is_some_and(|a| a.owner == *owner);
    let space: Arc<dyn PieceStore> = if top { root } else { Arc::new(Scoped::new(root, owner)) };
    let signers = signers_in(space.as_ref(), owner);
    if signers.root.is_none() {
        return Err("no account of this space is here".into());
    }
    let lines = commonty_git::left_public::lines(space.as_ref(), &format!("git/pub/{}/", commonty_git_core::name::repo_key(repo)), &signers);
    let signers = commonty_git::left_public::with(&signers, lines.values());
    let mut area = Public::new(vec![space], repo);
    let l = Loaded::load(&mut area, owner, repo, &signers);
    match &l.meta {
        Some((_, m)) if m.public => {}
        _ => return Err("not a public repository of this space".into()),
    }
    let dir = work.join("repo.git");
    let o = std::process::Command::new("git").args(["init", "-q", "--bare"]).arg(&dir).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned());
    }
    let git = Git::at(&dir);
    for p in area.packs() {
        git.index_pack(&area.get_pack(&p)?)?;
    }
    // the signed tips whose commits are here
    let want: BTreeMap<String, String> = l.listing().into_iter().filter(|(_, oid)| git.has(oid)).collect();
    if !git.has(commit) {
        return Err("the commit is not in the repository's packs".into());
    }
    let mut reachable = false;
    for oid in want.values() {
        if git.is_ancestor(commit, oid)? {
            reachable = true;
            break;
        }
    }
    if !reachable {
        return Err("the commit is not reachable from a signed tip".into());
    }
    let only: BTreeMap<String, String> = [("refs/heads/job".to_string(), commit.to_string())].into();
    git.set_refs(&only)?;
    let o = git.cmd().args(["bundle", "create", "-q"]).arg(out).arg("refs/heads/job").output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("git bundle: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(())
}
