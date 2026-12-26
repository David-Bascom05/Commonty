// What the box answers on git.<domain>, read-only and anonymous: git's smart
// HTTP for cloning and fetching (git http-backend does it), Git LFS's batch
// API for the large files (downloads only), and the pages' JSON API
// (docs/design/git.md, API). Pushing is never here: it needs the owner's
// key, through storage.

use crate::{pages, public};
use crate::scan::{Entry, Shared};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use commonty_git_view::search::RepoHits;
use commonty_git_view::{Error, Repo, RefInfo};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

// a fetch's request body, at most (its wants and haves)
const MOST_BODY: usize = 64 << 20;

type App = Arc<Shared>;

pub fn router(app: App) -> Router {
    crate::registry::routes(Router::new())
        .route("/api/v1/health", get(readiness))
        .route("/{owner}/{repo}/info/refs", get(info_refs))
        .route("/{owner}/{repo}/git-upload-pack", post(upload_pack))
        .route("/{owner}/{repo}/git-receive-pack", post(receive_pack))
        .route(
            "/{owner}/{repo}/info/lfs/objects/batch",
            post(lfs_batch).layer(DefaultBodyLimit::max(MOST_BATCH_BODY)),
        )
        .route("/{owner}/{repo}/info/lfs/objects/{oid}", get(lfs_object))
        .route("/api/v1/repos/{owner}/{repo}", get(repo_card))
        .route("/api/v1/repos/{owner}/{repo}/branches", get(branches))
        .route("/api/v1/repos/{owner}/{repo}/tags", get(tags))
        .route("/api/v1/repos/{owner}/{repo}/tree", get(tree))
        .route("/api/v1/repos/{owner}/{repo}/blob", get(blob))
        .route("/api/v1/repos/{owner}/{repo}/raw", get(raw))
        .route("/api/v1/repos/{owner}/{repo}/readme", get(readme))
        .route("/api/v1/repos/{owner}/{repo}/commits", get(commits))
        .route("/api/v1/repos/{owner}/{repo}/commit/{id}", get(commit))
        .route("/api/v1/repos/{owner}/{repo}/last", get(last))
        .route("/api/v1/repos/{owner}/{repo}/paths", get(paths))
        .route("/api/v1/repos/{owner}/{repo}/runs", get(runs))
        .route("/api/v1/repos/{owner}/{repo}/releases", get(releases))
        .route("/api/v1/repos/{owner}/{repo}/talk", get(talk_list))
        .route("/api/v1/repos/{owner}/{repo}/tips", get(tips))
        .route("/api/v1/repos/{owner}/{repo}/talk/{id}", get(talk_batch))
        .route("/api/v1/repos/{owner}/{repo}/account/{key}", get(talk_account))
        .route("/api/v1/home", get(public::home))
        .route("/api/v1/repos/{owner}/{repo}/issues", get(public::issues))
        .route("/api/v1/repos/{owner}/{repo}/issues/{number}", get(public::issue))
        .route("/api/v1/repos/{owner}/{repo}/issues/{number}/diff", get(public::pull_diff))
        .route("/api/v1/repos/{owner}/{repo}/blame", get(public::blame))
        .route("/api/v1/repos/{owner}/{repo}/contributors", get(public::contributors))
        .route("/api/v1/repos/{owner}/{repo}/image", get(public::image))
        .route("/{owner}/{repo}/archive/{*file}", get(public::archive))
        .route("/{owner}/{repo}/commits.atom", get(pages::commits_feed))
        .route("/{owner}/{repo}/releases.atom", get(pages::releases_feed))
        .route("/{owner}/{repo}/releases/latest", get(newest_release))
        .route("/{owner}/{repo}/releases/latest/download/{name}", get(newest_file))
        .route("/{owner}/{repo}/releases/download/{*file}", get(release_file))
        .route("/robots.txt", get(pages::robots))
        .route("/sitemap.xml", get(pages::sitemap))
        .route("/_/{*file}", get(pages::site_file))
        .route("/api/v1/repos/{owner}/{repo}/stars", get(public::stars))
        .route("/api/v1/users/{owner}/repos", get(user_repos))
        .route("/api/v1/users/{owner}/stars", get(public::user_stars))
        .route("/api/v1/search/repos", get(search_repos))
        .route("/api/v1/search/code", get(search_code))
        .fallback(pages::page)
        .layer(DefaultBodyLimit::max(MOST_BODY))
        .with_state(app)
}

