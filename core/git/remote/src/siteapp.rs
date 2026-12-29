// A repository's site as the window and `commonty site` see it and change it
// (docs/design/sites.md, From a push to a page): one answer for both.

use crate::app::Local;
use crate::device::Settings;
use crate::gitcli::Git;
use crate::record::RunRecord;
use crate::repo::{self, Fresh, Update};
use crate::sites::{self, Now};
use crate::storage::Storage;
use commonty_git_view::Repo;
use commonty_sites::build::{with_schedule, workflow, Every, SERVER_ARTIFACT};
use commonty_sites::detect::{detect, either, Not, Plan, Server, LOCKS};
use commonty_sites::record::Start;
use commonty_sites::rules::Rules;
use commonty_storage::kept;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Where a new site's build is written, for the member to change.
pub const FILE: &str = ".commonty/workflows/site.yml";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Change {
    /// A new site: its build is added to the repository, whose push builds it.
    SetUp {
        name: String,
        #[serde(default)]
        install: String,
        #[serde(default)]
        build: String,
        /// Where in the repository it is built, the repository itself if empty.
        #[serde(default)]
        folder: String,
        output: String,
        /// What starts its server, for the shell; empty for files alone.
        #[serde(default)]
        start: String,
    },
    /// Starts its server with this from the next build on.
    Start { start: String },
    /// Builds the newest push once more, also one that was built: a download
    /// that failed, or a page made from something that changed since.
    Build,
    /// Shows a kept deployment; with `hold` pushes wait until one is put live.
    Live { id: String, hold: bool },
    Previews { open: bool },
    MineOnly { on: bool },
    /// Boxes that were taken out may hold the site again.
    LetBack,
    Forget { id: String },
    /// How often it is built again without a push.
    Again { every: Every },
    /// Takes the site down. The repository stays, its build too.
    Remove,
}

impl Change {
    /// What a page or a program sent is plain and of a sensible size; the
    /// rest is for who does it to say.
    pub fn check(&self) -> Result<(), String> {
        let id = |s: &str| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        match self {
            Change::SetUp { name, install, build, folder, output, start } => {
                if start.len() > 1_024 || name.len() > 63 || output.len() > 1_024 || folder.len() > 1_024 || install.len() > 4_096 || build.len() > 4_096 {
                    return Err("the site's name, commands or folder are too long".into());
                }
                Ok(())
            }
            Change::Start { start } if start.len() > 1_024 => Err("the start command is too long".into()),
            Change::Live { id: d, .. } | Change::Forget { id: d } if !id(d) => Err("not a deployment".into()),
            _ => Ok(()),
        }
    }
}

fn view(e: commonty_git_view::Error) -> String {
    e.to_string()
}

// how a server is started, as a member typed it
fn started(folder: &str, command: &str) -> Result<Start, String> {
    let start = Start { folder: folder.into(), command: command.trim().into() };
    start.ok().then_some(start).ok_or_else(|| "the start command is one line, and not empty".into())
}

// what a folder of the default branch says it is built with, "" for the top
// one, with a server only where a site may have one
fn plan(r: &Repo, branch: &str, folder: &str, servers: bool) -> Result<Result<Plan, Not>, String> {
    let read = |name: &str| r.blob(None, branch, name).ok().and_then(|b| b.text);
    let names = |folder: &str| -> Result<Vec<String>, String> { Ok(r.tree(None, branch, folder).map_err(view)?.entries.into_iter().map(|e| e.name).collect()) };
    let mut files = names(folder)?;
    let mut packages = false;
    // a package of a workspace is installed from the workspace's own lock
    if !folder.is_empty() && !files.iter().any(|f| LOCKS.contains(&f.as_str())) {
        let top = names("")?;
        let package = || read("package.json").and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if top.iter().any(|f| f == "pnpm-workspace.yaml") || package().is_some_and(|p| !p["workspaces"].is_null()) {
            packages = true;
            files.extend(top.into_iter().filter(|f| LOCKS.contains(&f.as_str())));
        }
    }
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let read = |n: &str| read(&if folder.is_empty() { n.into() } else { format!("{folder}/{n}") });
    let found = if servers { either(&files, packages, read) } else { detect(&files, read) };
    Ok(found.map(|mut p| {
        // of the whole repository it is started where it was built
        if let Some(s) = p.server.as_mut().filter(|s| s.alone.is_none()) {
            s.start.folder = folder.into();
        }
        Plan { folder: folder.into(), ..p }
    }))
}

// how many folders are looked in for a site
const FOLDERS: usize = 40;

