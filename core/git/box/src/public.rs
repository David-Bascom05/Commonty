// What a visitor with no account reads beside the code (docs/design/
// git-public.md): the front page, issues and pull requests with what they
// change, who wrote a line, contributors, a README's pictures and archives.
// Everything here comes from records this box checked; a reader that trusts
// no box checks them again (talk.rs). What makes the box work (archives,
// blame, a pull request's diff) runs a few at once, for a repository and for
// a visitor too, and never without end.

use crate::http::{client_of, err, from_view, json_out, now, read, repo_name, served, Sending};
use crate::scan::{Entry, Shared};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use commonty_git::collabapp;
use commonty_git::record::hex;
use commonty_git_core::collab::Thread;
use commonty_git_view::search::Card;
use commonty_git_view::{as_text, clean_path, Error, Repo};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;

type App = Arc<Shared>;

// on the front page: repositories, how many of them one member's, topics, members
const HOME_REPOS: usize = 6;
const HOME_EACH: usize = 2;
const HOME_TOPICS: usize = 12;
const HOME_MEMBERS: usize = 8;
// issues or pull requests in one answer
const PAGE: usize = 50;
// repositories in a member's starred list
const MOST_STARRED: usize = 500;

// work done with git for visitors, at once: in all, for one repository, for
// one visitor; how long an answer may take, and an archive
const MOST_WORKS: usize = 8;
const MOST_WORKS_REPO: usize = 4;
const MOST_WORKS_CLIENT: usize = 2;
const WORK_WAIT: Duration = Duration::from_secs(5);
const WORK_TIME: Duration = Duration::from_secs(10);
const ARCHIVE_TIME: Duration = Duration::from_secs(900);
// a file whose lines are given their writers, and a picture, at most
const MOST_BLAME: u64 = 512 * 1024;
const MOST_IMAGE: u64 = 10 << 20;
const MOST_PULL_COMMITS: usize = 250;

static WORKS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(MOST_WORKS);

// a place among the work going on, given back when dropped
struct Work {
    _slot: tokio::sync::SemaphorePermit<'static>,
    _counted: Sending,
}

// one more for this repository and this visitor, unless either has its share
fn places(repo: &str, client: &str) -> Option<Sending> {
    Sending::take(vec![(format!("work {repo}"), MOST_WORKS_REPO), (format!("work client {client}"), MOST_WORKS_CLIENT)])
}

async fn work(e: &Entry, headers: &HeaderMap) -> Result<Work, Response> {
    let busy = || err(StatusCode::SERVICE_UNAVAILABLE, "busy: try again");
    let client = client_of(headers);
    let counted = places(&format!("{}/{}", e.card.owner, e.card.name), &client).ok_or_else(busy)?;
    match tokio::time::timeout(WORK_WAIT, WORKS.acquire()).await {
        Ok(Ok(slot)) => Ok(Work { _slot: slot, _counted: counted }),
        _ => Err(busy()),
    }
}

// git on one served repository, reading `beside`'s objects too when given,
// with nothing of this machine's settings
fn git(dir: &FsPath, beside: Option<&FsPath>, args: &[&str]) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("git");
    c.arg("--git-dir")
        .arg(dir)
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", "/nonexistent")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(b) = beside {
        c.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", b.join("objects"));
    }
    c
}

// what git answers, within WORK_TIME and `most` bytes; None when it failed
async fn git_out(mut cmd: tokio::process::Command, most: u64) -> Option<Vec<u8>> {
    let mut child = cmd.spawn().ok()?;
    let mut out = Vec::new();
    let mut pipe = child.stdout.take()?.take(most + 1);
    let all = async {
        pipe.read_to_end(&mut out).await.ok()?;
        if out.len() as u64 > most {
            return None;
        }
        child.wait().await.ok().filter(|s| s.success())
    };
    tokio::time::timeout(WORK_TIME, all).await.ok()??;
    Some(out)
}

// ---- the front page

