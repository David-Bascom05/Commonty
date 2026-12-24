//! The HTTP front, bound to loopback: git's smart protocol, its version 0.
//! A key's id is the user name and its secret the password.

use crate::{may, part, thing, workflows_kept, MOST_PUSH};
use axum::body::Body;
use axum::extract::{Request as Http, State};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::Router;
use base64::Engine;
use commonty_accounts_limited::services::Repository as Action;
use commonty_accounts_limited::store::Store;
use commonty_agent::proto::{Request, Risk, Update};
use commonty_agent::server::Reply;
use futures_util::StreamExt;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Where the address is, unless the machine already uses that port.
pub const PORT: u16 = 41732;

const ZERO: &str = "0000000000000000000000000000000000000000";

/// The account whose repositories are served, on the computer that holds them.
pub trait Owner: Send + Sync + 'static {
    fn username(&self) -> Result<String, String>;
    /// One request of the `git` command's, answered as for it.
    fn handle(&self, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String>;
    /// The id of the repository that has this name now, after a fresh look at
    /// what other devices did.
    fn id(&self, repo: &str) -> Result<Option<[u8; 16]>, String>;
    /// The computer's copy of a repository, filled by a list of its refs.
    fn copy(&self, repo: &str) -> Result<PathBuf, String>;
    /// A folder of this user's alone, for what a request holds meanwhile.
    fn scratch(&self) -> Result<PathBuf, String>;
}

pub(crate) struct Served {
    keys: Arc<Store>,
    owner: Arc<dyn Owner>,
}

// a file or folder that is gone with what names it
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// `file`, this one, sent a piece at a time and gone when it has been
    pub(crate) fn sent(self, file: std::fs::File) -> Body {
        let pieces = futures_util::stream::unfold((file, self), |(mut file, out)| async move {
            let mut buf = vec![0; 64 << 10];
            match file.read(&mut buf) {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok(buf), (file, out)))
                }
                Err(e) => Some((Err(e), (file, out))),
            }
        });
        Body::from_stream(pieces)
    }
}

