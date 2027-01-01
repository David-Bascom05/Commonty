// The app's side of git for programs on this computer (docs/design/agent.md,
// Git through the app): what `git-remote-commonty`, `git-lfs-commonty` and
// `commonty git` ask, answered with the app's own storage client and its own
// copy of each repository. Requests come here already checked at the
// agent's edge; nothing a command says about commits is believed: its pack
// is taken into the app's copy by git, and every decision is made there.

use crate::app::Local;
use crate::gitcli::Git;
use crate::later::{self, Later};
use crate::repo::{self, Fresh, Loaded, Update};
use crate::device::Settings;
use commonty_agent::proto::{Request, Risk};
use commonty_agent::server::Reply;
use crate::storage::Storage;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

/// How the app lends its client: the closure runs with it held, while
/// unlocked; an error when locked
pub type With<'a> = &'a dyn Fn(&mut dyn FnMut(&mut dyn Storage)) -> Result<(), String>;

// a file of the app's that is gone once read
struct Scratch {
    file: std::fs::File,
    path: PathBuf,
}

impl Read for Scratch {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.file.read(b)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn scratch(local: &Local, what: &str) -> Result<PathBuf, String> {
    let dir = local.dir.join("tmp");
    commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Ok(dir.join(format!("{what}-{}-{n}", std::process::id())))
}

fn reading(path: PathBuf) -> Result<Box<dyn Read + Send>, String> {
    let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    Ok(Box::new(Scratch { file, path }))
}

// the closure's answer out of `with`
fn run<T>(with: With, mut f: impl FnMut(&mut dyn Storage) -> Result<T, String>) -> Result<T, String> {
    let mut out = None;
    with(&mut |c| out = Some(commonty_agent::server::require_authorized().and_then(|()| f(c))))?;
    out.unwrap_or_else(|| Err("locked".into()))
}

fn card(local: &Local, m: &crate::record::Meta) -> Value {
    json!({
        "owner": local.username,
        "name": m.repo,
        "public": m.public,
        "description": m.description,
        "topics": m.topics,
        "defaultBranch": m.default_branch,
    })
}

// what a change that waits is answered with (later.rs)
fn waiting(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Reply, String> {
    let (_, mut m) = repo::locate(c, repo).0.ok_or("no such repository")?;
    let l = later::of(&local.dir, repo)?.unwrap_or_default();
    repo::described(&mut m, l.description, l.topics, l.default_branch);
    let mut v = card(local, &m);
    v["coming"] = json!({ "public": l.public == Some(true), "name": l.name });
    Ok(Reply::Json(v))
}

// What may take back, or say otherwise, what waits: that is then not written
// before the request is heard, but at the next one (later.rs)
fn may_take_back(req: &Request) -> bool {
    match req {
        Request::GitPublic { .. } | Request::GitPrivate { .. } | Request::GitDescribe { .. } | Request::GitDelete { .. } => true,
        Request::GitTalk { action } => matches!(action["do"].as_str(), Some("visibility" | "rename" | "describe" | "delete")),
        _ => false,
    }
}

/// One git request from a program
pub fn handle(with: With, local: &Local, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
    // waits with nothing held: no storage, no copy
    if let Request::GitWait { since, seconds } = req {
        // in short turns: a program that has stopped, and a lock, end it, so
        // its connection is not held for the rest of the wait
        let until = Instant::now() + Duration::from_secs(seconds.into());
        let at = loop {
            let left = until.saturating_duration_since(Instant::now());
            let at = crate::changes::wait(since, left.min(Duration::from_millis(200)));
            if since != Some(at) || left.is_zero() {
                break at;
            }
            commonty_agent::server::require_authorized()?;
        };
        return Ok(Reply::Json(json!({ "at": at, "changed": since.is_some_and(|s| s != at) })));
    }
    // a push's pack sits in the copy until storage has it: no copy is taken away meanwhile
    let _use = crate::mirrors::using();
    // before it waits for the storage: what is taken back is not begun meanwhile
    if let Request::GitPrivate { repo, .. } = &req {
        later::replaced(local, repo, &Later { public: Some(false), ..Default::default() })?;
    }
    // a purge a box away missed goes now that it may be back
    // (locked: tried on a later request)
    let _ = run(with, |c| {
        crate::repo::retry_purges(c, &|r| Settings::seen(&local.dir, r));
        if !may_take_back(&req) {
            later::finish(c, local);
        }
        Ok(())
    });
    match req {
        Request::GitTalk { action } => {
            let action: crate::app::Action = serde_json::from_value(action).map_err(|e| format!("not an action: {e}"))?;
            run(with, |c| local.run(c, action.clone())).map(Reply::Json)
        }
        Request::GitRepos => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            Ok(Reply::Json(Value::Array(repo::list(c).iter().map(|m| card(local, m)).collect())))
        }),
        Request::GitList { repo } => run(with, |c| list(c, local, &repo)).map(Reply::Json),
        Request::GitFetch { repo, have } => {
            let have: BTreeSet<String> = have.into_iter().collect();
            let packs = run(with, |c| {
                let (_, public) = repo::locate(c, &repo);
                let mut area = repo::area(c, &repo, public);
                let mut out = Vec::new();
                for p in area.packs() {
                    if have.contains(&p) {
                        continue;
                    }
                    // checked against the hash its name carries on the way
                    let bytes = area.get_pack(&p)?;
                    let file = scratch(local, "pack")?;
                    let mut f = commonty_agent::server::private_file(&file).map_err(|e| e.to_string())?;
                    std::io::Write::write_all(&mut f, &bytes).map_err(|e| e.to_string())?;
                    out.push((p, file));
                }
                Ok(out)
            })?;
            let names: Vec<&String> = packs.iter().map(|(p, _)| p).collect();
            let v = json!({ "packs": names });
            let streams = packs.into_iter().map(|(_, f)| reading(f)).collect::<Result<Vec<_>, _>>()?;
            Ok(Reply::Then(v, streams))
        }
        Request::GitPush { repo, updates, listed, size } => push(with, local, &repo, updates, &listed, size, input, confirm),
        Request::GitLfsUpload { repo, oid, size, draft } => {
            let file = input.ok_or("no bytes came")?;
            if std::fs::metadata(file).map(|m| m.len()).ok() != Some(size) {
                return Err("the object is not the size it said".into());
            }
            run(with, |c| crate::lfs::store(c, local, &repo, &oid, file, draft)).map(|_| Reply::Json(Value::Null))
        }
        Request::GitLfsDownload { repo, oid, size } => {
            let dest = scratch(local, "lfs")?;
            let r = run(with, |c| crate::lfs::fetch(c, &repo, &oid, size, &dest));
            if let Err(e) = r {
                let _ = std::fs::remove_file(&dest);
                return Err(e);
            }
            Ok(Reply::Then(json!({ "size": size }), vec![reading(dest)?]))
        }
        Request::GitPublic { repo } => visibility(with, local, &repo, true, false),
        Request::GitPrivate { repo, lose_missing } => visibility(with, local, &repo, false, lose_missing),
        Request::GitDescribe { repo, description, topics, default_branch } => run(with, |c| {
            let fresh = Fresh::sync(c, Settings::seen(&local.dir, &repo)?);
            commonty_agent::server::require_authorized()?;
            let what = Later { description: description.clone(), topics: topics.clone(), default_branch: default_branch.clone(), ..Default::default() };
            if later::keep(c, local, &repo, what)? {
                return waiting(c, local, &repo);
            }
            let m = repo::describe(c, &repo, description.clone(), topics.clone(), default_branch.clone(), &fresh)?;
            Settings::remember(&local.dir, &repo, m.seq)?;
            Ok(Reply::Json(card(local, &m)))
        }),
        Request::GitDelete { repo } => run(with, |c| {
            later::ended(&local.dir, &repo)?;
            let deleted = repo::delete(c, &repo)?;
            crate::dispatch::Queue::at(&local.dir).runs().gone(&repo);
            commonty_git_view::search::Index::forget(&local.username, &repo, &local.dir.join("index"));
            Ok(Reply::Json(json!({ "waiting": deleted.waiting, "boxes": c.boxes().len(), "finished": deleted.finished })))
        }),
        // what branch protection reads of one commit's checks
        Request::GitChecks { repo, commit } => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            let (meta, public) = repo::locate(c, &repo);
            meta.ok_or("no such repository")?;
            let signers = c.signers();
            let held = crate::checks::Held::from_area(repo::area(c, &repo, public).as_mut(), &signers, format!("{}/{repo}", local.username));
            let mine: Vec<Value> = held
                .checks
                .iter()
                .filter(|k| k.assignment.commit == commit)
                .map(|k| json!({
                    "workflow": k.assignment.workflow,
                    "name": k.assignment.name,
                    "run": k.assignment.run_id,
                    "attempt": k.assignment.attempt,
                    "runner": k.assignment.runner,
                    "event": k.event,
                    "conclusion": k.conclusion,
                }))
                .collect();
            let counted: Vec<Value> = held
                .runs(&commit, None)
                .into_iter()
                .map(|r| json!({ "workflow": String::from_utf8_lossy(&r.workflow), "name": String::from_utf8_lossy(&r.name), "passed": r.passed }))
                .collect();
            Ok(Reply::Json(json!({ "checks": mine, "required": counted })))
        }),
        Request::GitRerun { repo, commit, all } => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            Ok(Reply::Json(crate::queue::again(c, local, &repo, &commit, all)?))
        }),
        Request::GitWorkflows { repo, at } => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            Ok(Reply::Json(crate::manual::workflows(c, local, &repo, at.as_deref())?))
        }),
        Request::GitRunWorkflow { repo, workflow, at, inputs } => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            Ok(Reply::Json(crate::manual::start(c, local, &repo, &workflow, at.as_deref(), &inputs)?))
        }),
        Request::GitRuns { repo } => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            let runs = crate::ci::runs(c, &repo)?;
            // first the runs still going: one is failed as soon as a job is
            let going = crate::runs::cards(&local.dir, &repo).into_iter();
            Ok(Reply::Json(Value::Array(
                going.chain(runs.values().filter(|r| !r.deleted).map(run_card)).collect(),
            )))
        }),
        Request::GitRunOutput { repo, run: id, name } => {
            let dest = scratch(local, "ci")?;
            let r = run(with, |c| crate::ci::read(c, &repo, &id, &name, &dest));
            let size = match r {
                Ok(n) => n,
                Err(e) => {
                    let _ = std::fs::remove_file(&dest);
                    return Err(e);
                }
            };
            Ok(Reply::Then(json!({ "size": size }), vec![reading(dest)?]))
        }
        Request::GitRunDelete { repo, run: id } => run(with, |c| {
            let fresh = Fresh::sync(c, Settings::seen(&local.dir, &repo)?);
            crate::ci::delete(c, &repo, &id, &fresh)?;
            Ok(Reply::Json(Value::Null))
        }),
        Request::GitReleases { repo } => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            let all = crate::releases::list(c, &repo)?;
            Ok(Reply::Json(serde_json::to_value(&all).map_err(|e| e.to_string())?))
        }),
        Request::GitReleasePublish { repo, tag, name, notes, draft, prerelease, assets } => run(with, |c| {
            let fresh = Fresh::sync(c, Settings::seen(&local.dir, &repo)?);
            let r = crate::releases::publish(
                c,
                &repo,
                crate::releases::New {
                    tag: tag.clone(),
                    name: name.clone(),
                    notes: notes.clone(),
                    draft,
                    prerelease,
                    assets: assets
                        .iter()
                        .map(|a| crate::releases::Asset { name: a.name.clone(), oid: a.oid.clone(), size: a.size })
                        .collect(),
                    now: crate::repo::now(),
                },
                &fresh,
            )?;
            Ok(Reply::Json(serde_json::to_value(&r).map_err(|e| e.to_string())?))
        }),
        Request::GitReleaseDownload { repo, tag, name } => {
            let dest = scratch(local, "release")?;
            let r = run(with, |c| crate::releases::asset(c, &repo, &tag, &name, &dest));
            let size = match r {
                Ok(n) => n,
                Err(e) => {
                    let _ = std::fs::remove_file(&dest);
                    return Err(e);
                }
            };
            Ok(Reply::Then(json!({ "size": size }), vec![reading(dest)?]))
        }
        Request::GitReleaseDelete { repo, tag } => run(with, |c| {
            let fresh = Fresh::sync(c, Settings::seen(&local.dir, &repo)?);
            crate::releases::delete(c, &repo, &tag, &fresh)?;
            Ok(Reply::Json(Value::Null))
        }),
        Request::GitPackages { repo } => run(with, |c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            let all = crate::packages::list(c, &repo)?;
            Ok(Reply::Json(serde_json::to_value(&all).map_err(|e| e.to_string())?))
        }),
        Request::GitPackagePublish { repo, kind, file, size, name, tag } => {
            let path = input.ok_or("no bytes came")?;
            if std::fs::metadata(path).map(|m| m.len()).ok() != Some(size) {
                return Err("the file is not the size it said".into());
            }
            run(with, |c| {
                let fresh = Fresh::sync(c, Settings::seen(&local.dir, &repo)?);
                let opts = crate::packages::Options { name: name.clone(), tag: tag.clone(), file: Some(file.clone()) };
                let p = crate::packages::publish(c, &repo, &kind, path, &opts, crate::repo::now(), &fresh)?;
                Ok(Reply::Json(serde_json::to_value(&p).map_err(|e| e.to_string())?))
            })
        }
        Request::GitPackageDownload { repo, kind, name, version, file } => {
            let dest = scratch(local, "package")?;
            let r = run(with, |c| crate::packages::file(c, &repo, &kind, &name, &version, &file, &dest));
            let size = match r {
                Ok(n) => n,
                Err(e) => {
                    let _ = std::fs::remove_file(&dest);
                    return Err(e);
                }
            };
            Ok(Reply::Then(json!({ "size": size }), vec![reading(dest)?]))
        }
        Request::GitPackageDelete { repo, kind, name, version } => run(with, |c| {
            let fresh = Fresh::sync(c, Settings::seen(&local.dir, &repo)?);
            crate::packages::delete(c, &repo, &kind, &name, &version, &fresh)?;
            Ok(Reply::Json(Value::Null))
        }),
        Request::GitCaches { repo } => run(with, |c| {
            let all = crate::caches::list(c, &repo)?;
            Ok(Reply::Json(serde_json::to_value(&all).map_err(|e| e.to_string())?))
        }),
        Request::GitCacheDelete { repo, key } => run(with, |c| {
            let fresh = Fresh::sync(c, Settings::seen(&local.dir, &repo)?);
            let n = crate::caches::delete(c, &repo, &|e| key.as_ref().is_none_or(|k| &e.key == k), &fresh)?;
            Ok(Reply::Json(json!({ "deleted": n })))
        }),
        Request::GitSecrets { repo } => run(with, |c| {
            let all = crate::secrets::list(c, &repo)?;
            Ok(Reply::Json(serde_json::to_value(&all).map_err(|e| e.to_string())?))
        }),
        Request::GitSecretSet { repo, name, value, branches, workflows } => run(with, |c| {
            crate::secrets::set(c, &repo, &name, &value, &branches, &workflows, crate::repo::now())?;
            Ok(Reply::Json(Value::Null))
        }),
        Request::GitSecretDelete { repo, name } => run(with, |c| {
            crate::secrets::delete(c, &repo, &name)?;
            Ok(Reply::Json(Value::Null))
        }),
        Request::GitOnFailure { repo, choice } => run(with, |c| {
            if let Some(choice) = &choice {
                crate::secrets::set_on_failure(c, &repo, crate::secrets::choice(choice))?;
            }
            Ok(Reply::Json(json!({ "onFailure": crate::secrets::on_failure(c, &repo) })))
        }),
        Request::GitActions { repo } => run(with, |c| {
            Ok(Reply::Json(json!({ "pins": crate::actions::list(c, &repo)?, "core": crate::actions::core() })))
        }),
        Request::GitActionUpdates { repo } => run(with, |c| {
            Ok(Reply::Json(serde_json::to_value(crate::actions::updates(c, local, &repo)?).map_err(|e| e.to_string())?))
        }),
        Request::GitActionUpdate { repo, uses, to } => run(with, |c| {
            Ok(Reply::Json(serde_json::to_value(crate::actions::take(c, local, &repo, &uses, &to)?).map_err(|e| e.to_string())?))
        }),
        Request::GitActionAdd { repo, uses } => run(with, |c| {
            Ok(Reply::Json(serde_json::to_value(crate::actions::add(c, local, &repo, &uses)?).map_err(|e| e.to_string())?))
        }),
        _ => Err("not a git request".into()),
    }
}