async fn readiness(State(app): State<App>) -> Response {
    if app.scanned.load(std::sync::atomic::Ordering::Acquire) {
        json_out(StatusCode::OK, json!({"schema":1,"ready":true}))
    } else {
        json_out(StatusCode::SERVICE_UNAVAILABLE, json!({"schema":1,"ready":false}))
    }
}

pub(crate) fn err(code: StatusCode, why: &str) -> Response {
    json_out(code, json!({ "error": why }))
}

// JSON for anyone: no cookies are ever set or read, so any page may ask
pub(crate) fn json_out(code: StatusCode, v: Value) -> Response {
    let mut r = (code, Json(v)).into_response();
    let h = r.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    r
}

pub(crate) fn from_view(e: Error) -> Response {
    match e {
        Error::NotFound(s) => err(StatusCode::NOT_FOUND, &s),
        Error::Bad(s) => err(StatusCode::BAD_REQUEST, &s),
        Error::Failed(s) => {
            eprintln!("commonty-git-box: {s}");
            err(StatusCode::INTERNAL_SERVER_ERROR, "the repository could not be read")
        }
    }
}

pub(crate) fn repo_name(r: &str) -> &str {
    match r.len().checked_sub(4) {
        Some(n) if r.is_char_boundary(n) && r[n..].eq_ignore_ascii_case(".git") => &r[..n],
        _ => r,
    }
}

pub(crate) fn served(app: &App, owner: &str, repo: &str) -> Result<Entry, Response> {
    app.entry(owner, repo_name(repo))
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such public repository"))
}

// a read of one repository, off the async threads
pub(crate) async fn read<T: serde::Serialize + Send + 'static>(
    e: Entry,
    f: impl FnOnce(&Repo, &Entry) -> Result<T, Error> + Send + 'static,
) -> Response {
    let r = tokio::task::spawn_blocking(move || {
        let repo = Repo::open(&e.dir)?;
        f(&repo, &e)
    })
    .await;
    match r {
        Ok(Ok(v)) => json_out(StatusCode::OK, serde_json::to_value(v).unwrap_or(Value::Null)),
        Ok(Err(e)) => from_view(e),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "the read failed"),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct At {
    #[serde(rename = "ref")]
    reference: Option<String>,
    path: Option<String>,
    limit: Option<usize>,
    after: Option<String>,
    q: Option<String>,
    page: Option<usize>,
    owner: Option<String>,
    repo: Option<String>,
    sort: Option<String>,
}

// Issues, pull requests and comments (git.md, Collaboration): the
// repository's id, the batches taken in and their writers; readers fetch each
// batch and check it all themselves (commonty_git::talk)
// The owner's signed tip records of the branches served, and the owner's
// account chain to check their signers against: a reader trusts none of
// this box's word, only the owner's signatures
async fn tips(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => json_out(
            StatusCode::OK,
            json!({
                "owner": commonty_git::record::hex(&e.owner),
                "account": e.space.0.get(crate::talk::ACCOUNT).ok().map(|b| commonty_git::record::hex(&b)),
                "tips": e.tips.iter().map(|t| commonty_git::record::hex(t)).collect::<Vec<_>>(),
            }),
        ),
        Err(x) => x,
    }
}

async fn talk_list(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => json_out(
            StatusCode::OK,
            json!({
                "rid": e.rid.map(|x| commonty_git::record::hex(&x)),
                "owner": commonty_git::record::hex(&e.owner),
                "meta": commonty_git::record::hex(&e.meta),
                "batches": *e.talk.batches,
                "writers": e.talk.accounts.keys().collect::<Vec<_>>(),
            }),
        ),
        Err(x) => x,
    }
}

fn bytes_out(b: Vec<u8>) -> Response {
    let mut r = (StatusCode::OK, b).into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    r
}