// Repositories changed lately, the topics in use and the members who have
// public repositories: one small answer, however many there are. A time in
// the future (a writer picks it) puts a repository last, not first, and one
// member has at most two of the places.
pub async fn home(State(app): State<App>) -> Response {
    let s = app.served.read().unwrap_or_else(|e| e.into_inner());
    let soon = now() + 3600;
    let when = |c: &Card| if c.updated > soon { 0 } else { c.updated };
    let mut cards: Vec<&Card> = s.repos.values().map(|e| &e.card).collect();
    cards.sort_by(|a, b| when(b).cmp(&when(a)).then_with(|| (&a.owner, &a.name).cmp(&(&b.owner, &b.name))));
    let mut topics: BTreeMap<&str, usize> = BTreeMap::new();
    let mut members: BTreeMap<&str, usize> = BTreeMap::new();
    let mut order: Vec<&str> = Vec::new();
    let mut recent = Vec::new();
    for c in &cards {
        let n = members.entry(&c.owner).or_default();
        *n += 1;
        if *n == 1 {
            order.push(&c.owner);
        }
        if *n <= HOME_EACH && recent.len() < HOME_REPOS && (c.commits > 0 || c.branches > 0) {
            recent.push(*c);
        }
        for t in &c.topics {
            *topics.entry(t).or_default() += 1;
        }
    }
    let mut starred: Vec<&Card> = cards.iter().copied().filter(|c| c.stars > 0).collect();
    starred.sort_by_key(|c| std::cmp::Reverse(c.stars));
    starred.truncate(HOME_REPOS);
    let mut topics: Vec<(&str, usize)> = topics.into_iter().collect();
    topics.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    topics.truncate(HOME_TOPICS);
    json_out(
        StatusCode::OK,
        json!({
            "total": cards.len(),
            "recent": recent,
            "starred": starred,
            "topics": topics.iter().map(|(t, n)| json!({ "name": t, "repos": n })).collect::<Vec<_>>(),
            "members": order.iter().take(HOME_MEMBERS).map(|o| json!({ "name": o, "repos": members[o] })).collect::<Vec<_>>(),
        }),
    )
}

// ---- stars

// A repository's stars as their writers signed them, with the writers'
// accounts: a reader counts those that check out, not this box's word
pub async fn stars(State(app): State<App>, headers: HeaderMap, Path((o, r)): Path<(String, String)>, Query(a): Query<Which>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    // each star is a file to read: among the work a visitor may ask for
    let work = match work(&e, &headers).await {
        Ok(w) => w,
        Err(x) => return x,
    };
    let base = format!("git/pub/{}/talk/", commonty_git_core::name::repo_key(repo_name(&r)));
    let answer = tokio::task::spawn_blocking(move || {
        let mut batches = Vec::new();
        let mut accounts = BTreeMap::new();
        let mut left = BTreeMap::new();
        let _work = work;
        let (page, more) = e.talk.stars_page(a.page.max(1));
        for (id, who) in page {
            let who = hex(who);
            let star = e.kept.0.get(&format!("{base}{id}")).ok().filter(|b| b.len() <= crate::talk::MOST_STAR);
            if let (Some(b), Some(acc)) = (star, e.talk.accounts.get(&who)) {
                batches.push(hex(&b));
                if let Some(l) = e.left.get(&who) {
                    left.insert(who.clone(), l.iter().map(|l| hex(l)).collect::<Vec<_>>());
                }
                accounts.insert(who, hex(acc));
            }
        }
        json!({ "total": e.card.stars, "batches": batches, "accounts": accounts, "left": left, "more": more })
    })
    .await;
    match answer {
        Ok(v) => json_out(StatusCode::OK, v),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "the stars did not load"),
    }
}