fn run_card(r: &crate::record::RunRecord) -> Value {
    json!({
        "run": r.run,
        "commit": r.commit,
        "workflow": r.workflow,
        "job": r.job,
        "conclusion": r.conclusion,
        "started": r.started,
        "finished": r.finished,
        "outputs": r.outputs.iter().map(|o| json!({
            "name": o.name,
            "kind": match o.kind {
                crate::record::OutputKind::Log => "log",
                crate::record::OutputKind::Artifact => "artifact",
            },
            "size": o.size,
        })).collect::<Vec<_>>(),
    })
}

fn visibility(with: With, local: &Local, repo: &str, public: bool, lose: bool) -> Result<Reply, String> {
    run(with, |c| {
        later::replaced(local, repo, &Later { public: Some(public), ..Default::default() })?;
        let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
        commonty_agent::server::require_authorized()?;
        if later::keep(c, local, repo, Later { public: Some(public), ..Default::default() })? {
            return waiting(c, local, repo);
        }
        let m = repo::move_to_with(c, repo, public, &fresh, lose)?;
        Settings::remember(&local.dir, repo, m.seq)?;
        Ok(Reply::Json(card(local, &m)))
    })
}

// What git-remote-commonty lists: the refs as the records fold them, after
// a sync, never behind what this device saw before
fn list(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Value, String> {
    if let Err(e) = c.sync() {
        eprintln!("git: not synced first: {e}");
    }
    let (mut l, _) = local.fill(c, repo)?;
    protected(c, local, repo, &mut l);
    for r in l.refused.iter().filter(|r| !r.contains("pieces could be read")) {
        eprintln!("git {repo}: left out, did not check out: {r}");
    }
    let seen_file = local.kept(repo).join("seen");
    let mut marks = repo::read_marks(&seen_file)?;
    let behind = l.behind(&marks);
    if !behind.is_empty() {
        return Err(format!(
            "{} went back to an older push than this device saw: the boxes answered with old records. Nothing was taken.",
            behind.join(", ")
        ));
    }
    marks.extend(l.marks());
    repo::write_marks(&seen_file, &marks)?;
    let refs: Vec<[String; 2]> = l.listing().into_iter().map(|(r, o)| [o, r]).collect();
    // a push makes the repository it names, so only the command knows whether
    // none of that name is a mistake (helper.rs)
    Ok(json!({ "refs": refs, "head": l.default_branch(), "exists": l.meta.is_some() || !refs.is_empty() }))
}

// The jobs a push's refs raise, into the device's CI queue
fn queue_pushed(with: With, local: &Local, repo: &str, done: &[String], listed: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
    use commonty_ci_workflow::event::ZERO;
    if done.is_empty() {
        return Ok(());
    }
    let git = Git::at(&local.bare(repo));
    let updated: Vec<(String, String, String)> = done
        .iter()
        .map(|dst| {
            let after = git
                .cmd()
                .args(["rev-parse", "--verify", "-q", &format!("{dst}^{{commit}}")])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|| ZERO.to_string());
            (dst.clone(), listed.get(dst).cloned().unwrap_or_else(|| ZERO.to_string()), after)
        })
        .collect();
    run(with, |c| crate::queue::raise(c, local, repo, &updated, &[]))
}