// the plans the repository has, the likeliest first: its top folder's, and
// those of the folders in it and of a workspace's packages
fn plans(r: &Repo, branch: &str, servers: bool) -> Result<Result<Vec<Plan>, Not>, String> {
    let folders = |of: &str| -> Vec<String> {
        let all = r.tree(None, branch, of).map(|t| t.entries).unwrap_or_default();
        all.into_iter().filter(|e| e.kind == "dir" && !e.name.starts_with('.') && e.name != "node_modules").map(|e| e.name).collect()
    };
    let top = plan(r, branch, "", servers)?;
    let (mut found, mut not) = (vec![], None);
    let mut within = vec![];
    for f in folders("") {
        if matches!(f.as_str(), "apps" | "packages" | "sites") {
            within.extend(folders(&f).into_iter().map(|p| format!("{f}/{p}")));
        }
        within.push(f);
    }
    for f in within.into_iter().take(FOLDERS) {
        match plan(r, branch, &f, servers)? {
            Ok(p) => found.push(p),
            Err(Not::NeedsServer(a, b)) => not = not.or(Some(Not::NeedsServer(a, b))),
            Err(Not::Unknown) => {}
        }
    }
    found.sort_by_key(|p| p.framework.is_none());
    Ok(match top {
        // a script that builds all of a workspace is no site's
        Ok(p) if p.framework.is_none() && p.build.is_some() && found.first().is_some_and(|f| f.framework.is_some()) => {
            found.push(p);
            Ok(found)
        }
        Ok(p) => {
            found.insert(0, p);
            Ok(found)
        }
        Err(Not::Unknown) if !found.is_empty() => Ok(found),
        Err(Not::Unknown) => Err(not.unwrap_or(Not::Unknown)),
        Err(needs) => Err(needs),
    })
}

// what a build that could not be deployed leaves beside its log: the reason
pub const REFUSED: &str = "site-not-deployed.txt";

/// The site's builds that kept a log, the last to end first.
fn builds(c: &mut dyn Storage, repo: &str) -> Result<Vec<RunRecord>, String> {
    let with_log = |r: &RunRecord| !r.deleted && r.workflow == FILE && r.outputs.iter().any(|o| o.name == "log");
    let mut all: Vec<RunRecord> = crate::ci::runs(c, repo)?.into_values().filter(with_log).collect();
    all.sort_by_key(|r| std::cmp::Reverse(r.finished));
    Ok(all)
}

// the build a deployment came from: its run is kept just after it (app/git, ci.rs)
fn build_of<'a>(builds: &'a [RunRecord], d: &sites::Deployed) -> Option<&'a RunRecord> {
    builds.iter().rev().find(|r| r.commit == d.commit && r.conclusion == "success" && r.finished >= d.built)
}

// the last build, when it left nothing to show
fn failed<'a>(builds: &'a [RunRecord], deployments: &[sites::Deployed]) -> Option<&'a RunRecord> {
    let last = builds.first()?;
    let nothing = last.conclusion == "failure" || last.outputs.iter().any(|o| o.name == REFUSED);
    (nothing && deployments.iter().all(|d| d.built <= last.finished)).then_some(last)
}

/// What the member hears of a site (notify.rs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub what: &'static str,
    pub label: String,
    /// The commit's first line.
    pub summary: String,
    pub commit: String,
    pub at: u64,
}

