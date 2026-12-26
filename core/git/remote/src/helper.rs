// git-remote-commonty: git's remote helper protocol (gitremote-helpers(7)),
// with the fetch, push and option capabilities. Git does the rest: it
// compares refs, refuses what is not a fast-forward, and checks every object
// it takes in. Everything with a key is the Commonty app's
// (docs/design/agent.md, Git through the app): this side runs git in the
// clone, and hands the app packs; the app decides.

use crate::gitcli::Git;
use crate::record::hex;
use crate::repo;
use commonty_agent::client::Client as Agent;
use commonty_agent::proto::{Request, Service, Update};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// The app's agent for Git, and the account's username it answered with
pub fn connect() -> Result<(Agent, String), String> {
    let (agent, hello) = Agent::connect_with(Service::Git)?;
    let username = hello["username"]
        .as_str()
        .ok_or("the Commonty app is not signed in to an account")?
        .to_string();
    Ok((agent, username))
}

pub struct Helper {
    agent: Agent,
    repo: String,
    owner: Option<String>,
    git: Git,
    // this remote's own folder in the repository: the packs it took in
    state: PathBuf,
    // what `list for-push` told git, which git compared against
    listed: BTreeMap<String, String>,
}

// written whole or not at all, readable by this user alone
fn save(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = file.parent().ok_or("no folder")?;
    let name = file.file_name().and_then(|n| n.to_str()).ok_or("no name")?;
    commonty_storage::boxes::atomic_write(dir, name, bytes, None).map_err(|e| e.to_string())
}

impl Helper {
    pub fn open(url: &str) -> Result<Helper, String> {
        let (owner, repo) = repo::parse_url(url)?;
        let (agent, username) = connect()?;
        // a repository git runs this in sends its large files through
        // git-lfs-commonty, set up here once
        if let Some(d) = std::env::var_os("GIT_DIR") {
            crate::lfs::setup(&Git::at(Path::new(&d)));
        }
        let git_dir = PathBuf::from(std::env::var_os("GIT_DIR").unwrap_or_else(|| ".git".into()));
        let state = git_dir
            .join("commonty")
            .join(&hex(blake3::hash(format!("{owner}/{}", commonty_git_core::name::repo_key(&repo)).as_bytes()).as_bytes())[..16]);
        std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
        Ok(Helper { agent, repo, owner: (owner != username).then_some(owner), git: Git::default(), state, listed: BTreeMap::new() })
    }

    fn list(&mut self, for_push: bool, out: &mut impl Write) -> Result<(), String> {
        let v = match (self.agent.call(&Request::GitList { repo: self.repo.clone() }.in_owner(self.owner.as_deref())), &self.owner) {
            (Ok(v), _) => v,
            // someone else's repository, not shared with this device through
            // an organisation (or organisations off): the public address
            (Err(_), Some(owner)) => {
                return Err(format!(
                    "{owner}/{repo} is not yours: clone it from https://git.commonty.org/{owner}/{repo}.git",
                    repo = self.repo
                ))
            }
            (Err(e), None) => return Err(e),
        };
        // a push makes a repository that is not there; reading one is a name
        // that is not right
        if !for_push && v["exists"] == false {
            return Err(format!("{}: no such repository. `commonty git list` shows yours", self.repo));
        }
        self.listed.clear();
        for pair in v["refs"].as_array().into_iter().flatten() {
            let (Some(oid), Some(r)) = (pair[0].as_str(), pair[1].as_str()) else { continue };
            writeln!(out, "{oid} {r}").map_err(|e| e.to_string())?;
            self.listed.insert(r.to_string(), oid.to_string());
        }
        if let Some(d) = v["head"].as_str() {
            writeln!(out, "@{d} HEAD").map_err(|e| e.to_string())?;
        }
        writeln!(out).map_err(|e| e.to_string())
    }