async fn talk_batch(State(app): State<App>, Path((o, r, id)): Path<(String, String, String)>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    if !e.talk.batches.contains(&id) {
        return err(StatusCode::NOT_FOUND, "no such batch");
    }
    let name = format!("git/pub/{}/talk/{id}", commonty_git_core::name::repo_key(repo_name(&r)));
    match e.kept.0.get(&name) {
        Ok(b) => bytes_out(b),
        Err(_) => err(StatusCode::NOT_FOUND, "no such batch"),
    }
}

async fn talk_account(State(app): State<App>, Path((o, r, k)): Path<(String, String, String)>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    match e.talk.accounts.get(&k) {
        Some(b) => bytes_out(b.clone()),
        None => err(StatusCode::NOT_FOUND, "no such writer here"),
    }
}

async fn repo_card(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => json_out(StatusCode::OK, public::card(&e)),
        Err(x) => x,
    }
}

// The repository's CI runs, newest first (docs/design/ci.md, Logs): each
// output with where it is read, once this box has checked its bytes
async fn runs(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let base = format!("{}/{}/{}.git/info/lfs/objects", app.public_url, e.card.owner, e.card.name);
    let out: Vec<Value> = e
        .runs
        .iter()
        .map(|run| {
            json!({
                "run": run.run,
                "commit": run.commit,
                "workflow": run.workflow,
                "job": run.job,
                "conclusion": run.conclusion,
                "started": run.started,
                "finished": run.finished,
                "outputs": run.outputs.iter().map(|x| json!({
                    "name": x.name,
                    "kind": match x.kind {
                        commonty_git::record::OutputKind::Log => "log",
                        commonty_git::record::OutputKind::Artifact => "artifact",
                    },
                    "oid": x.oid,
                    "size": x.size,
                    // only what this box found whole is offered
                    "url": e.lfs.contains_key(&x.oid).then(|| format!("{base}/{}", x.oid)),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json_out(StatusCode::OK, json!({ "schema": 1, "runs": out }))
}

// The newest release that is not a pre-release
fn newest(e: &Entry) -> Option<&commonty_git::releases::Release> {
    e.releases.iter().find(|r| !r.prerelease)
}

// Its place on the releases page
async fn newest_release(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let Some(rel) = newest(&e) else { return err(StatusCode::NOT_FOUND, "no release yet") };
    let mut resp = StatusCode::FOUND.into_response();
    // the card's own names and a tag, percent-encoded: never another site
    let to = format!("/{}/{}/releases#{}", e.card.owner, e.card.name, pages::encoded(&rel.tag));
    if let Ok(v) = HeaderValue::from_str(&to) {
        resp.headers_mut().insert(header::LOCATION, v);
    }
    resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

// A release's file at an address that stays: by its tag, or the newest's
async fn newest_file(State(app): State<App>, Path((o, r, name)): Path<(String, String, String)>, headers: HeaderMap) -> Response {
    file_of(&app, &o, &r, &headers, &name, |e| newest(e)).await
}

async fn release_file(State(app): State<App>, Path((o, r, file)): Path<(String, String, String)>, headers: HeaderMap) -> Response {
    // a tag may have slashes, a file's name has none
    let Some((tag, name)) = file.rsplit_once('/') else { return err(StatusCode::NOT_FOUND, "no such file") };
    file_of(&app, &o, &r, &headers, name, |e| e.releases.iter().find(|r| r.tag == tag)).await
}

async fn file_of(app: &App, o: &str, r: &str, headers: &HeaderMap, name: &str, of: impl Fn(&Entry) -> Option<&commonty_git::releases::Release>) -> Response {
    let e = match served(app, o, r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let Some(oid) = of(&e).and_then(|r| r.assets.iter().find(|a| a.name == name)).map(|a| a.oid.clone()) else {
        return err(StatusCode::NOT_FOUND, "no such file in that release");
    };
    let mut resp = send_object(e, oid, headers).await;
    if resp.status() == StatusCode::OK {
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename*=UTF-8''{}", pages::encoded(name))) {
            resp.headers_mut().insert(header::CONTENT_DISPOSITION, v);
        }
    }
    resp
}

// The repository's published releases, newest first (docs/design/ci.md,
// Releases): each file with where it is read, once this box has checked it
async fn releases(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let base = format!("{}/{}/{}.git/info/lfs/objects", app.public_url, e.card.owner, e.card.name);
    let out: Vec<Value> = e
        .releases
        .iter()
        .map(|rel| {
            json!({
                "tag": rel.tag,
                "commit": rel.commit,
                "name": rel.name,
                "notes": rel.notes,
                "prerelease": rel.prerelease,
                "created": rel.created,
                "assets": rel.assets.iter().map(|a| json!({
                    "name": a.name,
                    "oid": a.oid,
                    "size": a.size,
                    "url": e.lfs.contains_key(&a.oid).then(|| format!("{base}/{}", a.oid)),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json_out(StatusCode::OK, json!({ "schema": 1, "releases": out }))
}

fn ref_infos(repo: &Repo, e: &Entry, prefix: &str) -> Result<Vec<RefInfo>, Error> {
    let mut out = Vec::new();
    for (name, id) in repo.refs(prefix)? {
        out.push(RefInfo {
            conflict_of: e.conflicts.get(&name).cloned(),
            commit: repo.summary(id)?,
            name,
        });
    }
    Ok(out)
}

async fn branches(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => read(e, |repo, e| ref_infos(repo, e, "refs/heads/")).await,
        Err(x) => x,
    }
}

async fn tags(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => read(e, |repo, e| ref_infos(repo, e, "refs/tags/")).await,
        Err(x) => x,
    }
}

async fn tree(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => {
            read(e, move |repo, e| {
                repo.tree(a.reference.as_deref(), &e.card.default_branch, a.path.as_deref().unwrap_or(""))
            })
            .await
        }
        Err(x) => x,
    }
}

async fn blob(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => {
            read(e, move |repo, e| {
                repo.blob(a.reference.as_deref(), &e.card.default_branch, a.path.as_deref().unwrap_or(""))
            })
            .await
        }
        Err(x) => x,
    }
}

async fn readme(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => {
            read(e, move |repo, e| {
                repo.readme(a.reference.as_deref(), &e.card.default_branch)?
                    .ok_or_else(|| Error::NotFound("no README".into()))
            })
            .await
        }
        Err(x) => x,
    }
}

async fn commits(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => {
            read(e, move |repo, e| {
                repo.commits(
                    a.reference.as_deref(),
                    &e.card.default_branch,
                    a.path.as_deref().unwrap_or(""),
                    a.limit,
                    a.after.as_deref(),
                )
            })
            .await
        }
        Err(x) => x,
    }
}

async fn last(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => {
            read(e, move |repo, e| {
                repo.last(a.reference.as_deref(), &e.card.default_branch, a.path.as_deref().unwrap_or(""))
            })
            .await
        }
        Err(x) => x,
    }
}

async fn paths(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => read(e, move |repo, e| repo.paths(a.reference.as_deref(), &e.card.default_branch)).await,
        Err(x) => x,
    }
}

async fn commit(State(app): State<App>, Path((o, r, id)): Path<(String, String, String)>) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => read(e, move |repo, _| repo.commit_diff(&id)).await,
        Err(x) => x,
    }
}

// a file's bytes, as text or a download, never as a page: a repository
// runs no script on this origin
async fn raw(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let path = a.path.clone().unwrap_or_default();
    let got = tokio::task::spawn_blocking(move || {
        let repo = Repo::open(&e.dir)?;
        repo.raw(a.reference.as_deref(), &e.card.default_branch, &path)
    })
    .await;
    let bytes = match got {
        Ok(Ok(b)) => b,
        Ok(Err(e)) => return from_view(e),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "the read failed"),
    };
    let text = commonty_git_view::as_text(&bytes).is_some();
    let mut resp = Response::new(Body::from(bytes));
    let h = resp.headers_mut();
    if text {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    } else {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    }
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    // as a Git LFS object: kept by no cache, so going private takes it down
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

async fn user_repos(State(app): State<App>, Path(o): Path<String>) -> Response {
    let s = app.served.read().unwrap_or_else(|e| e.into_inner());
    let mut cards: Vec<_> = s.repos.values().filter(|e| e.card.owner == o).map(|e| e.card.clone()).collect();
    cards.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.name.cmp(&b.name)));
    json_out(StatusCode::OK, serde_json::to_value(cards).unwrap_or(Value::Null))
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

async fn search_repos(State(app): State<App>, Query(a): Query<At>) -> Response {
    let q = a.q.unwrap_or_default();
    if q.len() > 256 {
        return err(StatusCode::BAD_REQUEST, "a search is at most 256 characters");
    }
    let hits: RepoHits = {
        let ix = app.index.read().unwrap_or_else(|e| e.into_inner());
        ix.repos_by(&q, a.page.unwrap_or(1).min(100), now(), a.sort.as_deref() == Some("stars"))
    };
    json_out(StatusCode::OK, serde_json::to_value(hits).unwrap_or(Value::Null))
}

async fn search_code(State(app): State<App>, Query(a): Query<At>) -> Response {
    let mut q = a.q.unwrap_or_default();
    if q.len() > 256 {
        return err(StatusCode::BAD_REQUEST, "a search is at most 256 characters");
    }
    // owner= and repo= narrow it as owner: and repo: do
    for (k, v) in [("owner", &a.owner), ("repo", &a.repo)] {
        if let Some(v) = v.as_ref().filter(|v| !v.is_empty() && !v.contains(char::is_whitespace)) {
            q.push_str(&format!(" {k}:{v}"));
        }
    }
    let page = a.page.unwrap_or(1).min(100);
    let app2 = app.clone();
    let r = tokio::task::spawn_blocking(move || {
        let open = |owner: &str, repo: &str| app2.entry(owner, repo).and_then(|e| Repo::open(&e.dir).ok());
        let ix = app2.index.read().unwrap_or_else(|e| e.into_inner());
        ix.code(&q, page, &open)
    })
    .await;
    match r {
        Ok(h) => json_out(StatusCode::OK, serde_json::to_value(h).unwrap_or(Value::Null)),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "the search failed"),
    }
}

// Git LFS answers: its own JSON type, its error shape { "message" }
const LFS_JSON: &str = "application/vnd.git-lfs+json";
// objects in one batch, at most (git-lfs sends 100), and its body
const MOST_BATCH: usize = 1000;
const MOST_BATCH_BODY: usize = 256 << 10;
// objects being sent at once: in all, for one repository, for one client
// (Cloudflare's CF-Connecting-IP; the service listens on 127.0.0.1 behind
// the tunnel); how long a client may leave one unread; and the slowest it
// may read: a send ends at a minute plus its size at SEND_RATE
pub const MOST_SENDING: usize = 32;
pub const MOST_SENDING_REPO: usize = 16;
pub const MOST_SENDING_CLIENT: usize = 4;
const SEND_IDLE: std::time::Duration = std::time::Duration::from_secs(10);
// how long a request waits for a slot before it is told to come back
const SLOT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
const SEND_RATE: u64 = 1 << 20;

// how long sending `size` bytes may take
pub fn send_deadline(size: u64) -> std::time::Duration {
    std::time::Duration::from_secs(10 + size / SEND_RATE)
}

// whether a send `secs` in that has sent `sent` bytes keeps up: after ten
// seconds' grace, at least SEND_RATE a second all along
pub fn keeps_up(secs: u64, sent: u64) -> bool {
    secs <= 10 || sent >= (secs - 10).saturating_mul(SEND_RATE)
}

// a client as limits count it: an IPv4 address, or an IPv6 /48 (what one
// site is given)
pub fn client_key(ip: &str) -> String {
    match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(a)) => {
            let s = a.segments();
            format!("{:x}:{:x}:{:x}::/48", s[0], s[1], s[2])
        }
        Ok(a) => a.to_string(),
        Err(_) => String::new(),
    }
}

// who asks, for the limits here and in public.rs: held in memory while it is
// counted, never kept (tests/no-addresses.sh)
pub(crate) fn client_of(headers: &HeaderMap) -> String {
    client_key(&plain(headers, header::HeaderName::from_static("cf-connecting-ip")).unwrap_or_default())
}

// sends going on, by repository and by client
static SENDS: std::sync::Mutex<Option<HashMap<String, usize>>> = std::sync::Mutex::new(None);

// a send counted under each of its keys until dropped; None past a limit
pub(crate) struct Sending(Vec<String>);

impl Sending {
    pub(crate) fn take(keys: Vec<(String, usize)>) -> Option<Sending> {
        let mut g = SENDS.lock().unwrap_or_else(|e| e.into_inner());
        let m = g.get_or_insert_with(HashMap::new);
        if keys.iter().any(|(k, most)| m.get(k).copied().unwrap_or(0) >= *most) {
            return None;
        }
        for (k, _) in &keys {
            *m.entry(k.clone()).or_insert(0) += 1;
        }
        Some(Sending(keys.into_iter().map(|(k, _)| k).collect()))
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        let mut g = SENDS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = g.as_mut() {
            for k in &self.0 {
                if let Some(n) = m.get_mut(k) {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        m.remove(k);
                    }
                }
            }
        }
    }
}
// what is read from the store at a time while sending
const SEND_PIECE: u64 = 256 << 10;

