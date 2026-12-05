// What the box serves, made from what owners' devices put in their spaces
// (git/pub/<repo>/ in o/<owner>/): every record checked against the owner's
// account and kept for good, the tips folded from all the box ever kept, the
// packs taken in by git, and the repository indexed for search.

use crate::names::Names;
use commonty_git::area::{Area, Public};
use commonty_git::gitcli::Git;
use commonty_git::record::{hex, Key};
use commonty_git::repo::Loaded;
use commonty_git_core::name::repo_ok;
use commonty_git_view::search::{Card, Index, RepoIndex};
use commonty_git_view::Repo;
use commonty_storage::account::{Account, ACCOUNT};
use commonty_storage::boxes::{DirStore, PieceStore, Scoped};
use commonty_storage_net::service::signers_in;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug)]
pub struct Entry {
    pub owner: Key,
    // the bare repository git serves
    pub dir: PathBuf,
    pub card: Card,
    // conflict branch -> the branch it sits beside
    pub conflicts: BTreeMap<String, String>,
}

// what is served, by (username, repository)
#[derive(Default)]
pub struct Served {
    pub repos: BTreeMap<(String, String), Entry>,
}

pub struct Shared {
    pub served: RwLock<Served>,
    pub index: RwLock<Index>,
    pub state: PathBuf,
    pub public_url: String,
}

impl Shared {
    pub fn new(state: &Path, public_url: &str) -> Shared {
        Shared {
            served: RwLock::new(Served::default()),
            index: RwLock::new(Index::load(&state.join("index"))),
            state: state.to_path_buf(),
            public_url: public_url.trim_end_matches('/').to_string(),
        }
    }

    pub fn entry(&self, owner: &str, repo: &str) -> Option<Entry> {
        let s = self.served.read().unwrap_or_else(|e| e.into_inner());
        s.repos.get(&(owner.to_string(), repo.to_string())).cloned()
    }
}

// each owner's space in the piece store: o/<owner>/, and a directory box's
// own top (its account names the owner)
fn spaces(data: &Path) -> Vec<(Key, Arc<dyn PieceStore>)> {
    let mut out = Vec::new();
    let Ok(root) = DirStore::reading(data) else { return out };
    let root: Arc<dyn PieceStore> = Arc::new(root);
    for e in std::fs::read_dir(data.join("o")).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(k) = commonty_git::record::unhex32(&name) {
            out.push((k, Arc::new(Scoped::new(root.clone(), &k)) as Arc<dyn PieceStore>));
        }
    }
    if data.join("git/pub").is_dir() {
        if let Some(a) = root.get(ACCOUNT).ok().and_then(|b| Account::decode(&b).ok()) {
            out.push((a.owner, root.clone()));
        }
    }
    out
}

fn repos_in(space: &dyn PieceStore) -> BTreeSet<String> {
    space
        .list("git/pub/")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| n.strip_prefix("git/pub/").and_then(|r| r.split('/').next()).map(str::to_string))
        .filter(|r| repo_ok(r.as_bytes()))
        .collect()
}

pub struct Scanner {
    pub data: PathBuf,
    pub shared: Arc<Shared>,
    pub names: Box<dyn Names>,
    kept: Arc<DirStore>,
}

impl Scanner {
    pub fn new(data: &Path, shared: Arc<Shared>, names: Box<dyn Names>) -> std::io::Result<Scanner> {
        let kept = Arc::new(DirStore::create(&shared.state.join("kept"))?);
        Ok(Scanner {
            data: data.to_path_buf(),
            shared,
            names,
            kept,
        })
    }