/// The deployment that is live, and the last build if it passed and could not
/// be deployed. One that failed is told of as every failed run is.
pub fn notices(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Vec<Notice>, String> {
    let Some(at) = sites::now(c, repo)? else { return Ok(vec![]) };
    let builds = builds(c, repo)?;
    let live = at.deployments.iter().find(|d| at.live.production.as_ref() == Some(&d.id)).map(|d| ("site live", &d.commit, d.built));
    let refused = failed(&builds, &at.deployments).filter(|r| r.conclusion == "success").map(|r| ("site not deployed", &r.commit, r.finished));
    let all: Vec<_> = live.into_iter().chain(refused).collect();
    let titles = titles(&Git::at(&local.bare(repo)), all.iter().map(|(_, c, _)| c.as_str()));
    let notice = |(what, commit, at_): (&'static str, &String, u64)| Notice { what, label: at.site.label.clone(), summary: titles.get(commit).cloned().unwrap_or_default(), commit: commit.clone(), at: at_ };
    Ok(all.into_iter().map(notice).collect())
}

// builds that passed and left nothing to show, by commit, for the pull request
// each is of; one that was deployed after all is not among them
fn refused(builds: &[RunRecord], deployments: &[sites::Deployed]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for b in builds.iter().filter(|b| b.outputs.iter().any(|o| o.name == REFUSED) && deployments.iter().all(|d| d.commit != b.commit)) {
        // the last to end is first
        out.entry(b.commit.clone()).or_insert_with(|| b.run.clone());
    }
    out
}

// the build going on that puts something at the site's own address, and whether
// it still waits for a box; a pull request's shows beside that. Of several the
// newest push's: one older than what is deployed changes nothing any more
fn building(local: &Local, repo: &str, at: &Now) -> Option<(String, bool)> {
    let queue = crate::dispatch::Queue::at(&local.dir);
    let going: BTreeSet<String> =
        queue.runs().live(repo).into_iter().filter(|r| r.workflow == FILE && r.pull.is_none() && r.failed.is_none()).map(|r| r.commit).collect();
    if going.is_empty() {
        return None;
    }
    let branch = format!("refs/heads/{}", at.site.branch);
    let pushes = Git::at(&local.bare(repo)).cmd().args(["rev-list", "--first-parent", "--max-count=100", &branch, "--"]).output().ok()?;
    for commit in String::from_utf8(pushes.stdout).ok()?.lines() {
        if going.contains(commit) {
            let waits = queue.list().iter().any(|s| s.repo == repo && s.workflow == FILE && s.commit == commit && s.pull.is_none());
            return Some((commit.into(), waits));
        }
        if at.deployments.iter().any(|d| d.pull.is_none() && d.commit == commit) {
            return None;
        }
    }
    None
}

/// The site's public address, or a pull request's preview's: what a browser
/// is sent to, so only one that answers.
pub fn address(c: &mut dyn Storage, local: &Local, repo: &str, pull: Option<u32>) -> Result<String, String> {
    let domain = local.sites.as_ref().ok_or("sites are not open yet")?;
    let at = sites::now(c, repo)?.ok_or("this repository has no site")?;
    if at.site.mine_only {
        return Err("the site is on your hardware only and has no public address yet".into());
    }
    match pull {
        None if at.live.production.is_some() => Ok(format!("https://{}.{domain}/", at.site.label)),
        Some(n) if at.site.open_previews && at.live.previews.contains_key(&n) => Ok(format!("https://pr-{n}--{}.{domain}/", at.site.label)),
        _ => Err("nothing is there yet".into()),
    }
}

/// The cron lines of a site's workflow.
fn crons(text: &str) -> Vec<String> {
    let w = commonty_ci_workflow::workflow::parse(FILE, text.as_bytes());
    w.ok().and_then(|w| w.trigger("schedule").map(|on| on.crons.clone())).unwrap_or_default()
}

// how often the file on the site's branch says: a word of ours, "own" for
// lines the member wrote
fn again(local: &Local, repo: &str, site: &sites::Site) -> &'static str {
    let name = format!("refs/heads/{}:{FILE}", site.branch);
    let o = Git::at(&local.bare(repo)).cmd().args(["cat-file", "blob", &name]).output();
    let text = o.ok().filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).unwrap_or_default();
    let crons = crons(&text);
    let is = |e: Every| e.cron(&site.label).into_iter().collect::<Vec<_>>() == crons;
    [(Every::Never, "never"), (Every::Hour, "hour"), (Every::Day, "day"), (Every::Week, "week")].into_iter().find(|(e, _)| is(*e)).map_or("own", |(_, n)| n)
}

fn show(local: &Local, repo: &str, branch: &str, at: Option<Now>, builds: &[RunRecord]) -> Result<Value, String> {
    let Some(at) = at else {
        let all = Repo::open(&local.bare(repo)).map_err(view).and_then(|r| plans(&r, branch, local.site_servers));
        let said = |p: &Plan| json!({ "framework": p.framework, "folder": p.folder, "install": p.install, "build": p.build, "output": p.output, "start": p.server.as_ref().map(|s| &s.start.command) });
        let (found, all) = match all {
            Ok(Ok(all)) => (said(&all[0]), all.iter().map(said).collect()),
            Ok(Err(Not::NeedsServer(name, instead))) => (json!({ "framework": name, "needsServer": instead }), vec![]),
            Ok(Err(Not::Unknown)) | Err(_) => (json!({ "folder": "", "output": "." }), vec![]),
        };
        return Ok(json!({ "site": null, "servers": local.site_servers, "domain": local.sites, "name": suggested(repo), "branch": branch, "plan": found, "plans": all }));
    };
    let (failed, refused) = (failed(builds, &at.deployments), refused(builds, &at.deployments));
    // of the newest push only: another device may have pushed since
    let tip = Git::at(&local.bare(repo)).rev_parse(&format!("refs/heads/{branch}")).ok();
    let building = building(local, repo, &at);
    let unbuilt = unbuilt(local, repo)?.filter(|u| tip.as_ref() == Some(&u.commit));
    let titles = titles(&Git::at(&local.bare(repo)), at.deployments.iter().map(|d| d.commit.as_str()).chain(failed.map(|r| r.commit.as_str())).chain(building.iter().map(|(c, _)| c.as_str())).chain(unbuilt.iter().map(|u| u.commit.as_str())));
    let kept: Vec<Value> = at
        .deployments
        .iter()
        .map(|d| {
            json!({
                "id": d.id, "commit": d.commit, "branch": d.branch, "pull": d.pull, "built": d.built, "files": d.files, "bytes": d.bytes,
                "live": at.live.production.as_ref() == Some(&d.id),
                "summary": titles.get(&d.commit), "run": build_of(builds, d).map(|r| &r.run),
            })
        })
        .collect();
    let s = at.site;
    Ok(json!({ "domain": local.sites, "site": {
        "label": s.label, "branch": s.branch, "openPreviews": s.open_previews, "mineOnly": s.mine_only, "held": s.choice.held, "deployments": kept,
        "wrong": wrong(local, repo)?,
        "out": s.out.len(),
        "again": again(local, repo, &s),
        "refused": refused,
        "unbuilt": unbuilt.as_ref().map(|u| json!({ "summary": titles.get(&u.commit), "why": u.why })),
        "building": building.as_ref().map(|(commit, waits)| json!({ "commit": commit, "summary": titles.get(commit), "waits": waits, "workflow": FILE })),
        "failed": failed.map(|r| json!({ "run": r.run, "commit": r.commit, "at": r.finished, "summary": titles.get(&r.commit), "passed": r.conclusion == "success" })),
        "start": s.server.as_ref().map(|s| &s.command),
        "suspended": suspended_file(local, repo).exists(),
    } }))
}