static SENDING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(MOST_SENDING);

#[derive(Deserialize)]
struct Batch {
    operation: String,
    #[serde(default)]
    objects: Vec<BatchObject>,
    #[serde(default)]
    hash_algo: Option<String>,
}

#[derive(Deserialize)]
struct BatchObject {
    #[serde(default)]
    oid: String,
    #[serde(default)]
    size: u64,
}

fn lfs_out(code: StatusCode, v: Value) -> Response {
    let mut r = json_out(code, v);
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(LFS_JSON));
    r
}

fn lfs_err(code: StatusCode, why: &str) -> Response {
    lfs_out(code, json!({ "message": why }))
}

// The batch API, for downloads: each object a served pointer names, and
// whose bytes the box found to hash to its oid, gets an address; any other
// is "not found", as if it were not there.
async fn lfs_batch(State(app): State<App>, Path((o, r)): Path<(String, String)>, body: Bytes) -> Response {
    let Some(e) = app.entry(&o, repo_name(&r)) else {
        return lfs_err(StatusCode::NOT_FOUND, "no such public repository");
    };
    let Ok(req) = serde_json::from_slice::<Batch>(&body) else {
        return lfs_err(StatusCode::UNPROCESSABLE_ENTITY, "a batch is JSON: operation and objects");
    };
    if req.operation != "download" {
        return lfs_err(
            StatusCode::FORBIDDEN,
            "Pushing needs the owner's key: the owner pushes to commonty://<owner>/<repo>.",
        );
    }
    if req.hash_algo.as_deref().is_some_and(|h| h != "sha256") {
        return lfs_err(StatusCode::CONFLICT, "objects here are named by sha256");
    }
    if req.objects.len() > MOST_BATCH {
        return lfs_err(StatusCode::UNPROCESSABLE_ENTITY, "at most 1000 objects a batch");
    }
    let mut out = Vec::new();
    for x in &req.objects {
        let oid = x.oid.as_str();
        if !commonty_git_core::lfs::oid_ok(oid.as_bytes()) {
            out.push(json!({ "oid": "", "error": { "code": 422, "message": "not an object id" } }));
            continue;
        }
        match e.lfs.get(oid) {
            Some(obj) => out.push(json!({
                "oid": oid,
                "size": obj.size,
                "authenticated": true,
                "actions": { "download": {
                    "href": format!("{}/{}/{}.git/info/lfs/objects/{oid}", app.public_url, e.card.owner, e.card.name),
                    "expires_in": 86400
                } }
            })),
            None => out.push(json!({
                "oid": oid,
                "size": x.size,
                "error": { "code": 404, "message": "no such object in this repository" }
            })),
        }
    }
    lfs_out(StatusCode::OK, json!({ "transfer": "basic", "objects": out, "hash_algo": "sha256" }))
}

