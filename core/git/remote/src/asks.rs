// What a CI job asked of its repository (docs/design/git.md, Job tokens). The
// job writes its requests beside its results; this device carries out those
// the job's key allows, with its own key, through the same actions as the
// window, each once however often the results are taken in.

use crate::app::{Action, Local};
use crate::device::Settings;
use crate::gitcli::Git;
use crate::repo::{self, Fresh, Update};
use crate::storage::Storage;
use commonty_ci_workflow::report::ASKS;
use commonty_ci_workflow::secrets::holds_part;
use commonty_git_core::collab::Kind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;

/// Requests of one job, and the most their list and their files may be
pub const MOST: usize = 50;
const MOST_LIST: u64 = 1 << 20;
const LIST: &str = "asks.jsonl";
// how far before its own start a resumed request looks for what it wrote
const SKEW: u64 = 300;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Ask {
    /// commits made in the job, as a `git bundle` beside the requests, for
    /// the job's branch; never forced
    Push { branch: String, bundle: String },
    Comment { number: u64, text: String },
    NewIssue {
        title: String,
        #[serde(default)]
        body: String,
    },
    NewPull {
        title: String,
        #[serde(default)]
        body: String,
        base: String,
        head: String,
        #[serde(default)]
        draft: bool,
    },
    SetIssue {
        number: u64,
        field: String,
        #[serde(default)]
        key: String,
        value: String,
    },
    /// a release on a tag that is there, with files the job put beside its
    /// requests
    Release {
        tag: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        files: Vec<String>,
    },
}

/// What a request needs the job's key to allow
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// to this branch
    Push(String),
    Comment,
    /// from this branch
    OpenPull(String),
    Edit,
    Release,
}

impl Ask {
    pub fn need(&self) -> Need {
        match self {
            Ask::Push { branch, .. } => Need::Push(branch.clone()),
            Ask::Comment { .. } | Ask::NewIssue { .. } => Need::Comment,
            Ask::NewPull { head, .. } => Need::OpenPull(head.clone()),
            Ask::SetIssue { .. } => Need::Edit,
            Ask::Release { .. } => Need::Release,
        }
    }

    fn said(&self) -> String {
        match self {
            Ask::Push { branch, .. } => format!("push to {branch}"),
            Ask::Comment { number, .. } => format!("comment on #{number}"),
            Ask::NewIssue { title, .. } => format!("open the issue {title}"),
            Ask::NewPull { head, base, .. } => format!("open a pull request from {head} into {base}"),
            Ask::SetIssue { number, field, .. } => format!("set the {field} of #{number}"),
            Ask::Release { tag, .. } => format!("release {tag}"),
        }
    }
}

/// A job's requests as its results hold them; one that cannot be read is
/// itself a failed request
#[derive(Debug, Default)]
pub struct Asked {
    pub asks: Vec<Result<Ask, String>>,
    files: BTreeMap<String, Vec<u8>>,
}

/// The results of a job that left `files` beside its requests, as
/// `read` takes them (for tests, which run no box)
pub fn left(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o600);
        // writing into memory does not fail
        let _ = b.append_data(&mut header, format!("{ASKS}/{name}"), *bytes);
    }
    b.into_inner().unwrap_or_default()
}

pub fn read(artifacts: &[u8]) -> Asked {
    let mut asked = Asked::default();
    let mut archive = tar::Archive::new(artifacts);
    let Ok(entries) = archive.entries() else { return asked };
    for entry in entries {
        let Ok(mut entry) = entry else { break };
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Ok(path) = entry.path() else { continue };
        let parts: Vec<String> = path.components().filter(|c| *c != std::path::Component::CurDir).filter_map(|c| c.as_os_str().to_str().map(str::to_string)).collect();
        let [folder, name] = parts.as_slice() else { continue };
        if folder != ASKS {
            continue;
        }
        if name == LIST {
            let mut text = String::new();
            if entry.by_ref().take(MOST_LIST + 1).read_to_string(&mut text).is_err() || text.len() as u64 > MOST_LIST {
                asked.asks = vec![Err("the list of requests is too long, or is not text".into())];
                continue;
            }
            asked.asks = text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(|e| format!("not a request: {e}"))).collect();
            if asked.asks.len() > MOST {
                asked.asks.truncate(MOST);
                asked.asks.push(Err(format!("more than {MOST} requests")));
            }
        } else {
            let mut bytes = Vec::new();
            if entry.read_to_end(&mut bytes).is_ok() {
                asked.files.insert(name.clone(), bytes);
            }
        }
    }
    asked
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "lowercase")]
enum State {
    /// begun at this time: it may or may not have reached the repository
    Doing(u64),
    Done,
    Failed(String),
}