// A push: the command's pack taken into the app's copy, the forced updates
// and deleted refs asked about with the person (the device not held meanwhile), then the
// records written as the person allowed
#[allow(clippy::too_many_arguments)]
fn push(
    with: With,
    local: &Local,
    repo: &str,
    updates: Vec<commonty_agent::proto::Update>,
    listed: &std::collections::BTreeMap<String, String>,
    size: u64,
    input: Option<&Path>,
    confirm: &mut dyn FnMut(Risk) -> Result<bool, String>,
) -> Result<Reply, String> {
    let updates: Vec<Update> = updates.into_iter().map(|u| Update { src: u.src, dst: u.dst, force: u.force }).collect();
    let git = Git::at(&local.bare(repo));
    let kept = local.kept(repo);
    let forced = run(with, |c| {
        local.fill(c, repo)?;
        if size > 0 {
            git.index_pack_file(input.ok_or("no pack came")?)?;
        }
        repo::forced(c, &git, repo, &updates, &kept)
    })?;
    let mut allowed = BTreeSet::new();
    for (dst, n) in forced {
        let name = dst.strip_prefix("refs/heads/").or(dst.strip_prefix("refs/tags/")).unwrap_or(&dst).to_string();
        let risk = match n {
            Some(replaces) => Risk::ForcePush { repo: repo.to_string(), branch: name, replaces },
            None => Risk::DeleteRef { repo: repo.to_string(), name },
        };
        match confirm(risk) {
            Ok(true) => { allowed.insert((dst, n)); }
            Ok(false) => {}
            // as a no: this one stays, the push's other refs go on
            Err(e) if e == commonty_agent::server::UNANSWERED => {}
            Err(e) => return Err(e),
        }
    }
    let answers = run(with, |c| {
        let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
        // Sync can block on the network. Recheck before beginning publication,
        // including ordinary refs in a push that also needed confirmation.
        commonty_agent::server::require_authorized()?;
        let allow = |dst: &str, n: Option<u64>| allowed.contains(&(dst.to_string(), n));
        let (answers, l): (repo::Answers, Loaded) =
            repo::push(c, &git, repo, &local.username, &updates, listed, &fresh, &kept, &allow);
        let seen_file = kept.join("seen");
        let mut marks = repo::read_marks(&seen_file)?;
        marks.extend(l.marks());
        repo::write_marks(&seen_file, &marks)?;
        if let Some((_, m)) = &l.meta {
            let _ = Settings::remember(&local.dir, repo, m.seq);
        }
        let _ = local.fill(c, repo);
        Ok(answers)
    })?;
    // the pushed refs that went through raise their workflows' jobs
    // (dispatch.rs); a workflow that fails to read never fails the push
    let done: Vec<String> = answers.iter().filter(|(_, r)| r.is_ok()).map(|(d, _)| d.clone()).collect();
    if let Err(e) = queue_pushed(with, local, repo, &done, listed) {
        eprintln!("git: CI for this push: {e}");
    }
    let a: Vec<Value> = answers.into_iter().map(|(dst, r)| json!([dst, r.err()])).collect();
    Ok(Reply::Json(json!({ "answers": a })))
}