// the public repositories a member starred, unless they keep that list to
// themselves; newest star first
pub async fn user_stars(State(app): State<App>, Path(o): Path<String>) -> Response {
    let s = app.served.read().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<(u64, &Card)> = Vec::new();
    for e in s.repos.values() {
        let Some(k) = e.people.iter().find(|(_, n)| **n == o).map(|(k, _)| *k) else { continue };
        if let Ok(i) = e.talk.shown.stars.binary_search_by_key(&k, |s| s.who) {
            let star = e.talk.shown.stars[i];
            if star.listed {
                out.push((star.time, &e.card));
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| (&a.1.owner, &a.1.name).cmp(&(&b.1.owner, &b.1.name))));
    json_out(StatusCode::OK, json!(out.into_iter().take(MOST_STARRED).map(|(_, c)| c).collect::<Vec<_>>()))
}

// ---- issues and pull requests

// what the repository takes from people who are not in it: a repository
// without an id has no place for issues yet
pub fn takes(e: &Entry) -> &'static str {
    match (e.rid, e.talk.shown.posting) {
        (None, _) => "none",
        (_, 0) => "members",
        _ => "people",
    }
}

// a repository's card, with how many issues and pull requests are open
pub fn card(e: &Entry) -> Value {
    let mut v = serde_json::to_value(&e.card).unwrap_or(Value::Null);
    let open = |kind| collabapp::list_of(&e.talk.shown.threads, kind, "open", &BTreeMap::new(), 0, 0)["open"].clone();
    v["openIssues"] = open("issue");
    v["openPulls"] = open("pull");
    v["takes"] = json!(takes(e));
    v
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Which {
    kind: String,
    state: String,
    page: usize,
}

pub async fn issues(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<Which>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let kind = if a.kind == "pull" { "pull" } else { "issue" };
    let state = if a.state == "closed" { "closed" } else { "open" };
    let page = a.page.clamp(1, 10_000);
    let mut v = collabapp::list_of(&e.talk.shown.threads, kind, state, &e.people, (page - 1) * PAGE, PAGE);
    v["page"] = json!(page);
    v["pages"] = json!(v[state].as_u64().unwrap_or(0).div_ceil(PAGE as u64).max(1));
    v["takes"] = json!(takes(&e));
    json_out(StatusCode::OK, v)
}

pub fn thread_of(e: &Entry, number: u64) -> Option<&Thread> {
    e.talk.shown.threads.iter().find(|t| t.number == number && t.hidden != 2)
}

const NO_THREAD: &str = "no such issue or pull request";

pub async fn issue(State(app): State<App>, Path((o, r, n)): Path<(String, String, u64)>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let Some(t) = thread_of(&e, n) else {
        return err(StatusCode::NOT_FOUND, NO_THREAD);
    };
    let mut v = collabapp::thread_json(t, &e.people);
    // what the owner hid is not sent, only that there was something
    if t.hidden != 0 {
        v["body"] = json!("");
    }
    for c in v["comments"].as_array_mut().into_iter().flatten().filter(|c| c["hidden"] != 0) {
        c["text"] = json!("");
    }
    if let Some(last) = t.revisions.last() {
        v["checks"] = e.checks.get(&hex(&last.head)).cloned().unwrap_or(json!([]));
    }
    v["takes"] = json!(takes(&e));
    json_out(StatusCode::OK, v)
}

// What a pull request changes: its commits, and its files against where it
// left its base. A fork's commits are in the fork as served here; once its
// branch is gone and nothing else reaches them, the answer says so.
pub async fn pull_diff(State(app): State<App>, Path((o, r, n)): Path<(String, String, u64)>, headers: HeaderMap) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let Some(t) = thread_of(&e, n) else {
        return err(StatusCode::NOT_FOUND, NO_THREAD);
    };
    let Some(rev) = t.revisions.last() else {
        return err(StatusCode::NOT_FOUND, "not a pull request");
    };
    let (head, base) = (hex(&rev.head), hex(&rev.base));
    let gone = || json_out(StatusCode::OK, json!({ "gone": true, "commits": [], "files": [], "truncated": false }));
    if ![&head, &base].iter().all(|x| x.len() == 40 || x.len() == 64) {
        return gone();
    }
    let mut dirs: Vec<PathBuf> = vec![e.dir.clone()];
    if let Some((k, name)) = t.head.as_ref().and_then(|h| h.fork.as_ref()) {
        let name = String::from_utf8_lossy(name).into_owned();
        if let Some(f) = e.people.get(k).and_then(|u| app.entry(u, &name)).filter(|f| f.owner == *k) {
            dirs.push(f.dir);
        }
    }
    let _work = match work(&e, &headers).await {
        Ok(w) => w,
        Err(x) => return x,
    };
    let h = head.clone();
    let holds = tokio::task::spawn_blocking(move || dirs.into_iter().find(|d| Repo::open(d).and_then(|r| r.resolve(Some(&h), "")).is_ok())).await;
    let Ok(Some(dir)) = holds else { return gone() };
    let beside = (dir != e.dir).then_some(e.dir.as_path());
    let line = |b: Vec<u8>| String::from_utf8_lossy(&b).trim().to_string();
    let Some(from) = git_out(git(&dir, beside, &["merge-base", &base, &head]), 256).await.map(line) else { return gone() };
    let most = format!("--max-count={MOST_PULL_COMMITS}");
    let ids = git_out(git(&dir, beside, &["rev-list", &most, &head, "--not", &from]), 1 << 20).await.map(line).unwrap_or_default();
    let got = tokio::task::spawn_blocking(move || -> Result<Value, Error> {
        let repo = Repo::open(&dir)?;
        let mut commits = Vec::new();
        for id in ids.lines() {
            commits.push(repo.summary(gix::ObjectId::from_hex(id.as_bytes()).map_err(|e| Error::Failed(e.to_string()))?)?);
        }
        let (files, truncated) = repo.diff_between(&from, &head)?;
        Ok(json!({ "gone": false, "from": from, "head": head, "commits": commits, "files": files, "truncated": truncated }))
    })
    .await;
    match got {
        Ok(Ok(v)) => json_out(StatusCode::OK, v),
        Ok(Err(Error::NotFound(_))) => gone(),
        Ok(Err(x)) => from_view(x),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "the read failed"),
    }
}