/// The job whose requests these are
pub struct Job<'a> {
    pub id: &'a str,
    pub repo: &'a str,
    /// a release is made only for a job that passed
    pub passed: bool,
    /// the job's token: nothing that holds a part of it is written
    pub token: &'a str,
    pub now: u64,
}

/// Carries out what was asked and `may` allows now; what failed, a line each.
/// An error is this device's own trouble: nothing is lost, and the results are
/// taken in again
pub fn carry(c: &mut dyn Storage, local: &Local, job: &Job, asked: &Asked, may: &dyn Fn(&mut dyn Storage, &Need) -> Result<(), String>) -> Result<Vec<String>, String> {
    if asked.asks.is_empty() {
        return Ok(Vec::new());
    }
    if job.id.is_empty() || !job.id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("not a job's id".into());
    }
    let dir = local.dir.join("ci").join("asks");
    let file = dir.join(format!("{}.json", job.id));
    let mut journal: BTreeMap<usize, State> = match commonty_storage::kept::read(&file).map_err(|e| e.to_string())? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("what was carried out: {e}"))?,
        None => BTreeMap::new(),
    };
    let save = |journal: &BTreeMap<usize, State>| -> Result<(), String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let part = file.with_extension("part");
        std::fs::write(&part, serde_json::to_vec(journal).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &file).map_err(|e| e.to_string())
    };
    let mut failed = Vec::new();
    for (i, ask) in asked.asks.iter().enumerate() {
        let what = match ask {
            Ok(a) => format!("request {} ({})", i + 1, a.said()),
            Err(_) => format!("request {}", i + 1),
        };
        let outcome = match (journal.get(&i).cloned(), ask) {
            (Some(State::Done), _) => Ok(()),
            (Some(State::Failed(why)), _) => Err(why),
            (_, Err(why)) => Err(why.clone()),
            (_, Ok(a)) if holds_part(format!("{a:?}").as_bytes(), job.token) => Err("it holds the job's token".into()),
            (begun, Ok(a)) => {
                let since = match begun {
                    Some(State::Doing(at)) => Some(at),
                    _ => None,
                };
                // how many of the same were carried out before this one
                let before = asked.asks[..i].iter().enumerate().filter(|(j, o)| o.as_ref() == Ok(a) && matches!(journal.get(j), Some(State::Done))).count();
                if since.is_some_and(|at| written(c, local, job.repo, a, at) > before) {
                    Ok(())
                } else {
                    journal.insert(i, State::Doing(since.unwrap_or(job.now)));
                    save(&journal)?;
                    may(c, &a.need()).and_then(|()| if job.passed || a.need() != Need::Release { act(c, local, job, a, &asked.files) } else { Err("the job did not pass".into()) })
                }
            }
        };
        journal.insert(i, match &outcome {
            Ok(()) => State::Done,
            Err(why) => State::Failed(why.clone()),
        });
        save(&journal)?;
        if let Err(why) = outcome {
            failed.push(format!("{what}: {why}"));
        }
    }
    Ok(failed)
}

// how many of what `ask` writes are there since `since`, by this account: 0
// for those that may be done again with no second effect
fn written(c: &mut dyn Storage, local: &Local, repo: &str, ask: &Ask, since: u64) -> usize {
    if let Err(e) = c.sync() {
        eprintln!("git: not synced first: {e}");
    }
    let Ok(Some(h)) = crate::collabapp::held(c, local, &local.username, repo, false) else { return 0 };
    let me = c.owner();
    let since = since.saturating_sub(SKEW);
    let opened = |kind: Kind, title: &str, body: &str| {
        h.fold.threads.iter().filter(|t| t.kind == kind && t.author == me && t.time >= since && t.title == title.trim().as_bytes() && t.body == body.as_bytes()).count()
    };
    match ask {
        Ask::Comment { number, text } => h.fold.threads.iter().filter(|t| t.number == *number).flat_map(|t| &t.comments).filter(|m| m.author == me && m.time >= since && m.text == text.as_bytes()).count(),
        Ask::NewIssue { title, body } => opened(Kind::Issue, title, body),
        Ask::NewPull { title, body, .. } => opened(Kind::Pull, title, body),
        // pushing what is there already changes nothing
        Ask::Push { .. } | Ask::SetIssue { .. } | Ask::Release { .. } => 0,
    }
}