// Branch protection, as every reader checks it (git.md): a tip that does not
// pass the rules it names, or names rules this device does not hold, does
// not count here, whatever a box served. Other members' reviews of a public
// repository come from the site, checked here again.
fn protected(c: &mut dyn Storage, local: &Local, repo: &str, l: &mut Loaded) {
    let Some(rid) = l.meta.as_ref().and_then(|(_, m)| m.rid) else { return };
    let public = l.meta.as_ref().is_some_and(|(_, m)| m.public);
    let owner = c.owner();
    let signers = c.signers();
    let served = match (&local.site, public) {
        (Some(site), true) => crate::talk::fetch(site, &local.username, repo).unwrap_or_default(),
        _ => vec![],
    };
    // with the names key: without it no pull request is read, and a merge made
    // before a rule was would be judged as if it named none
    let recs = crate::talk::load(repo::area(c, repo, public).as_mut(), &owner, &rid, &signers, &served, local.names_key.as_ref());
    if recs.is_empty() {
        return;
    }
    let acc = crate::talk::access(&owner, public);
    let fold = commonty_git_core::collab::fold(&acc, &recs);
    let rules = crate::protect::rules_of(&acc, &recs, &fold);
    let git = Git::at(&local.bare(repo));
    let held = crate::checks::Held::from_area(repo::area(c, repo, public).as_mut(), &signers, format!("{}/{repo}", local.username));
    let mut drop = Vec::new();
    for (id, rec) in l.refs.values().flatten() {
        if !crate::protect::counts(l, &git, &rules, &fold, &acc, id, rec, &|_| None, &held) {
            drop.push(*id);
        }
    }
    for v in l.refs.values_mut() {
        v.retain(|(id, _)| !drop.contains(id));
    }
    for id in drop {
        l.refused.push(format!("tips/{}: refused by branch protection", crate::record::hex(&id)));
    }
}