// ---- code

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct File {
    #[serde(rename = "ref")]
    reference: Option<String>,
    path: String,
}

// Who last changed each line of a file: runs of lines, each with its commit
pub async fn blame(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<File>, headers: HeaderMap) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let (dir, default) = (e.dir.clone(), e.card.default_branch.clone());
    let found = tokio::task::spawn_blocking(move || -> Result<_, Error> {
        let repo = Repo::open(&dir)?;
        let (_, commit) = repo.resolve(a.reference.as_deref(), &default)?;
        let path = clean_path(&a.path)?.join("/");
        let bytes = repo.raw_within(Some(&commit.to_string()), "", &path, MOST_BLAME)?;
        let text = as_text(&bytes).ok_or_else(|| Error::Bad("not a text file".into()))?.to_string();
        Ok((commit.to_string(), path, text))
    })
    .await;
    let (commit, path, text) = match found {
        Ok(Ok(x)) => x,
        Ok(Err(x)) => return from_view(x),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "the read failed"),
    };
    let _work = match work(&e, &headers).await {
        Ok(w) => w,
        Err(x) => return x,
    };
    let Some(out) = git_out(git(&e.dir, None, &["blame", "--porcelain", &commit, "--", &path]), 64 << 20).await else {
        return err(StatusCode::SERVICE_UNAVAILABLE, "this file's history took too long to read");
    };
    json_out(
        StatusCode::OK,
        json!({ "commit": commit, "path": path, "lines": text.lines().collect::<Vec<_>>(), "runs": blame_runs(&String::from_utf8_lossy(&out)) }),
    )
}