// An object's bytes, part by part from the owner's space, each part checked
// against the hash it was served under: a part changed since cuts the
// answer short, and git-lfs refuses what does not hash to the oid.
async fn lfs_object(
    State(app): State<App>,
    Path((o, r, oid)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let Some(e) = app.entry(&o, repo_name(&r)) else {
        return lfs_err(StatusCode::NOT_FOUND, "no such public repository");
    };
    send_object(e, oid, &headers).await
}

async fn send_object(e: Entry, oid: String, headers: &HeaderMap) -> Response {
    let Some(obj) = e.lfs.get(&oid).cloned() else {
        return lfs_err(StatusCode::NOT_FOUND, "no such object in this repository");
    };
    // a few at once, a few per repository and per client; a client that
    // stops reading, or reads too slowly, is let go
    let client = client_of(headers);
    let Some(counted) = Sending::take(vec![
        (format!("repo {}/{}", e.card.owner, e.card.name), MOST_SENDING_REPO),
        (format!("client {client}"), MOST_SENDING_CLIENT),
    ]) else {
        return lfs_err(StatusCode::SERVICE_UNAVAILABLE, "busy: try again");
    };
    let Ok(Ok(slot)) = tokio::time::timeout(SLOT_WAIT, SENDING.acquire()).await else {
        return lfs_err(StatusCode::SERVICE_UNAVAILABLE, "busy: try again");
    };
    let start = tokio::time::Instant::now();
    let deadline = start + send_deadline(obj.size);
    let size = obj.size;
    let (mut w, rd) = tokio::io::duplex(SEND_PIECE as usize);
    let space = e.space.clone();
    tokio::spawn(async move {
        let _slot = slot;
        let _counted = counted;
        let mut sent = 0u64;
        for (i, (name, hash)) in obj.parts.into_iter().enumerate() {
            let len = commonty_git::area::part_len(size, i as u64);
            // each part in pieces, its BLAKE3 over them: a part that does not
            // match ends the answer before its last piece
            let mut h = blake3::Hasher::new();
            let mut at = 0u64;
            loop {
                let (s, n) = (space.clone(), name.clone());
                // a byte past the part's end is asked for, to see it ends there
                let want = SEND_PIECE.min(len + 1 - at);
                let got = tokio::task::spawn_blocking(move || s.0.get_range(&n, at, want)).await;
                let Ok(Ok(b)) = got else {
                    eprintln!("commonty-git-box: a Git LFS part of {oid} could not be read; the answer was cut short");
                    return;
                };
                at += b.len() as u64;
                if at > len {
                    return;
                }
                h.update(&b);
                let last = (b.len() as u64) < want || at == len;
                if last && (at != len || commonty_git::record::hex(h.finalize().as_bytes()) != hash) {
                    eprintln!("commonty-git-box: a Git LFS part changed under {oid}; the answer was cut short");
                    return;
                }
                // a client too slow for the object is let go, not waited on
                if !keeps_up(start.elapsed().as_secs(), sent) {
                    return;
                }
                let until = deadline.min(tokio::time::Instant::now() + SEND_IDLE);
                match tokio::time::timeout_at(until, w.write_all(&b)).await {
                    Ok(Ok(())) => sent += b.len() as u64,
                    _ => return,
                }
                if last {
                    break;
                }
            }
        }
    });
    let mut resp = Response::new(Body::from_stream(tokio_util::io::ReaderStream::new(rd)));
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    // never kept by a cache in front (Cloudflare): a repository gone
    // private serves nothing more of it, from anywhere
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&obj.size.to_string()) {
        h.insert(header::CONTENT_LENGTH, v);
    }
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    resp
}