// what this device keeps of a repository's site. The ending keeps one named as
// the folder `kept` writes through apart from it
const NOTE: &str = ".note";

fn note_of(local: &Local, what: &str, repo: &str) -> std::path::PathBuf {
    local.dir.join(what).join(format!("{repo}{NOTE}"))
}

// what a check found, for a month (docs/design/sites.md, A box is not trusted)
#[derive(Serialize, Deserialize)]
struct Wrong {
    path: String,
    at: u64,
}

const TOLD: u64 = 30 * 24 * 3600;

fn wrong_file(local: &Local, repo: &str) -> std::path::PathBuf {
    note_of(local, "site-checks", repo)
}

fn wrong(local: &Local, repo: &str) -> Result<Option<Wrong>, String> {
    let Some(b) = kept::read(&wrong_file(local, repo)).map_err(|e| e.to_string())? else { return Ok(None) };
    let w: Wrong = serde_json::from_slice(&b).map_err(|e| format!("what the last check of the site found: {e}"))?;
    Ok(Some(w).filter(|w| w.at + TOLD > crate::repo::now()))
}

/// Holds the live site against what the member signed, and keeps what is
/// wrong for the member to see. A site on My hardware only has no public
/// address yet. `doubted`: the files of a site other boxes saw answered
/// wrongly.
pub fn check(c: &mut dyn Storage, local: &Local, repo: &str, pick: u64, doubted: &dyn Fn(&str) -> Vec<String>) -> Result<Option<sites::Wrong>, String> {
    let Some(domain) = &local.sites else { return Ok(None) };
    let Some(at) = sites::now(c, repo)?.filter(|n| !n.site.mine_only) else { return Ok(None) };
    let doubted = doubted(&at.site.label);
    let doubted = if doubted.is_empty() || !doubt_due(local, repo)? { None } else { doubted.get(pick as usize % doubted.len()) };
    let found = sites::check(c, repo, &format!("https://{}.{domain}", at.site.label), pick, doubted.map(String::as_str), commonty_sites::way::TUNNEL)?;
    if let Some(w) = &found {
        note_wrong(local, repo, &w.path)?;
    }
    Ok(found)
}

const DOUBT_EVERY: u64 = 6 * 60 * 60;