// git blame --porcelain, as runs of lines: a header "<commit> <old> <new>
// [<lines>]", the commit's fields the first time it is named, then the line
// after a tab
pub fn blame_runs(out: &str) -> Vec<Value> {
    let mut commits: BTreeMap<String, (String, i64, String)> = BTreeMap::new();
    let mut runs: Vec<(String, u64, u64)> = Vec::new();
    let mut at = String::new();
    for l in out.lines() {
        if l.starts_with('\t') {
            continue;
        }
        let (k, v) = l.split_once(' ').unwrap_or((l, ""));
        if k.len() >= 40 && k.bytes().all(|b| b.is_ascii_hexdigit()) {
            at = k.to_string();
            commits.entry(at.clone()).or_default();
            let n: Vec<u64> = v.split(' ').filter_map(|x| x.parse().ok()).collect();
            if let [_, start, count] = n[..] {
                match runs.last_mut() {
                    Some((c, s, m)) if *c == at && *s + *m == start => *m += count,
                    _ => runs.push((at.clone(), start, count)),
                }
            }
            continue;
        }
        let Some(c) = commits.get_mut(&at) else { continue };
        match k {
            "author" => c.0 = v.to_string(),
            "author-time" => c.1 = v.parse().unwrap_or(0),
            "summary" => c.2 = v.to_string(),
            _ => {}
        }
    }
    runs.iter()
        .map(|(id, start, count)| {
            let (author, time, summary) = &commits[id];
            json!({ "id": id, "start": start, "count": count, "author": author, "time": time, "summary": summary })
        })
        .collect()
}

// a repository's contributors, by the commit they were counted at
static PEOPLE: Mutex<BTreeMap<PathBuf, (String, Value)>> = Mutex::new(BTreeMap::new());
const MOST_PEOPLE_KEPT: usize = 512;
const MOST_PEOPLE: usize = 500;
const MOST_DAYS: usize = 374;

pub async fn contributors(State(app): State<App>, Path((o, r)): Path<(String, String)>, headers: HeaderMap) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => {
            // the whole history is read, unless it was for this commit
            let work = match work(&e, &headers).await {
                Ok(w) => w,
                Err(x) => return x,
            };
            read(e, move |repo, e| {
                // held until the read ends, also when the visitor has gone
                let _work = work;
                let (_, commit) = repo.resolve(None, &e.card.default_branch)?;
                let id = commit.to_string();
                if let Some((_, v)) = PEOPLE.lock().unwrap_or_else(|e| e.into_inner()).get(&e.dir).filter(|(c, _)| *c == id) {
                    return Ok(v.clone());
                }
                let about = repo.about(None, &e.card.default_branch)?;
                let all = &about.contributors;
                // the last year of days, by the reader's own clock
                let days = &about.days[about.days.len().saturating_sub(MOST_DAYS)..];
                let v = json!({ "total": all.len(), "contributors": all.iter().take(MOST_PEOPLE).collect::<Vec<_>>(), "days": days });
                let mut kept = PEOPLE.lock().unwrap_or_else(|e| e.into_inner());
                if kept.len() >= MOST_PEOPLE_KEPT {
                    kept.clear();
                }
                kept.insert(e.dir.clone(), (id, v.clone()));
                Ok(v)
            })
            .await
        }
        Err(x) => x,
    }
}

// the kind of picture these bytes are, by what they start with; an SVG by
// its name, as it is text
fn image_kind(path: &str, b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else if path.to_ascii_lowercase().ends_with(".svg") && as_text(b).is_some() {
        Some("image/svg+xml")
    } else {
        None
    }
}

// A picture of the repository, for its README. Only a real picture; opened
// by itself it is a download in a sandbox, so an SVG never runs here (in an
// <img> a browser runs nothing of it)
pub async fn image(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<File>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let path = a.path.clone();
    let got = tokio::task::spawn_blocking(move || Repo::open(&e.dir)?.raw_within(a.reference.as_deref(), &e.card.default_branch, &a.path, MOST_IMAGE)).await;
    let bytes = match got {
        Ok(Ok(b)) => b,
        Ok(Err(x)) => return from_view(x),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "the read failed"),
    };
    match image_kind(&path, &bytes) {
        Some(kind) => download(Body::from(bytes), kind, None),
        None => err(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not a picture"),
    }
}