// Pushing is never here: said to whoever tries, with where it is done, in
// the words git prints ("remote: ..."). The same whether or not there is
// such a repository, so it tells nothing of a private one.
fn no_push(app: &App, owner: &str, repo: &str) -> Response {
    let plain = |s: &str| !s.is_empty() && s.len() <= 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    let name = match (plain(owner), plain(repo_name(repo))) {
        (true, true) => format!("{owner}/{}", repo_name(repo)),
        _ => "<owner>/<repository>".into(),
    };
    let text = format!(
        "This address is for cloning and fetching only.\n\
         Your own repository: on a computer with the Commonty app, push to\n    commonty://{name}\n\
         Someone else's: fork it in the Commonty app, push to your fork, and open\n\
         a pull request from it. The app: {}\n",
        app.public_url
    );
    (StatusCode::FORBIDDEN, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
}

async fn receive_pack(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    no_push(&app, &o, &r)
}

async fn info_refs(
    State(app): State<App>,
    Path((o, r)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if q.get("service").map(String::as_str) == Some("git-receive-pack") {
        return no_push(&app, &o, &r);
    }
    if q.get("service").map(String::as_str) != Some("git-upload-pack") {
        return (StatusCode::FORBIDDEN, "Only cloning and fetching are served here.\n").into_response();
    }
    match served(&app, &o, &r) {
        Ok(e) => backend(&e, repo_name(&r), "info/refs", Method::GET, "service=git-upload-pack", &headers, Bytes::new()).await,
        Err(x) => x,
    }
}

async fn upload_pack(
    State(app): State<App>,
    Path((o, r)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match served(&app, &o, &r) {
        Ok(e) => backend(&e, repo_name(&r), "git-upload-pack", Method::POST, "", &headers, body).await,
        Err(x) => x,
    }
}

// a header's value as git may see it: printable ASCII only
pub(crate) fn plain(h: &HeaderMap, name: header::HeaderName) -> Option<String> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() <= 256 && v.bytes().all(|b| (32..127).contains(&b)))
        .map(str::to_string)
}

// How git answers a clone. The repository is one pack whose differences are
// already worked out (scan.rs), so none are looked for again: the same bytes
// for less than half the work. A clone may leave files' older contents until
// they are asked for (`--filter=blob:none`); no other filter, some of which
// cost the box a walk of every tree.
const GIT_SETTINGS: [(&str, &str); 5] = [
    ("pack.window", "0"),
    ("uploadpack.allowFilter", "true"),
    ("uploadpackfilter.allow", "false"),
    ("uploadpackfilter.blob:none.allow", "true"),
    ("uploadpackfilter.blob:limit.allow", "true"),
];

// git http-backend, as CGI, for one served repository; its answer streamed
async fn backend(e: &Entry, repo: &str, rest: &str, method: Method, query: &str, h: &HeaderMap, body: Bytes) -> Response {
    let root = e.dir.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut cmd = tokio::process::Command::new("git");
    cmd.arg("http-backend")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", "/nonexistent")
        .env("GIT_PROJECT_ROOT", &root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        // the repository's own folder, whatever case it was asked in
        .env("PATH_INFO", format!("/{}/{rest}", e.dir.file_name().and_then(|n| n.to_str()).unwrap_or(repo)))
        .env("REQUEST_METHOD", method.as_str())
        .env("QUERY_STRING", query)
        .env("REMOTE_ADDR", "127.0.0.1")
        .env("CONTENT_LENGTH", body.len().to_string())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .env("GIT_CONFIG_COUNT", GIT_SETTINGS.len().to_string());
    for (i, (k, v)) in GIT_SETTINGS.iter().enumerate() {
        cmd.env(format!("GIT_CONFIG_KEY_{i}"), k).env(format!("GIT_CONFIG_VALUE_{i}"), v);
    }
    if let Some(v) = plain(h, header::CONTENT_TYPE) {
        cmd.env("CONTENT_TYPE", v);
    }
    if let Some(v) = plain(h, header::CONTENT_ENCODING) {
        cmd.env("HTTP_CONTENT_ENCODING", v);
    }
    if let Some(v) = plain(h, header::HeaderName::from_static("git-protocol")) {
        cmd.env("GIT_PROTOCOL", v);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "git is not here"),
    };
    let Some(mut stdin) = child.stdin.take() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "git took no input");
    };
    tokio::spawn(async move {
        let _ = stdin.write_all(&body).await;
    });
    let Some(stdout) = child.stdout.take() else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "git gave no output");
    };
    let mut out = BufReader::new(stdout);
    let mut status = StatusCode::OK;
    let mut resp_headers = Vec::new();
    loop {
        let mut line = String::new();
        match out.read_line(&mut line).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim();
            if k.eq_ignore_ascii_case("status") {
                status = v
                    .split(' ')
                    .next()
                    .and_then(|c| c.parse::<u16>().ok())
                    .and_then(|c| StatusCode::from_u16(c).ok())
                    .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            } else if matches!(k.to_ascii_lowercase().as_str(), "content-type" | "cache-control" | "expires" | "pragma") {
                resp_headers.push((k.to_ascii_lowercase(), v.to_string()));
            }
        }
    }
    // the child is reaped when it ends
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    let mut resp = Response::new(Body::from_stream(tokio_util::io::ReaderStream::new(out)));
    *resp.status_mut() = status;
    for (k, v) in resp_headers {
        if let (Ok(k), Ok(v)) = (header::HeaderName::try_from(k), HeaderValue::from_str(&v)) {
            resp.headers_mut().insert(k, v);
        }
    }
    resp
}