/// Whether a file another box doubts is looked into now, which is then noted:
/// one a site each [`DOUBT_EVERY`], so a box that lies about them costs little.
fn doubt_due(local: &Local, repo: &str) -> Result<bool, String> {
    let dir = local.dir.join("site-doubts");
    let last = kept::read(&dir.join(repo)).map_err(|e| e.to_string())?;
    let last: u64 = last.and_then(|b| String::from_utf8(b).ok()?.parse().ok()).unwrap_or(0);
    let now = crate::repo::now();
    // one dated ahead was written by a clock since put right
    if (last..last.saturating_add(DOUBT_EVERY)).contains(&now) {
        return Ok(false);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    kept::write(&dir.join(repo), now.to_string().as_bytes()).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Takes boxes that changed the site out of it.
pub fn take_out(c: &mut dyn Storage, local: &Local, repo: &str, boxes: &[[u8; 32]]) -> Result<(), String> {
    let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
    sites::take_out(c, repo, boxes, &fresh)
}

fn suspended_file(local: &Local, repo: &str) -> std::path::PathBuf {
    local.dir.join("site-suspended").join(repo)
}

/// Keeps for the Site tab whether the admins suspended the repository's
/// site, by their list of `sites`.
pub fn note_suspended(c: &mut dyn Storage, local: &Local, repo: &str, sites: &BTreeSet<String>) -> Result<(), String> {
    let to = suspended_file(local, repo);
    if sites::now(c, repo)?.is_some_and(|n| sites.contains(&n.site.label)) {
        std::fs::create_dir_all(local.dir.join("site-suspended")).map_err(|e| e.to_string())?;
        return std::fs::write(&to, b"").map_err(|e| e.to_string());
    }
    match std::fs::remove_file(&to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn note_wrong(local: &Local, repo: &str, path: &str) -> Result<(), String> {
    let to = wrong_file(local, repo);
    std::fs::create_dir_all(local.dir.join("site-checks")).map_err(|e| e.to_string())?;
    let w = Wrong { path: path.into(), at: crate::repo::now() };
    kept::write(&to, &serde_json::to_vec(&w).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

// commits' first lines, by commit; one this copy lacks has none
fn titles<'a>(git: &Git, commits: impl Iterator<Item = &'a str>) -> BTreeMap<String, String> {
    let mut commits = commits.peekable();
    if commits.peek().is_none() {
        return BTreeMap::new();
    }
    let out = git.cmd().args(["log", "--no-walk", "--ignore-missing", "--format=%H %s"]).args(commits).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(' ')).map(|(c, t)| (c.into(), t.into())).collect()
}

/// A repository's name as an address can have it.
fn suggested(repo: &str) -> String {
    let mut out = String::new();
    for c in repo.to_ascii_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    out.truncate(30);
    out.trim_matches('-').into()
}

/// The site as it is now, after `change` if there is one.
pub fn run(c: &mut dyn Storage, local: &Local, repo: &str, change: Option<Change>) -> Result<Value, String> {
    let (loaded, _) = local.fill(c, repo)?;
    let branch = loaded.meta.as_ref().map(|(_, m)| m.default_branch.clone()).ok_or("no such repository")?;
    let Some(change) = change else {
        let at = sites::now(c, repo)?;
        let builds = builds(c, repo)?;
        return show(local, repo, &branch, at, &builds);
    };
    change.check()?;
    let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
    match change {
        Change::SetUp { name, install, build, folder, output, start } => {
            let served = !start.trim().is_empty();
            if served && !local.site_servers {
                return Err("sites have no servers yet: leave the start command out".into());
            }
            if local.sites.is_none() {
                return Err("sites are not open yet".into());
            }
            if sites::now(c, repo)?.is_some() {
                return Err("this repository has a site already".into());
            }
            commonty_sites::names::name_ok(name.as_bytes(), local.username.as_bytes()).map_err(|r| format!("a site's name: {}", r.why()))?;
            let label = commonty_sites::names::label(&name, &local.username);
            if labels(c).contains(&label) {
                return Err(format!("another repository of yours has the site {name}"));
            }
            let folder = folder.trim().trim_matches('/').to_string();
            let found = plan(&Repo::open(&local.bare(repo)).map_err(view)?, &branch, &folder, served).map_err(|_| format!("the repository has no folder {folder}"))?;
            if let Err(Not::NeedsServer(what, instead)) = &found {
                return Err(if served { format!("{what} makes a server of its own only once you {instead}") } else { format!("{what} makes pages when they are asked for. For a site of files alone, {instead}") });
            }
            let found = found.ok();
            let said = |s: String| Some(s).filter(|s| !s.trim().is_empty());
            // the command is the member's; what it is started from, as found
            let server = match served {
                true => Some(match found.as_ref().and_then(|p| p.server.clone()) {
                    Some(s) => Server { start: started(&s.start.folder, &start)?, ..s },
                    None => Server { gather: None, alone: None, start: started(&folder, &start)? },
                }),
                false => None,
            };
            // a page of its own for every path would leave the server none
            let rules = found.as_ref().map_or_else(Rules::default, |p| Rules { fallback: p.rules.fallback.clone().filter(|_| !served), ..p.rules.clone() });
            let plan = Plan {
                framework: None,
                folder,
                install: said(install),
                build: said(build),
                output,
                cache: found.as_ref().and_then(|p| p.cache),
                rules,
                server,
            };
            let text = workflow(&plan, &branch)?;
            // one that is there is the member's, and stays: it has to fit
            if Tip::of(c, local, repo, &branch)?.file()?.is_some_and(|old| old.contains(SERVER_ARTIFACT) != served) {
                return Err(format!("{FILE} is there already, for a site {} a server: delete it, push, and set the site up again", if served { "without" } else { "with" }));
            }
            // the record first: the build the push below starts finds it
            sites::set_up(c, repo, &label, &branch, plan.rules, plan.server.map(|s| s.start), &fresh)?;
            if let Err(e) = add(c, local, repo, &branch, text.as_bytes(), &fresh) {
                sites::remove(c, repo, &fresh)?;
                return Err(e);
            }
        }
        Change::Build => {
            let at = sites::now(c, repo)?.ok_or("this repository has no site")?;
            if building(local, repo, &at).is_some() {
                return Err("a build is going on already".into());
            }
            crate::queue::built_again(c, local, repo, FILE)?;
        }
        Change::Live { id, hold } => {
            sites::put_live(c, repo, &id, hold, &fresh)?;
        }
        Change::Start { start } => {
            let old = sites::now(c, repo)?.and_then(|n| n.site.server).ok_or("this site has no server")?;
            sites::serve_with(c, repo, Some(started(&old.folder, &start)?), &fresh)?;
        }
        Change::Previews { open } => sites::open_previews(c, repo, open, &fresh)?,
        Change::MineOnly { on } => sites::mine_only(c, repo, on, &fresh)?,
        Change::LetBack => sites::let_back(c, repo, &fresh)?,
        Change::Forget { id } => sites::forget(c, repo, &id, &fresh)?,
        Change::Again { every } => {
            let site = sites::now(c, repo)?.ok_or("this repository has no site")?.site;
            let main = repo::locate(c, repo).0.map(|(_, m)| m.default_branch).ok_or("no such repository")?;
            if site.branch != main {
                return Err(format!("a schedule runs on {main} only, and the site is built from {}", site.branch));
            }
            let tip = Tip::of(c, local, repo, &site.branch)?;
            let old = tip.file()?.ok_or_else(|| format!("{FILE} is gone from {}: add it back first", site.branch))?;
            let cron = every.cron(&site.label);
            let ours = with_schedule(&old, cron.as_deref()).filter(|new| crons(new) == cron.iter().cloned().collect::<Vec<_>>());
            let text = ours.ok_or_else(|| format!("{FILE} has a schedule of its own: change it there"))?;
            let said = if cron.is_some() { "Build the site again on a schedule" } else { "Build the site at pushes only" };
            tip.push(c, local, repo, (&old, &text), said, &fresh)?;
        }
        Change::Remove => {
            sites::remove(c, repo, &fresh)?;
            let _ = std::fs::remove_file(wrong_file(local, repo));
        }
    }
    let at = sites::now(c, repo)?;
    let builds = builds(c, repo)?;
    show(local, repo, &branch, at, &builds)
}

// a push whose build could not start, on the device that was to start it
#[derive(Serialize, Deserialize)]
struct Unbuilt {
    commit: String,
    why: String,
    at: u64,
    tries: u32,
}

fn unbuilt_file(local: &Local, repo: &str) -> std::path::PathBuf {
    note_of(local, "site-unbuilt", repo)
}

fn unbuilt(local: &Local, repo: &str) -> Result<Option<Unbuilt>, String> {
    let Some(b) = kept::read(&unbuilt_file(local, repo)).map_err(|e| e.to_string())? else { return Ok(None) };
    serde_json::from_slice(&b).map(Some).map_err(|e| format!("the site's build that did not start: {e}"))
}

/// Keeps why the build of a push to the default branch could not start; with
/// no `why` it could, or there is none.
pub(crate) fn note_unbuilt(local: &Local, repo: &str, commit: &str, why: Option<&str>) -> Result<(), String> {
    let to = unbuilt_file(local, repo);
    let Some(why) = why else {
        return match std::fs::remove_file(&to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    };
    let tries = unbuilt(local, repo)?.filter(|u| u.commit == commit).map_or(0, |u| u.tries.saturating_add(1));
    std::fs::create_dir_all(local.dir.join("site-unbuilt")).map_err(|e| e.to_string())?;
    let u = Unbuilt { commit: commit.into(), why: why.chars().take(500).collect(), at: crate::repo::now(), tries };
    kept::write(&to, &serde_json::to_vec(&u).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    crate::app::tell_moved(repo);
    Ok(())
}

/// The repositories with a push that waits for its site's build to start.
pub fn unbuilts(local: &Local) -> Result<Vec<String>, String> {
    let there = match std::fs::read_dir(local.dir.join("site-unbuilt")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        there => there.and_then(Iterator::collect::<Result<Vec<_>, _>>).map_err(|e| format!("the sites' builds that did not start: {e}"))?,
    };
    Ok(there.iter().filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(NOTE)?.to_string())).filter(|n| commonty_git_core::name::repo_ok(n.as_bytes())).collect())
}

/// Starts the build of a push that could not start when it was pushed: soon
/// at first, then ever more seldom, down to four times a day.
pub fn build_unbuilt(c: &mut dyn Storage, local: &Local, repo: &str, at: u64) -> Result<usize, String> {
    let Some(u) = unbuilt(local, repo)? else { return Ok(0) };
    let wait = (60 << u.tries.min(9)).min(6 * 60 * 60);
    // one dated ahead was written by a clock since put right
    if (u.at..u.at.saturating_add(wait)).contains(&at) {
        return Ok(0);
    }
    // a newer push had its own build raised where it was made, and another
    // device may have built this one
    let site = sites::now(c, repo)?;
    let (l, _) = local.fill(c, repo)?;
    let waits = site.is_some_and(|n| l.target(&format!("refs/heads/{}", n.site.branch)).as_ref() == Some(&u.commit) && n.deployments.iter().all(|d| d.commit != u.commit));
    if !waits {
        return note_unbuilt(local, repo, &u.commit, None).map(|_| 0);
    }
    crate::queue::pushed_again(c, local, repo, FILE)
}

/// The addresses the member's repositories have sites at.
pub fn labels(c: &mut dyn Storage) -> Vec<String> {
    let repos: Vec<String> = repo::list(c).into_iter().map(|m| m.repo).collect();
    repos.iter().filter_map(|r| sites::now(c, r).ok().flatten()).map(|n| n.site.label).collect()
}

/// The addresses of the member's sites, and those of sites that were taken
/// down; an error where one does not read.
pub fn addresses(c: &mut dyn Storage) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let (mut up, mut down) = (BTreeSet::new(), BTreeSet::new());
    for repo in repo::list(c).into_iter().map(|m| m.repo) {
        match sites::now(c, &repo)? {
            Some(n) => up.insert(n.site.label),
            None => sites::gone(c, &repo).is_some_and(|l| down.insert(l)),
        };
    }
    Ok((up, down))
}

/// Every name in DNS each of the member's sites is to have, its open previews'
/// too, while each has a record of its own (docs/design/sites.md, Under
/// commonty.org for now). A site taken down, not live yet or on My hardware
/// only has none; an error where one does not read.
pub fn hosts(c: &mut dyn Storage) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let (mut up, mut down) = (BTreeMap::new(), BTreeSet::new());
    for repo in repo::list(c).into_iter().map(|m| m.repo) {
        match sites::now(c, &repo)? {
            Some(n) => {
                let open = n.live.previews.keys().filter(|_| n.site.open_previews).map(|pr| format!("pr-{pr}--{}", n.site.label));
                let all = n.live.production.iter().map(|_| n.site.label.clone()).chain(open).filter(|_| !n.site.mine_only).collect();
                up.insert(n.site.label, all);
            }
            None => down.extend(sites::gone(c, &repo)),
        }
    }
    for label in down {
        up.entry(label).or_default();
    }
    Ok(up)
}

/// Ends the previews of pull requests that are closed or merged.
pub fn end_previews(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<(), String> {
    let Some(at) = sites::now(c, repo)? else { return Ok(()) };
    let shown: BTreeSet<u32> = at.deployments.iter().filter_map(|d| d.pull).collect();
    if shown.is_empty() {
        return Ok(());
    }
    let Some(held) = crate::collabapp::held(c, local, &local.username, repo, false)? else { return Ok(()) };
    let over = |n: &u32| held.fold.threads.iter().any(|t| t.number == u64::from(*n) && (t.state != 0 || t.merged.is_some()));
    let over: Vec<u32> = shown.into_iter().filter(over).collect();
    if over.is_empty() {
        return Ok(());
    }
    let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
    over.into_iter().try_for_each(|pull| sites::close(c, repo, pull, &fresh))
}

// The workflow committed to the branch and pushed as any push is, so its jobs
// are raised by it. One that is there already is the member's own: it is left,
// and built again.
fn add(c: &mut dyn Storage, local: &Local, repo: &str, branch: &str, text: &[u8], fresh: &Fresh) -> Result<(), String> {
    let at = Tip::of(c, local, repo, branch)?;
    if at.file()?.is_none() {
        return at.push(c, local, repo, ("", std::str::from_utf8(text).map_err(|e| e.to_string())?), "Build the site at each push", fresh);
    }
    let before = at.git.rev_parse(&format!("{}^1", at.tip)).unwrap_or_else(|_| commonty_ci_workflow::event::ZERO.into());
    crate::queue::raise(c, local, repo, &[(at.dst, before, at.tip)], &[])
}

/// A branch as it is now, for the site's workflow in it to be changed.
struct Tip {
    git: Git,
    dst: String,
    tip: String,
    listed: BTreeMap<String, String>,
}

impl Tip {
    fn of(c: &mut dyn Storage, local: &Local, repo: &str, branch: &str) -> Result<Tip, String> {
        let (loaded, _) = local.fill(c, repo)?;
        let dst = format!("refs/heads/{branch}");
        let listed: BTreeMap<String, String> = loaded.listing().into_iter().collect();
        let tip = listed.get(&dst).ok_or("push something to the repository first: it is empty")?.clone();
        Ok(Tip { git: Git::at(&local.bare(repo)), dst, tip, listed })
    }

    fn file(&self) -> Result<Option<String>, String> {
        let name = format!("{}:{FILE}", self.tip);
        if !self.git.cmd().args(["cat-file", "-e", &name]).output().map_err(|e| e.to_string())?.status.success() {
            return Ok(None);
        }
        let o = self.git.cmd().args(["cat-file", "blob", &name]).output().map_err(|e| e.to_string())?;
        String::from_utf8(o.stdout).map(Some).map_err(|_| format!("{FILE} is not text"))
    }

    /// The file as `new` in a commit on top, pushed as any push is, so its
    /// jobs are raised by it; nothing when it is so already.
    fn push(self, c: &mut dyn Storage, local: &Local, repo: &str, (old, new): (&str, &str), message: &str, fresh: &Fresh) -> Result<(), String> {
        if old == new {
            return Ok(());
        }
        let after = commit(&self.git, local, &self.tip, new.as_bytes(), message)?;
        let kept = local.kept(repo);
        let updates = [Update { src: Some(after.clone()), dst: self.dst.clone(), force: false }];
        let (answers, _) = repo::push(c, &self.git, repo, &local.username, &updates, &self.listed, fresh, &kept, &|_, _: Option<u64>| false);
        for (_, a) in answers {
            a?;
        }
        local.fill(c, repo)?;
        crate::queue::raise(c, local, repo, &[(self.dst, self.tip, after)], &[])
    }
}

fn commit(git: &Git, local: &Local, tip: &str, text: &[u8], message: &str) -> Result<String, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let index = local.dir.join(format!("site-index-{}", std::process::id()));
    let _ = std::fs::remove_file(&index);
    let who = format!("{}@users.commonty.org", local.username);
    let run = |args: &[&str], input: &[u8]| -> Result<String, String> {
        let mut cmd: Command = git.cmd();
        cmd.args(args).env("GIT_INDEX_FILE", &index).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for role in ["AUTHOR", "COMMITTER"] {
            cmd.env(format!("GIT_{role}_NAME"), &local.username).env(format!("GIT_{role}_EMAIL"), &who);
        }
        let mut child = cmd.spawn().map_err(|e| format!("git: {e}"))?;
        child.stdin.take().ok_or("git takes no input")?.write_all(input).map_err(|e| e.to_string())?;
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&o.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let made = (|| {
        let blob = run(&["hash-object", "-w", "--stdin"], text)?;
        run(&["read-tree", tip], b"")?;
        run(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{FILE}")], b"")?;
        let tree = run(&["write-tree"], b"")?;
        run(&["commit-tree", &tree, "-p", tip, "-m", message], b"")
    })();
    let _ = std::fs::remove_file(&index);
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doubt_is_looked_into_every_six_hours_at_most() {
        let dir = tempfile::tempdir().unwrap();
        let local = Local::new(dir.path(), "ann");
        let due = |repo: &str| doubt_due(&local, repo).unwrap();
        assert!(due("blog") && !due("blog") && due("other"));
        let now = crate::repo::now();
        for at in [now - DOUBT_EVERY, now + 3600] {
            kept::write(&local.dir.join("site-doubts/blog"), at.to_string().as_bytes()).unwrap();
            assert!(due("blog") && !due("blog"), "{at}");
        }
    }

    #[test]
    fn what_a_check_found_is_told_for_a_month() {
        let dir = tempfile::tempdir().unwrap();
        let local = Local::new(dir.path(), "ann");
        assert!(wrong(&local, "blog").unwrap().is_none());
        note_wrong(&local, "blog", "/about").unwrap();
        assert_eq!(wrong(&local, "blog").unwrap().unwrap().path, "/about");
        assert!(wrong(&local, "other").unwrap().is_none());
        let old = serde_json::to_vec(&Wrong { path: "/".into(), at: crate::repo::now() - TOLD }).unwrap();
        kept::write(&wrong_file(&local, "blog"), &old).unwrap();
        assert!(wrong(&local, "blog").unwrap().is_none());
    }

    #[test]
    fn a_repositorys_name_becomes_one_an_address_can_have() {
        for (repo, name) in [("Blog", "blog"), ("my_site.v2", "my-site-v2"), ("--a--b--", "a-b"), ("...", "")] {
            assert_eq!(suggested(repo), name);
        }
    }

    #[test]
    fn a_change_is_read_as_sent_and_no_other_way() {
        let read = |s: &str| serde_json::from_str::<Change>(s).ok().filter(|c| c.check().is_ok());
        assert_eq!(read(r#"{"to":"mineOnly","on":true}"#), Some(Change::MineOnly { on: true }));
        assert_eq!(read(r#"{"to":"remove"}"#), Some(Change::Remove));
        assert_eq!(read(r#"{"to":"mineOnly","on":true,"more":1}"#), None);
        assert_eq!(read(r#"{"to":"forget","id":"../x"}"#), None);
    }
}