// Bytes of a repository, never a page of this origin, and kept by no cache:
// a repository gone private serves nothing more of it from anywhere
fn download(body: Body, kind: &'static str, name: Option<&str>) -> Response {
    let mut resp = Response::new(body);
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    let how = name.map_or("attachment".to_string(), |n| format!("attachment; filename=\"{n}\""));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&how).unwrap_or(HeaderValue::from_static("attachment")));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

// /<owner>/<repo>/archive/<branch, tag or commit>.zip or .tar.gz: the files
// at that commit under one folder, made as it is sent
pub async fn archive(State(app): State<App>, Path((o, r, file)): Path<(String, String, String)>, headers: HeaderMap) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let (reference, format, kind) = if let Some(x) = file.strip_suffix(".tar.gz") {
        (x, "tar.gz", "application/gzip")
    } else if let Some(x) = file.strip_suffix(".zip") {
        (x, "zip", "application/zip")
    } else {
        return err(StatusCode::NOT_FOUND, "an archive is .zip or .tar.gz");
    };
    if reference.is_empty() {
        return err(StatusCode::NOT_FOUND, "no branch, tag or commit named");
    }
    let (dir, asked) = (e.dir.clone(), reference.to_string());
    let commit = match tokio::task::spawn_blocking(move || Repo::open(&dir)?.resolve(Some(&asked), "")).await {
        Ok(Ok((_, c))) => c.to_string(),
        Ok(Err(x)) => return from_view(x),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "the read failed"),
    };
    let plain: String = format!("{}-{reference}", repo_name(&e.card.name))
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' })
        .collect();
    let work = match work(&e, &headers).await {
        Ok(w) => w,
        Err(x) => return x,
    };
    let mut cmd = git(&e.dir, None, &["archive", &format!("--format={format}"), &format!("--prefix={plain}/"), &commit]);
    let Ok(mut child) = cmd.spawn() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "git is not here");
    };
    let Some(out) = child.stdout.take() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "git gave no output");
    };
    // a visitor gone closes the pipe, which ends git; one that stops reading
    // is let go at the end of its time
    tokio::spawn(async move {
        let _work = work;
        if tokio::time::timeout(ARCHIVE_TIME, child.wait()).await.is_err() {
            let _ = child.kill().await;
        }
    });
    download(Body::from_stream(tokio_util::io::ReaderStream::new(out)), kind, Some(&format!("{plain}.{format}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blame_reads_runs_of_lines() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let out = format!(
            "{a} 1 1 2\nauthor Ann\nauthor-time 5\nsummary First\nfilename x\n\tone\n{a} 2 2\n\t{b} 9 9 9\n{b} 1 3 1\nauthor Bob\nauthor-time 6\nsummary Second line\nfilename x\n\tthree\n{a} 3 4 1\n\tfour\n"
        );
        let r = blame_runs(&out);
        let brief: Vec<_> = r.iter().map(|x| (x["author"].as_str().unwrap(), x["start"].as_u64().unwrap(), x["count"].as_u64().unwrap())).collect();
        assert_eq!(brief, [("Ann", 1, 2), ("Bob", 3, 1), ("Ann", 4, 1)]);
        assert_eq!(r[1]["summary"], "Second line");
    }

    #[test]
    fn one_visitor_or_one_repository_never_takes_all_the_work() {
        let a1 = places("t/one", "a");
        let a2 = places("t/one", "a");
        assert!(a1.is_some() && a2.is_some());
        assert!(places("t/two", "a").is_none(), "a visitor has two");
        let b = [places("t/one", "b"), places("t/one", "b")];
        assert!(b.iter().all(Option::is_some));
        assert!(places("t/one", "c").is_none(), "a repository has four");
        drop(a1);
        assert!(places("t/one", "c").is_some());
    }

    #[test]
    fn only_pictures_are_pictures() {
        assert_eq!(image_kind("a.png", b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(image_kind("a.png", b"<html><script>"), None);
        assert_eq!(image_kind("a.html", b"<svg>"), None);
        assert_eq!(image_kind("A.SVG", b"<svg/>"), Some("image/svg+xml"));
    }
}