    // one pass over every owner's public repositories
    pub fn scan(&mut self) {
        self.names.refresh();
        let mut seen = BTreeSet::new();
        for (owner, space) in spaces(&self.data) {
            let signers = signers_in(space.as_ref(), &owner);
            let kept: Arc<dyn PieceStore> = Arc::new(Scoped::new(self.kept.clone(), &owner));
            for repo in repos_in(space.as_ref()) {
                match self.repo(&owner, &space, &kept, &signers, &repo) {
                    Ok(Some(key)) => {
                        seen.insert(key);
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("commonty-git-box: {}/{repo}: {e}", &hex(&owner)[..8]),
                }
            }
        }
        // what is no longer there stops being served and is no longer found
        let gone: BTreeSet<(String, String)> = {
            let sv = self.shared.served.read().unwrap_or_else(|e| e.into_inner());
            let ix = self.shared.index.read().unwrap_or_else(|e| e.into_inner());
            sv.repos
                .keys()
                .chain(ix.repos.keys())
                .filter(|k| !seen.contains(*k))
                .cloned()
                .collect()
        };
        for (u, r) in gone {
            self.unserve(None, &u, &r, None);
        }
    }

    // Stops serving username/repo. With `owner`, only if that owner's is
    // what is served under the name: a record naming someone else's
    // username takes down nothing of theirs. `dir`, the writer's own copy,
    // goes either way.
    fn unserve(&self, owner: Option<&Key>, username: &str, repo: &str, dir: Option<&Path>) {
        let key = (username.to_string(), repo.to_string());
        let (theirs, removed) = {
            let mut s = self.shared.served.write().unwrap_or_else(|e| e.into_inner());
            let theirs = match (owner, s.repos.get(&key)) {
                (Some(o), Some(e)) => e.owner == *o,
                (Some(_), None) => false,
                (None, _) => true,
            };
            let removed = if theirs { s.repos.remove(&key).map(|e| e.dir) } else { None };
            (theirs, removed)
        };
        if theirs {
            self.shared
                .index
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(username, repo);
            Index::forget(username, repo, &self.shared.state.join("index"));
        }
        // the box's own plain copies go with it
        for d in [dir.map(Path::to_path_buf), removed].into_iter().flatten() {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    fn repo(
        &mut self,
        owner: &Key,
        space: &Arc<dyn PieceStore>,
        kept: &Arc<dyn PieceStore>,
        signers: &commonty_storage::keys::Signers,
        repo: &str,
    ) -> Result<Option<(String, String)>, String> {
        let mut live = Public::new(vec![space.clone()], repo);
        let now = Loaded::load(&mut live, owner, repo, signers);
        // every record that checked out is kept here for good: one taken
        // away, or an older one put back, changes nothing served
        let base = format!("git/pub/{repo}/");
        for (id, t) in now.refs.values().flatten() {
            let name = format!("{base}tips/{}", hex(id));
            if !kept.exists(&name).unwrap_or(false) {
                kept.put(&name, &t.encode()).map_err(|e| e.to_string())?;
            }
        }
        if let Some((id, m)) = &now.meta {
            let name = format!("{base}meta/{}", hex(id));
            if !kept.exists(&name).unwrap_or(false) {
                kept.put(&name, &m.encode()).map_err(|e| e.to_string())?;
            }
        }
        // a record signed by a device since revoked counts no more
        let l = Loaded::load(&mut Public::new(vec![kept.clone()], repo), owner, repo, signers);
        let dir = self.shared.state.join("repos").join(hex(owner)).join(format!("{repo}.git"));
        let Some((_, meta)) = &l.meta else { return Ok(None) };
        if !meta.public {
            // gone private: nothing of it stays here in the clear
            self.unserve(Some(owner), &meta.username, repo, Some(&dir));
            let mut k = Public::new(vec![kept.clone()], repo);
            for n in k.names("tips") {
                let _ = kept.delete(&format!("{base}tips/{n}"));
            }
            return Ok(None);
        }
        if self.names.root_of(&meta.username) != Some(*owner) {
            self.unserve(Some(owner), &meta.username, repo, Some(&dir));
            return Err(format!("{} is not the name of this owner in the names log", meta.username));
        }
        let git = Git::at(&dir);
        if !dir.join("HEAD").exists() {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let o = std::process::Command::new("git")
                .args(["init", "-q", "--bare"])
                .arg(&dir)
                .output()
                .map_err(|e| e.to_string())?;
            if !o.status.success() {
                return Err(String::from_utf8_lossy(&o.stderr).into_owned());
            }
        }
        // packs not taken in yet; git checks every object
        let done_file = dir.join("commonty-packs");
        let mut done: BTreeSet<String> = std::fs::read_to_string(&done_file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let mut took = false;
        for p in live.packs() {
            if done.contains(&p) {
                continue;
            }
            took = true;
            let bytes = live.get_pack(&p)?;
            git.index_pack(&bytes)?;
            done.insert(p);
            let text: String = done.iter().map(|p| format!("{p}\n")).collect();
            std::fs::write(&done_file, text).map_err(|e| e.to_string())?;
        }
        // the refs: each signed tip whose commit is here
        let want: BTreeMap<String, String> = l.listing().into_iter().filter(|(_, oid)| git.has(oid)).collect();
        // a branch forced back or deleted, or packs holding what no tip
        // reaches: what nothing served reaches is dropped, so it is never
        // served by id
        if set_refs(&git, &want)? || took {
            for args in [&["repack", "-a", "-d", "-q"][..], &["prune", "--expire=now"][..]] {
                let o = git.cmd().args(args).output().map_err(|e| e.to_string())?;
                if !o.status.success() {
                    return Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&o.stderr).trim()));
                }
            }
        }
        let default = l.default_branch().filter(|d| want.contains_key(d));
        if let Some(d) = &default {
            let _ = git.cmd().args(["symbolic-ref", "HEAD", d]).output();
        }
        let mut conflicts = BTreeMap::new();
        for r in l.refs.keys() {
            for (id, _) in l.conflicts(r) {
                let n = Loaded::conflict_name(r, id);
                if want.contains_key(&n) {
                    conflicts.insert(
                        n.trim_start_matches("refs/heads/").to_string(),
                        r.trim_start_matches("refs/heads/").to_string(),
                    );
                }
            }
        }
        let updated = l
            .refs
            .keys()
            .filter_map(|r| l.head(r))
            .map(|(_, t)| t.time as i64)
            .max()
            .unwrap_or(meta.time as i64);
        let default_branch = default
            .as_deref()
            .map(|d| d.trim_start_matches("refs/heads/").to_string())
            .unwrap_or_else(|| meta.default_branch.clone());
        let card = Card {
            owner: meta.username.clone(),
            name: repo.to_string(),
            description: meta.description.clone(),
            topics: meta.topics.clone(),
            default_branch: default_branch.clone(),
            public: true,
            updated,
            branches: want.keys().filter(|r| r.starts_with("refs/heads/")).count(),
            tags: want.keys().filter(|r| r.starts_with("refs/tags/")).count(),
            clone_url: format!("{}/{}/{repo}.git", self.shared.public_url, meta.username),
            conflicts: conflicts.keys().cloned().collect(),
        };
        let key = (meta.username.clone(), repo.to_string());
        {
            let mut s = self.shared.served.write().unwrap_or_else(|e| e.into_inner());
            // one name, one owner: another owner's claim to it was refused above
            s.repos.insert(
                key.clone(),
                Entry {
                    owner: *owner,
                    dir: dir.clone(),
                    card: card.clone(),
                    conflicts,
                },
            );
        }
        // the search index, again when the default branch or the card moved
        let head = want.get(&format!("refs/heads/{default_branch}")).cloned();
        let stale = {
            let ix = self.shared.index.read().unwrap_or_else(|e| e.into_inner());
            ix.repos
                .get(&key)
                .is_none_or(|r| Some(&r.commit) != head.as_ref() || r.card != card)
        };
        if stale {
            if let Some(h) = head {
                let r = Repo::open(&dir).map_err(|e| e.to_string())?;
                let id = gix::ObjectId::from_hex(h.as_bytes()).map_err(|e| e.to_string())?;
                let ix = RepoIndex::build(&r, card, id).map_err(|e| e.to_string())?;
                let _ = Index::save(&ix, &self.shared.state.join("index"));
                self.shared.index.write().unwrap_or_else(|e| e.into_inner()).put(ix);
            }
        }
        Ok(Some(key))
    }
}

// The bare repository's refs made exactly `want`, by git. Whether a ref
// went or moved somewhere that does not contain where it was.
fn set_refs(git: &Git, want: &BTreeMap<String, String>) -> Result<bool, String> {
    let o = git
        .cmd()
        .args(["for-each-ref", "--format=%(objectname) %(refname)"])
        .output()
        .map_err(|e| e.to_string())?;
    let have: BTreeMap<String, String> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| l.split_once(' ').map(|(o, r)| (r.to_string(), o.to_string())))
        .collect();
    let mut cmds = String::new();
    let mut dropped = false;
    for (r, oid) in want {
        match have.get(r) {
            Some(old) if old == oid => continue,
            Some(old) => dropped |= !git.is_ancestor(old, oid).unwrap_or(false),
            None => {}
        }
        cmds.push_str(&format!("update {r} {oid}\n"));
    }
    for r in have.keys() {
        if !want.contains_key(r) {
            cmds.push_str(&format!("delete {r}\n"));
            dropped = true;
        }
    }
    if cmds.is_empty() {
        return Ok(false);
    }
    use std::io::Write;
    let mut child = git
        .cmd()
        .args(["update-ref", "--stdin"])
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("no input")?
        .write_all(cmds.as_bytes())
        .map_err(|e| e.to_string())?;
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("git update-ref: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(dropped)
}