fn act(c: &mut dyn Storage, local: &Local, job: &Job, ask: &Ask, files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let repo = job.repo.to_string();
    let action = match ask.clone() {
        Ask::Push { branch, bundle } => return push(c, local, job, &branch, files.get(&bundle).ok_or_else(|| format!("the job left no file {bundle}"))?),
        Ask::Comment { number, text } => Action::Comment { owner: None, repo, number, text },
        Ask::NewIssue { title, body } => Action::NewIssue { owner: None, repo, title, body },
        Ask::NewPull { title, body, base, head, draft } => Action::NewPull { repo, title, body, base, head, draft },
        Ask::SetIssue { number, field, key, value } => Action::SetIssue { owner: None, repo, number, field, key, value },
        Ask::Release { tag, name, notes, prerelease, files: named } => return release(c, local, job, &tag, &name, &notes, prerelease, &named, files),
    };
    local.run(c, action).map(|_| ())
}

fn push(c: &mut dyn Storage, local: &Local, job: &Job, branch: &str, bundle: &[u8]) -> Result<(), String> {
    let git = Git::at(&local.bare(job.repo));
    let kept = local.kept(job.repo);
    let (loaded, _) = local.fill(c, job.repo)?;
    let dst = format!("refs/heads/{branch}");
    let file = local.dir.join("ci").join("asks").join(format!("{}.bundle", job.id));
    std::fs::write(&file, bundle).map_err(|e| e.to_string())?;
    let out = git.cmd().args(["bundle", "unbundle"]).arg(&file).output().map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&file);
    let out = out?;
    if !out.status.success() {
        return Err(format!("not a bundle of this repository: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let heads = String::from_utf8_lossy(&out.stdout);
    let mut heads = heads.lines().filter_map(|l| l.split_whitespace().next());
    let (Some(tip), None) = (heads.next(), heads.next()) else { return Err("the bundle must hold one branch".into()) };
    let current = loaded.target(&dst);
    if current.as_deref() == Some(tip) {
        return Ok(());
    }
    let updates = [Update { src: Some(tip.to_string()), dst: dst.clone(), force: false }];
    if !repo::forced(c, &git, job.repo, &updates, &kept)?.is_empty() {
        return Err("the branch has moved on; history is never replaced".into());
    }
    let listed: BTreeMap<String, String> = current.map(|t| (dst.clone(), t.to_string())).into_iter().collect();
    let fresh = Fresh::sync(c, Settings::seen(&local.dir, job.repo)?);
    let (answers, _) = repo::push(c, &git, job.repo, &local.username, &updates, &listed, &fresh, &kept, &|_, _| false);
    let _ = local.fill(c, job.repo);
    answers.into_iter().try_for_each(|(_, r)| r)
}

#[allow(clippy::too_many_arguments)]
fn release(c: &mut dyn Storage, local: &Local, job: &Job, tag: &str, name: &str, notes: &str, prerelease: bool, named: &[String], files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let fresh = Fresh::sync(c, Settings::seen(&local.dir, job.repo)?);
    let mut assets = crate::releases::list(c, job.repo)?.into_iter().find(|r| r.tag == tag).map(|r| r.assets).unwrap_or_default();
    let tmp = local.dir.join("ci").join("asks").join(format!("{}.file", job.id));
    for file in named {
        let bytes = files.get(file).ok_or_else(|| format!("the job left no file {file}"))?;
        if holds_part(bytes, job.token) || holds_part(file.as_bytes(), job.token) {
            return Err(format!("{file} holds the job's token"));
        }
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        let asset = crate::releases::upload(c, job.repo, file, &tmp);
        let _ = std::fs::remove_file(&tmp);
        let asset = asset?;
        assets.retain(|a| a.name != asset.name);
        assets.push(asset);
    }
    let name = if name.is_empty() { tag } else { name };
    let new = crate::releases::New { tag: tag.into(), name: name.into(), notes: notes.into(), draft: false, prerelease, assets, now: job.now };
    crate::releases::publish(c, job.repo, new, &fresh).map(|_| ())
}