impl Served {
    pub(crate) fn owner(&self) -> &Arc<dyn Owner> {
        &self.owner
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn scratch(owner: &dyn Owner) -> Result<Scratch, String> {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    Ok(Scratch(owner.scratch()?.join(format!("http-{}-{n}", std::process::id()))))
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub(crate) struct No(StatusCode, String);

impl From<String> for No {
    fn from(e: String) -> No {
        No(StatusCode::INTERNAL_SERVER_ERROR, e)
    }
}

pub(crate) fn said(status: StatusCode, e: &str) -> No {
    No(status, e.to_string())
}

pub(crate) fn answer(kind: &str, body: Body) -> Response {
    let mut r = Response::new(body);
    if let Ok(v) = kind.parse() {
        r.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    r.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
    r
}

fn refused(no: No) -> Response {
    let mut r = Response::new(Body::from(format!("{}\n", no.1)));
    *r.status_mut() = no.0;
    if no.0 == StatusCode::UNAUTHORIZED {
        r.headers_mut().insert(header::WWW_AUTHENTICATE, header::HeaderValue::from_static("Basic realm=\"Commonty\""));
    }
    r
}

// The key id whose secret came with the request
fn caller(keys: &Store, headers: &axum::http::HeaderMap) -> Result<String, No> {
    let no = || said(StatusCode::UNAUTHORIZED, "a key's id and secret are needed");
    let v = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Basic ")).ok_or_else(no)?;
    let text = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(v.trim()).map_err(|_| no())?).map_err(|_| no())?;
    let (id, secret) = text.split_once(':').ok_or_else(no)?;
    let live = keys.live.read().unwrap_or_else(|p| p.into_inner());
    // a CI job's key lets no program in: the job asks, the device acts
    if live.list.keys.get(id).is_none_or(|e| e.grant.job.is_some()) {
        return Err(no());
    }
    let held = live.secrets.get(id).ok_or_else(no)?;
    // every byte compared, whichever differs first
    let same = held.len() == secret.len() && held.bytes().zip(secret.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0;
    same.then(|| id.to_string()).ok_or_else(no)
}

// "/[<owner>/]<repo>.git/<what>"
fn route<'a>(path: &'a str, me: &str) -> Option<(&'a str, &'a str)> {
    let (repo, what) = path.strip_prefix('/')?.split_once(".git/")?;
    let repo = match repo.split_once('/') {
        Some((owner, repo)) if owner.eq_ignore_ascii_case(me) => repo,
        Some(_) => return None,
        None => repo,
    };
    (!repo.is_empty() && !repo.contains('/')).then_some((repo, what))
}

fn json(reply: Reply) -> Result<serde_json::Value, No> {
    match reply {
        Reply::Json(v) => Ok(v),
        _ => Err(said(StatusCode::INTERNAL_SERVER_ERROR, "not an answer")),
    }
}

fn never(_: Risk) -> Result<bool, String> {
    Ok(false)
}

struct Refs {
    // name -> commit
    refs: BTreeMap<String, String>,
    head: Option<String>,
}

fn refs(owner: &dyn Owner, repo: &str) -> Result<Refs, No> {
    let v = json(owner.handle(Request::GitList { repo: repo.into() }, None, &mut never)?)?;
    let refs = v["refs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p[1].as_str()?.to_string(), p[0].as_str()?.to_string())))
        .collect();
    Ok(Refs { refs, head: v["head"].as_str().map(str::to_string) })
}

// One request of a key to the repository that has a name now
pub(crate) struct Call {
    served: Arc<Served>,
    id: String,
    repo: String,
    thing: [u8; 32],
}

impl Call {
    // a name no key was given, or that another repository has since, is
    // refused alike: nothing is said of what is there
    pub(crate) fn new(served: Arc<Served>, id: String, repo: String) -> Result<Call, No> {
        let rid = served.owner.id(&repo)?.ok_or_else(|| said(StatusCode::FORBIDDEN, "this key may not reach it"))?;
        Ok(Call { served, id, repo, thing: thing(&rid) })
    }

    pub(crate) fn may(&self, action: Action, part: &str, adds: u64) -> bool {
        may(&self.served.keys, &self.id, self.thing, action, part, adds, now()).is_some()
    }

    fn reads(&self) -> Result<(), No> {
        self.may(Action::Fetch, "", 0).then_some(()).ok_or_else(|| said(StatusCode::FORBIDDEN, "this key may not read it"))
    }

    fn writes(&self) -> Result<(), No> {
        let some = [Action::Push, Action::CreateBranch].iter().any(|a| self.may(*a, "any", 0));
        some.then_some(()).ok_or_else(|| said(StatusCode::FORBIDDEN, "this key may only read it"))
    }

    fn owner(&self) -> &dyn Owner {
        self.served.owner.as_ref()
    }
}

fn git() -> Command {
    let mut c = Command::new("git");
    // nothing of the person's own git settings or hooks
    c.env_remove("GIT_DIR").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null");
    c
}

// A bare repository that shows exactly the refs listed, its objects the copy's
fn view(owner: &dyn Owner, repo: &str) -> Result<Scratch, No> {
    let listed = refs(owner, repo)?;
    let copy = owner.copy(repo)?;
    let dir = scratch(owner)?;
    let e = |e: std::io::Error| e.to_string();
    let made = git().args(["init", "-q", "--bare"]).arg(&dir.0).output().map_err(e)?;
    if !made.status.success() {
        return Err(String::from_utf8_lossy(&made.stderr).into_owned().into());
    }
    let objects = copy.join("objects");
    std::fs::write(dir.0.join("objects/info/alternates"), format!("{}\n", objects.display())).map_err(e)?;
    let packed: String = listed.refs.iter().map(|(name, oid)| format!("{oid} {name}\n")).collect();
    std::fs::write(dir.0.join("packed-refs"), packed).map_err(e)?;
    if let Some(head) = listed.head {
        std::fs::write(dir.0.join("HEAD"), format!("ref: {head}\n")).map_err(e)?;
    }
    Ok(dir)
}

fn pkt(out: &mut Vec<u8>, line: &str) {
    out.extend(format!("{:04x}{line}", line.len() + 4).into_bytes());
}

fn advertise(call: &Call, service: &str) -> Result<Response, No> {
    let (owner, repo) = (call.owner(), call.repo.as_str());
    let mut out = Vec::new();
    pkt(&mut out, &format!("# service={service}\n"));
    out.extend(b"0000");
    match service {
        "git-upload-pack" => {
            call.reads()?;
            let dir = view(owner, repo)?;
            let o = git().args(["upload-pack", "--stateless-rpc", "--advertise-refs"]).arg(&dir.0).output().map_err(|e| e.to_string())?;
            if !o.status.success() {
                return Err(String::from_utf8_lossy(&o.stderr).into_owned().into());
            }
            out.extend(o.stdout);
        }
        "git-receive-pack" => {
            call.writes()?;
            let listed = refs(owner, repo)?;
            // whole packs: what is pushed is checked on its own
            let caps = "report-status delete-refs ofs-delta no-thin";
            if listed.refs.is_empty() {
                pkt(&mut out, &format!("{ZERO} capabilities^{{}}\0{caps}\n"));
            }
            for (i, (name, oid)) in listed.refs.iter().enumerate() {
                let tail = if i == 0 { format!("\0{caps}") } else { String::new() };
                pkt(&mut out, &format!("{oid} {name}{tail}\n"));
            }
            out.extend(b"0000");
        }
        _ => return Err(said(StatusCode::FORBIDDEN, "only git's smart protocol")),
    }
    Ok(answer(&format!("application/x-{service}-advertisement"), Body::from(out)))
}

// the body as sent, in a file
pub(crate) async fn taken(body: Body, to: &Path) -> Result<(), No> {
    let mut file = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let mut stream = body.into_data_stream();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        size += chunk.len() as u64;
        if size > MOST_PUSH {
            return Err(said(StatusCode::PAYLOAD_TOO_LARGE, "a push by a key is at most 2 GiB"));
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// the body as git meant it, unpacked if it came gzipped
fn reader(at: &Path, gzip: bool) -> Result<Box<dyn Read>, No> {
    let file = std::fs::File::open(at).map_err(|e| e.to_string())?;
    Ok(if gzip { Box::new(flate2::read::GzDecoder::new(file).take(MOST_PUSH)) } else { Box::new(file) })
}

fn upload(call: &Call, body: &Path, gzip: bool) -> Result<Response, No> {
    let owner = call.owner();
    call.reads()?;
    let dir = view(owner, &call.repo)?;
    let out = scratch(owner)?;
    let e = |e: std::io::Error| e.to_string();
    let mut child = git()
        .args(["upload-pack", "--stateless-rpc"])
        .arg(&dir.0)
        .stdin(Stdio::piped())
        .stdout(std::fs::File::create(&out.0).map_err(e)?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(e)?;
    let fed = child.stdin.take().map(|mut stdin| std::io::copy(&mut reader(body, gzip).map_err(|n| std::io::Error::other(n.1))?, &mut stdin));
    let ran = child.wait().map_err(e)?;
    if !ran.success() || !matches!(fed, Some(Ok(_))) {
        return Err(said(StatusCode::INTERNAL_SERVER_ERROR, "git could not answer"));
    }
    let file = std::fs::File::open(out.path()).map_err(e)?;
    Ok(answer("application/x-git-upload-pack-result", out.sent(file)))
}

struct Pushed {
    old: String,
    new: String,
    name: String,
}

// the pushed refs, up to the flush; the pack follows
fn commands(r: &mut dyn Read) -> Result<Vec<Pushed>, No> {
    let bad = || said(StatusCode::BAD_REQUEST, "not a push");
    let hex = |s: &str| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let mut out = Vec::new();
    loop {
        let mut len = [0u8; 4];
        r.read_exact(&mut len).map_err(|_| bad())?;
        let len = usize::from_str_radix(std::str::from_utf8(&len).map_err(|_| bad())?, 16).map_err(|_| bad())?;
        if len == 0 {
            return Ok(out);
        }
        if len <= 4 || out.len() >= 1000 {
            return Err(bad());
        }
        let mut line = vec![0; len - 4];
        r.read_exact(&mut line).map_err(|_| bad())?;
        let line = line.split(|b| *b == 0).next().unwrap_or_default();
        let line = std::str::from_utf8(line).map_err(|_| bad())?.trim_end();
        let mut f = line.splitn(3, ' ');
        let (old, new, name) = (f.next().ok_or_else(bad)?, f.next().ok_or_else(bad)?, f.next().ok_or_else(bad)?);
        if !hex(old) || !hex(new) {
            return Err(bad());
        }
        out.push(Pushed { old: old.into(), new: new.into(), name: name.into() });
    }
}

fn receive(call: &Call, body: &Path, gzip: bool) -> Result<Response, No> {
    let (owner, repo) = (call.owner(), call.repo.as_str());
    let mut r = reader(body, gzip)?;
    let pushed = commands(r.as_mut())?;
    let result = "application/x-git-receive-pack-result";
    // git asks with a bare flush before a large push
    if pushed.is_empty() {
        return Ok(answer(result, Body::empty()));
    }
    call.writes()?;
    let pack = scratch(owner)?;
    let mut file = std::fs::File::create(&pack.0).map_err(|e| e.to_string())?;
    let size = std::io::copy(&mut r, &mut file).map_err(|e| e.to_string())?;
    drop(file);
    let listed = refs(owner, repo)?;
    let allowed = |action, name: &str| call.may(action, part(name), size);

    let mut answers: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut updates = Vec::new();
    for c in &pushed {
        let current = listed.refs.get(&c.name).map_or(ZERO, String::as_str);
        let no = if !(c.name.starts_with("refs/heads/") || c.name.starts_with("refs/tags/")) {
            Some("only branches and tags are pushed")
        } else if current != c.old {
            Some("fetch first")
        } else if c.new == ZERO {
            (!allowed(Action::DeleteBranch, &c.name)).then_some("this key may not delete branches")
        } else if c.old == ZERO {
            (!allowed(Action::CreateBranch, &c.name)).then_some("this key may not create branches")
        } else {
            (!allowed(Action::Push, &c.name)).then_some("this key may not push")
        };
        match no {
            Some(no) => {
                answers.insert(c.name.clone(), Some(no.into()));
            }
            None => updates.push(Update {
                src: (c.new != ZERO).then(|| c.new.clone()),
                dst: c.name.clone(),
                // history is replaced only where the key may
                force: c.new == ZERO || allowed(Action::ForcePush, &c.name),
            }),
        }
    }
    // a push that changes workflow files needs that right: they run with the
    // repository's secrets
    if !call.may(Action::Workflow, "", size) && updates.iter().any(|u| u.src.is_some()) {
        let dir = view(owner, repo)?;
        if size > 0 {
            let out = git().arg("--git-dir").arg(&dir.0).args(["index-pack", "--stdin", "--fix-thin"])
                .stdin(Stdio::from(std::fs::File::open(&pack.0).map_err(|e| e.to_string())?))
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(said(StatusCode::BAD_REQUEST, "not a whole pack"));
            }
        }
        let tips: Vec<String> = listed.refs.values().cloned().collect();
        let mut kept = Vec::new();
        for u in updates {
            let new = !listed.refs.contains_key(&u.dst);
            match &u.src {
                Some(tip) if !workflows_kept(&dir.0, tip, &tips, new)? => {
                    answers.insert(u.dst.clone(), Some("this key may not change workflow files".into()));
                }
                _ => kept.push(u),
            }
        }
        updates = kept;
    }
    if !updates.is_empty() {
        // what the person is asked for the `git` command, the key answers
        let mut confirm = |risk: Risk| {
            Ok(match risk {
                Risk::ForcePush { branch, .. } => allowed(Action::ForcePush, &branch),
                Risk::DeleteRef { name, .. } => allowed(Action::DeleteBranch, &name),
                _ => false,
            })
        };
        let listed = listed.refs.clone();
        let req = Request::GitPush { repo: repo.into(), updates, listed, size };
        let v = json(owner.handle(req, Some(&pack.0), &mut confirm)?)?;
        for a in v["answers"].as_array().into_iter().flatten() {
            if let Some(name) = a[0].as_str() {
                answers.insert(name.into(), a[1].as_str().map(str::to_string));
            }
        }
    }
    let mut out = Vec::new();
    pkt(&mut out, "unpack ok\n");
    for c in &pushed {
        match answers.get(&c.name) {
            Some(None) => pkt(&mut out, &format!("ok {}\n", c.name)),
            Some(Some(why)) => pkt(&mut out, &format!("ng {} {}\n", c.name, why.replace('\n', " "))),
            None => pkt(&mut out, &format!("ng {} not written\n", c.name)),
        }
    }
    out.extend(b"0000");
    Ok(answer(result, Body::from(out)))
}

async fn handle(State(served): State<Arc<Served>>, request: Http) -> Response {
    one(served, request).await.unwrap_or_else(refused)
}

async fn one(served: Arc<Served>, request: Http) -> Result<Response, No> {
    let (head, body) = request.into_parts();
    served.keys.keep_fresh(now());
    // before anything is read or looked up
    let id = caller(&served.keys, &head.headers)?;
    if head.method.as_str() == "POST" && head.uri.path() == commonty_agent::keyed::PATH {
        return crate::api::asked(served, id, body).await;
    }
    let me = served.owner.username()?;
    let (repo, what) = route(head.uri.path(), &me).ok_or_else(|| said(StatusCode::NOT_FOUND, "no such repository"))?;
    let (repo, what) = (repo.to_string(), what.to_string());
    let gzip = head.headers.get(header::CONTENT_ENCODING).is_some_and(|v| v == "gzip");
    let service = head.uri.query().and_then(|q| q.strip_prefix("service=")).unwrap_or("").to_string();
    match (head.method.as_str(), what.as_str()) {
        ("GET", "info/refs") => aside(move || advertise(&Call::new(served, id, repo)?, &service)).await,
        ("POST", "git-upload-pack" | "git-receive-pack") => {
            // a body is taken only from a key that may do this to it
            let reading = what == "git-upload-pack";
            let call = aside(move || {
                let call = Call::new(served, id, repo)?;
                if reading { call.reads()? } else { call.writes()? }
                Ok(call)
            })
            .await?;
            let sent = scratch(call.owner())?;
            taken(body, &sent.0).await?;
            aside(move || if reading { upload(&call, &sent.0, gzip) } else { receive(&call, &sent.0, gzip) }).await
        }
        _ => Err(said(StatusCode::NOT_FOUND, "only git's smart protocol")),
    }
}

/// Work that waits on storage or git, off the server's own thread: ended with
/// the server, after a moment
pub(crate) async fn aside<T: Send + 'static>(work: impl FnOnce() -> Result<T, No> + Send + 'static) -> Result<T, No> {
    tokio::task::spawn_blocking(work).await.map_err(|_| said(StatusCode::INTERNAL_SERVER_ERROR, "the request failed"))?
}

/// The address being served; dropping it stops.
pub struct Running {
    pub address: std::net::SocketAddr,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // never waits: a lock must not hang on a request under way
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Serves on this computer's loopback only, at `port` (0: any free one), until
/// what is returned is dropped.
pub fn serve(keys: Arc<Store>, owner: Arc<dyn Owner>, port: u16) -> Result<Running, String> {
    let said = |e: std::io::Error| format!("the git address: {e}");
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).map_err(said)?;
    listener.set_nonblocking(true).map_err(said)?;
    let address = listener.local_addr().map_err(said)?;
    let app = Router::new().fallback(handle).with_state(Arc::new(Served { keys, owner }));
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_io().build().map_err(said)?;
    runtime.spawn(async move {
        if let Ok(listener) = tokio::net::TcpListener::from_std(listener) {
            let _ = axum::serve(listener, app).await;
        }
    });
    Ok(Running { address, runtime: Some(runtime) })
}