    // every pack this clone has not taken in yet, from the app
    fn fetch(&mut self, out: &mut impl Write) -> Result<(), String> {
        let file = self.state.join("packs");
        // Remote pack names alone do not prove the objects survived local GC.
        // Old line-based caches migrate by refetching; only indexed, protected
        // local packs may be advertised to the app as already present.
        let mut done: BTreeMap<String, String> = std::fs::read(&file).ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        let mut imported = Vec::new();
        let mut retained = BTreeSet::new();
        for id in done.values().cloned().collect::<BTreeSet<_>>() {
            if let Some(pack) = self.git.protect_pack(&id)? {
                retained.insert(id);
                imported.push(pack);
            }
        }
        done.retain(|remote, local| remote.len() == 64
            && remote.bytes().all(|b| b.is_ascii_hexdigit()) && retained.contains(local));
        let v = self.agent.call(&Request::GitFetch { repo: self.repo.clone(), have: done.keys().cloned().collect() }.in_owner(self.owner.as_deref()))?;
        let names: Vec<String> =
            v["packs"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
        // only what was taken in is remembered: a pack passed over is asked
        // for again at the next fetch
        let mut results = Vec::new();
        for _ in &names {
            let mut bytes = Vec::new();
            self.agent.take(&mut bytes, commonty_agent::proto::MOST_PACK)?;
            results.push(self.git.index_pack_kept(&bytes));
        }
        let (packs, took) = taken_in(&names, results);
        imported.extend(packs);
        if imported.is_empty() { return Ok(()); }
        let mut combined = if imported.len() == 1 {
            imported.pop().ok_or("no imported pack")?
        } else {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let scratch = self.state.join(format!("fetch-{}-{n}.pack", std::process::id()));
            self.git.combine_packs(&mut imported, &scratch)?
        };
        // Only now may intermediate keeps go: every imported object has a
        // protected copy. An error before this point leaves the cache unchanged.
        drop(imported);
        if combined.keep.is_none() {
            return Err("another operation keeps this fetched pack: retry after it finishes".into());
        }
        for local in done.values_mut() { *local = combined.id.clone(); }
        for remote in took { done.insert(remote, combined.id.clone()); }
        save(&file, &serde_json::to_vec(&done).map_err(|e| e.to_string())?)?;
        if let Some(keep) = &combined.keep {
            writeln!(out, "lock {}", keep.display()).map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
            // Git accepts one keep and removes it after installing the refs.
            let _ = combined.keep.take();
        }
        Ok(())
    }

    fn push(&mut self, specs: &[String], out: &mut impl Write) -> Result<(), String> {
        let mut updates = Vec::new();
        for s in specs {
            let (force, s) = match s.strip_prefix('+') {
                Some(rest) => (true, rest),
                None => (false, s.as_str()),
            };
            let (src, dst) = s.split_once(':').ok_or("an odd push line")?;
            let src = if src.is_empty() { None } else { Some(self.git.rev_parse(src)?) };
            updates.push(Update { src, dst: dst.to_string(), force });
        }
        // the new commits, against what the app listed and this clone has:
        // whole, never thin; the app takes it into its own copy
        let want: Vec<String> = updates.iter().filter_map(|u| u.src.clone()).collect();
        let have: Vec<String> = self.listed.values().filter(|o| self.git.has(o)).cloned().collect();
        let pack = if want.is_empty() { Vec::new() } else { self.git.pack(&want, &have)?.0 };
        let req = Request::GitPush {
            repo: self.repo.clone(),
            updates,
            listed: self.listed.clone(),
            size: pack.len() as u64,
        };
        let req = req.in_owner(self.owner.as_deref());
        let v = self.agent.call_with(&req, &mut &pack[..])?;
        for a in v["answers"].as_array().into_iter().flatten() {
            let dst = a[0].as_str().unwrap_or("");
            match a[1].as_str() {
                None => writeln!(out, "ok {dst}"),
                Some(e) => writeln!(out, "error {dst} {e}"),
            }
            .map_err(|e| e.to_string())?;
        }
        writeln!(out).map_err(|e| e.to_string())
    }

    pub fn run(&mut self, input: impl BufRead, out: &mut impl Write) -> Result<(), String> {
        let mut lines = input.lines();
        while let Some(line) = lines.next() {
            let line = line.map_err(|e| e.to_string())?;
            match line.as_str() {
                "" => break,
                "capabilities" => write!(out, "fetch\npush\noption\n\n"),
                "list" | "list for-push" => {
                    self.list(line == "list for-push", out)?;
                    Ok(())
                }
                l if l.starts_with("option ") => {
                    let known = ["option verbosity", "option progress", "option followtags", "option cloning"];
                    if known.iter().any(|k| l.starts_with(k)) {
                        writeln!(out, "ok")
                    } else {
                        writeln!(out, "unsupported")
                    }
                }
                l if l.starts_with("fetch ") => {
                    // a batch: every fetch line, then a blank one
                    for more in lines.by_ref() {
                        if more.map_err(|e| e.to_string())?.is_empty() {
                            break;
                        }
                    }
                    self.fetch(out)?;
                    writeln!(out)
                }
                l if l.starts_with("push ") => {
                    let mut specs = vec![l["push ".len()..].to_string()];
                    for more in lines.by_ref() {
                        let more = more.map_err(|e| e.to_string())?;
                        match more.strip_prefix("push ") {
                            Some(s) => specs.push(s.to_string()),
                            None => break,
                        }
                    }
                    self.push(&specs, out)?;
                    Ok(())
                }
                other => return Err(format!("git asked for something this helper does not do: {other}")),
            }
            .map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

// What a fetch took in, and the names of the packs it came as: bytes a box
// made up under a pack's name that git refuses are passed over (one box's
// junk stops no fetch) and not remembered, so they are asked for again
fn taken_in<T>(names: &[String], results: Vec<Result<T, String>>) -> (Vec<T>, Vec<String>) {
    let mut packs = Vec::new();
    let mut took = Vec::new();
    for (name, r) in names.iter().zip(results) {
        match r {
            Ok(p) => {
                packs.push(p);
                took.push(name.clone());
            }
            Err(e) => eprintln!("commonty: pack {} passed over: {e}", &name[..name.len().min(12)]),
        }
    }
    (packs, took)
}

#[cfg(test)]
mod taken {
    use super::taken_in;

    // a pack that failed is not remembered, so the next fetch asks again
    // and takes it once it is whole
    #[test]
    fn a_pack_that_failed_is_asked_for_again() {
        let names = vec!["a".repeat(64), "b".repeat(64)];
        let (packs, took) = taken_in(&names, vec![Ok(1), Err("pack signature mismatch".to_string())]);
        assert_eq!((packs, took.clone()), (vec![1], vec!["a".repeat(64)]));
        let again: Vec<String> = names.iter().filter(|n| !took.contains(n)).cloned().collect();
        assert_eq!(again, vec!["b".repeat(64)]);
        let (packs, took) = taken_in(&again, vec![Ok(2)]);
        assert_eq!((packs, took), (vec![2], again));
    }
}
