//! The program on a box that answers whoever opens a link: the page, whose
//! files are the box's own, the sealed bytes, and what members' devices send
//! it. It holds no key of any member's and keeps no visitor's address.

use crate::{stage, waiting, Asked};
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::header::{self, HeaderName};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::Router;
use commonty_accounts::transport::Transport;
use commonty_accounts::Users;
use commonty_buckets_files::boxserve::{reading, through_tunnel};
use commonty_buckets_files::publish::FromBoxes;
use commonty_links::door::{Adding, Answer, Door, Given, Refused, Request, MOST_BYTES};
use commonty_links::inbox::{Room, Took, SPARE};
use commonty_links::index::{digest, MOST_INDEX};
use commonty_links::link::Key;
use commonty_links::pieces::Pieces;
use commonty_storage::boxes::disk_space;
use serde::Deserialize;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, Semaphore};

/// Indexes and parts being received at once, and how long one may take.
const RECEIVING: usize = 4;
const ARRIVE: Duration = Duration::from_secs(60);
/// Pieces of added files being received at once: apart from what devices send,
/// so that no stranger keeps a device out.
const ADDING: usize = 16;
/// How long what is refused may still take to arrive.
const RUN_OUT: Duration = Duration::from_secs(15);
/// How long a reader may take nothing before its place goes to another.
const TAKES: Duration = Duration::from_secs(30);
/// How often what has ended is let go of with nobody reading.
const TIDY: Duration = Duration::from_secs(3600);
/// The page's files, all of them: they are the box's own and few.
const MOST_PAGE: u64 = 32 << 20;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub listen: SocketAddr,
    /// The users Worker, its fleet key, its names key and the fleet's admins.
    pub users_url: String,
    pub fleet: String,
    pub names_key: String,
    pub admins: Vec<String>,
    /// The fleet's boxes, as the storage catalog names them (`net:...`).
    pub boxes: Vec<String>,
    /// What members' devices sent, and the cache of sealed bytes with its most.
    pub state: PathBuf,
    pub cache: PathBuf,
    pub cache_bytes: u64,
    /// The most that may wait here of what was added through links.
    #[serde(default = "waits")]
    pub added_bytes: u64,
    /// What stays free on that disk, whatever else fills it.
    #[serde(default = "spare")]
    pub spare_bytes: u64,
    /// The page's files (`app/links-site.nix`).
    pub page: PathBuf,
    /// A tunnel on this box carries visitors in and says who each is.
    #[serde(default)]
    pub tunnelled: bool,
}

fn spare() -> u64 {
    SPARE
}

fn waits() -> u64 {
    20_000_000_000
}

/// What the page may do: its own files, the pictures it opened itself, and a
/// PDF in the browser's own viewer. Nothing from anywhere else, and no script
/// but its files.
pub const RULES: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self' blob: data:; \
    media-src 'self' blob:; connect-src 'self'; worker-src 'self'; frame-src blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn key(text: &str) -> Option<Key> {
    let mut out = [0; 32];
    hex::decode_to_slice(text, &mut out).ok().map(|()| out)
}

fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

struct Page {
    files: HashMap<String, (Bytes, &'static str)>,
    /// Those that lie beside them as `.gz`, for browsers that take it: nothing
    /// on the way may (`no-transform`).
    small: HashMap<String, Bytes>,
    /// Of all of them: under it a file never changes.
    version: String,
    html: Bytes,
}

fn kind(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

impl Page {
    /// Read whole at the start: a name asked for is looked up, never a path.
    fn read(dir: &std::path::Path) -> Result<Page, String> {
        let html = std::fs::read_to_string(dir.join("index.html")).map_err(|e| format!("the page: {e}"))?;
        let (mut files, mut small, mut dirs, mut all) = (HashMap::new(), HashMap::new(), vec![(dir.to_path_buf(), String::new())], 0);
        while let Some((at, name)) = dirs.pop() {
            for entry in std::fs::read_dir(&at).map_err(|e| format!("the page: {e}"))? {
                let path = entry.map_err(|e| e.to_string())?.path();
                let Some(own) = path.file_name().and_then(|n| n.to_str()) else { continue };
                let name = format!("{name}{own}");
                if path.is_dir() {
                    dirs.push((path, format!("{name}/")));
                } else if let Some((of, kind)) = name.strip_suffix(".gz").map_or_else(|| Some((None, kind(&name)?)), |of| Some((Some(of), kind(of)?))) {
                    let bytes = std::fs::read(&path).map_err(|e| format!("the page: {e}"))?;
                    all += bytes.len() as u64;
                    if all > MOST_PAGE {
                        return Err("the page's files are too large".into());
                    }
                    match of {
                        Some(of) => drop(small.insert(of.to_string(), Bytes::from(bytes))),
                        None => drop(files.insert(name, (Bytes::from(bytes), kind))),
                    }
                }
            }
        }
        let mut names: Vec<_> = files.keys().cloned().collect();
        names.sort();
        let each = names.iter().flat_map(|n| [digest(n.as_bytes()), digest(&files[n].0)]);
        let version = hex::encode(digest(&each.chain([digest(html.as_bytes())]).flatten().collect::<Vec<u8>>()))[..16].to_string();
        let html = html.replace("\"/_/", &format!("\"/_/v-{version}/")).into();
        Ok(Page { files, small, version, html })
    }
}

struct Served {
    page: Page,
    door: Door,
    pieces: Pieces,
    asked: Asked,
    receiving: Semaphore,
    adding: Semaphore,
    refusing: Semaphore,
    began: Instant,
}

impl Served {
    /// The door's clock: steady, whatever happens to the box's.
    fn now(&self) -> u64 {
        self.began.elapsed().as_secs()
    }
}

fn answer(status: StatusCode, body: impl Into<Body>, kind: &'static str, keep: &'static str) -> Response {
    let mut r = Response::new(body.into());
    *r.status_mut() = status;
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, keep),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::STRICT_TRANSPORT_SECURITY, "max-age=31536000"),
        (HeaderName::from_static("cross-origin-resource-policy"), "same-origin"),
        (HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
    ];
    for (name, value) in headers {
        r.headers_mut().insert(name, HeaderValue::from_static(value));
    }
    r
}

fn said(status: StatusCode) -> Response {
    answer(status, Body::empty(), "text/plain; charset=utf-8", "no-store")
}

fn later(seconds: u64) -> Response {
    let mut r = said(StatusCode::TOO_MANY_REQUESTS);
    r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    r
}

async fn page(State(to): State<Arc<Served>>) -> Response {
    let mut r = answer(StatusCode::OK, to.page.html.clone(), "text/html; charset=utf-8", "no-cache, no-transform");
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, RULES),
        (HeaderName::from_static("cross-origin-opener-policy"), "same-origin"),
        (HeaderName::from_static("permissions-policy"), "camera=(), microphone=(), geolocation=()"),
    ] {
        r.headers_mut().insert(name, HeaderValue::from_static(value));
    }
    r
}

async fn file(State(to): State<Arc<Served>>, Path(name): Path<String>, asked: HeaderMap) -> Response {
    // a page of another version, open since before an update, gets this one's
    let (known, name) = match name.strip_prefix("v-").and_then(|n| n.split_once('/')) {
        Some((version, rest)) => (version == to.page.version, rest),
        None => (false, name.as_str()),
    };
    let Some((bytes, kind)) = to.page.files.get(name) else { return said(StatusCode::NOT_FOUND) };
    let keep = if known { "public, max-age=31536000, immutable, no-transform" } else { "no-cache, no-transform" };
    let small = to.page.small.get(name);
    let takes = asked.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).any(|v| v.trim() == "gzip");
    let mut r = answer(StatusCode::OK, small.filter(|_| takes).unwrap_or(bytes).clone(), kind, keep);
    if small.is_some() {
        r.headers_mut().insert(header::VARY, HeaderValue::from_static("accept-encoding"));
        if takes {
            r.headers_mut().insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        }
    }
    // the page's service worker, which plays films, is for the page at /
    r.headers_mut().insert("service-worker-allowed", HeaderValue::from_static("/"));
    r
}

#[derive(Deserialize)]
struct Span {
    from: u64,
    to: u64,
}

/// The part of a chunk each, in order, for as long as the reader takes them;
/// then the seat is another's.
async fn give(to: Arc<Served>, given: Given, out: mpsc::Sender<Result<Bytes, std::io::Error>>) {
    let Given { account, chunks, mut seat, .. } = given;
    for (chunk, from, end) in chunks {
        let (reading, now) = (to.clone(), to.now());
        let got = tokio::task::spawn_blocking(move || reading.pieces.read(&account, &chunk, from, end, now)).await;
        // an answer short of its length is a failure to every browser
        let piece = got.ok().flatten().map(Bytes::from).ok_or_else(|| std::io::Error::other("no box has it now"));
        let failed = piece.is_err();
        if !matches!(tokio::time::timeout(TAKES, out.send(piece)).await, Ok(Ok(()))) || failed {
            break;
        }
        seat.sent(end - from);
    }
}

async fn pack(
    State(to): State<Arc<Served>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path((id, pack)): Path<(String, String)>,
    Query(span): Query<Span>,
    headers: HeaderMap,
) -> Response {
    // the list is asked for by its name: which pack has it, the box knows
    let pack = if pack == "list" { Some(None) } else { pack.parse().ok().map(Some) };
    let (Some(id), Some(pack)) = (key(&id), pack) else { return said(StatusCode::NOT_FOUND) };
    let proof = headers.get("link-proof").and_then(|p| p.to_str().ok()).and_then(key);
    let opening = headers.get("link-opening").and_then(|p| p.to_str().ok()).and_then(key);
    let serving = to.clone();
    let asked = tokio::task::spawn_blocking(move || {
        let req = Request { id, pack, from: span.from, to: span.to, proof: proof.as_ref(), opening: opening.as_ref(), address: peer.ip() };
        serving.door.serve(&req, serving.now())
    });
    let given = match asked.await {
        Ok(Answer::Bytes(given)) => given,
        Ok(Answer::Nothing) => return said(StatusCode::NOT_FOUND),
        Ok(Answer::Password) => return said(StatusCode::UNAUTHORIZED),
        Ok(Answer::Later(seconds)) => return later(seconds),
        Err(_) => return said(StatusCode::INTERNAL_SERVER_ERROR),
    };
    let (bytes, length): (u64, u64) = (given.chunks.iter().map(|(_, a, b)| b - a).sum(), given.length);
    let (send, mut take) = mpsc::channel(1);
    tokio::spawn(give(to, *given, send));
    // the first piece before the answer starts: with no box to be had, it is
    // said so, and the page asks again
    let Some(Ok(first)) = take.recv().await else { return later(5) };
    let rest = futures_util::stream::unfold(take, |mut take| async { take.recv().await.map(|piece| (piece, take)) });
    let body = futures_util::StreamExt::chain(futures_util::stream::iter([Ok(first)]), rest);
    let mut r = answer(StatusCode::OK, Body::from_stream(body), "application/octet-stream", "no-store, no-transform");
    r.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(bytes));
    // how long the whole pack is: of the list nobody was told
    r.headers_mut().insert("link-length", HeaderValue::from(length));
    // were it ever opened by itself, it is saved and not shown
    r.headers_mut().insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
    r
}

async fn received(slots: &Semaphore, body: Body, most: usize) -> Result<Bytes, Response> {
    let _slot = slots.try_acquire().map_err(|_| later(1))?;
    match tokio::time::timeout(ARRIVE, axum::body::to_bytes(body, most)).await {
        Ok(Ok(bytes)) => Ok(bytes),
        _ => Err(said(StatusCode::BAD_REQUEST)),
    }
}

/// Lets what a stranger still sends run out, kept nowhere, before they are told
/// no: an answer in the middle of it breaks the connection, and the page never
/// hears why. So much, so long and so many at once; past that it breaks.
async fn run_out(slots: &Semaphore, body: Body) {
    let Ok(_slot) = slots.try_acquire() else { return };
    let mut left = MOST_BYTES as usize;
    let mut pieces = body.into_data_stream();
    let all = async {
        while let Some(Ok(piece)) = futures_util::StreamExt::next(&mut pieces).await {
            let Some(n) = left.checked_sub(piece.len()) else { return };
            left = n;
        }
    };
    let _ = tokio::time::timeout(RUN_OUT, all).await;
}

fn refused(why: Refused) -> Response {
    said(match why {
        Refused::Malformed => StatusCode::BAD_REQUEST,
        Refused::Old => StatusCode::CONFLICT,
        Refused::Unknown => StatusCode::NOT_FOUND,
        Refused::Full | Refused::Disk => StatusCode::INSUFFICIENT_STORAGE,
    })
}

type Signed = (Key, Key, Key, [u8; 64]);

/// Whose index, its digest, the member's device that signed for it and how:
/// None for anyone else. Known before a byte is received.
async fn signed_for(to: &Arc<Served>, (account, name): &(String, String), headers: &HeaderMap) -> Option<Signed> {
    signed(to, account, key(name)?, headers).await
}

async fn signed(to: &Arc<Served>, account: &str, name: Key, headers: &HeaderMap) -> Option<Signed> {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let mut signature = [0; 64];
    hex::decode_to_slice(text("link-signature")?, &mut signature).ok()?;
    let (account, by) = (key(account)?, key(text("link-by")?)?);
    let checking = to.clone();
    let known = tokio::task::spawn_blocking(move || checking.asked.sent(&account, &by, &name, &signature, unix())).await;
    matches!(known, Ok(true)).then_some((account, name, by, signature))
}

/// An index a device of the same member sent before.
async fn index_again(State(to): State<Arc<Served>>, Path(path): Path<(String, String)>, headers: HeaderMap) -> Response {
    let Some((account, name, ..)) = signed_for(&to, &path, &headers).await else { return said(StatusCode::NOT_FOUND) };
    match to.door.index_with(&account, &name) {
        Some(bytes) => answer(StatusCode::OK, Body::from(bytes), "application/octet-stream", "no-store"),
        None => said(StatusCode::NOT_FOUND),
    }
}

/// A device's next index: strangers take no place.
async fn index(State(to): State<Arc<Served>>, Path(path): Path<(String, String)>, headers: HeaderMap, body: Body) -> Response {
    let Some((account, _, by, signature)) = signed_for(&to, &path, &headers).await else { return said(StatusCode::NOT_FOUND) };
    let bytes = match received(&to.receiving, body, MOST_INDEX).await {
        Ok(bytes) => bytes,
        Err(r) => return r,
    };
    let staging = to.clone();
    let staged = move || stage(&staging.door, &staging.asked, &account, &by, &bytes, &signature, unix());
    match tokio::task::spawn_blocking(staged).await {
        Ok(Ok(missing)) => axum::Json(missing).into_response(),
        Ok(Err(why)) => refused(why),
        Err(_) => said(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// The parts an index here names: their digest is 256 bits nobody else knows.
async fn parts(State(to): State<Arc<Served>>, Path((account, name)): Path<(String, String)>, body: Body) -> Response {
    let (Some(account), Some(name)) = (key(&account), key(&name)) else { return said(StatusCode::NOT_FOUND) };
    let Some(length) = to.door.parts_len(&account, &name) else { return said(StatusCode::NOT_FOUND) };
    let bytes = match received(&to.receiving, body, length as usize).await {
        Ok(bytes) => bytes,
        Err(r) => return r,
    };
    let taking = to.clone();
    match tokio::task::spawn_blocking(move || taking.door.take_parts(&account, &bytes)).await {
        Ok(Ok(())) => said(StatusCode::NO_CONTENT),
        Ok(Err(why)) => refused(why),
        Err(_) => said(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[derive(Deserialize)]
struct Piece {
    at: u64,
    of: u64,
}

/// A piece of a file someone adds. Nothing that was added is ever answered to
/// a stranger, only how much of their own is here.
async fn add(
    State(to): State<Arc<Served>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path((id, file)): Path<(String, String)>,
    Query(piece): Query<Piece>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (Some(id), Some(file)) = (key(&id), key(&file)) else { return said(StatusCode::NOT_FOUND) };
    let proof = headers.get("link-proof").and_then(|p| p.to_str().ok()).and_then(key);
    let asking = to.clone();
    let leave = tokio::task::spawn_blocking(move || {
        asking.door.adding(&Adding { id, proof: proof.as_ref(), address: peer.ip() }, asking.now())
    });
    let no = |a: Answer| match a {
        Answer::Password => said(StatusCode::UNAUTHORIZED),
        Answer::Later(seconds) => later(seconds),
        _ => said(StatusCode::NOT_FOUND),
    };
    let leave = match leave.await {
        Ok(Ok(leave)) => leave,
        Ok(Err(a)) => {
            run_out(&to.refusing, body).await;
            return no(a);
        }
        Err(_) => return said(StatusCode::INTERNAL_SERVER_ERROR),
    };
    if to.adding.available_permits() == 0 {
        run_out(&to.refusing, body).await;
        return later(1);
    }
    let bytes = match received(&to.adding, body, MOST_BYTES as usize).await {
        Ok(bytes) => bytes,
        Err(r) => return r,
    };
    let taking = to.clone();
    let took = tokio::task::spawn_blocking(move || taking.door.added(leave, &file, (piece.at, piece.of), &bytes, taking.now()));
    let (status, have) = match took.await {
        Ok(Ok(took)) => match took {
            Took::Have(n) => (StatusCode::OK, n),
            Took::From(n) => (StatusCode::CONFLICT, n),
            Took::Busy => return later(1),
            Took::TooLarge => return said(StatusCode::PAYLOAD_TOO_LARGE),
            Took::Full | Took::Disk => return said(StatusCode::INSUFFICIENT_STORAGE),
        },
        Ok(Err(a)) => return no(a),
        Err(_) => return said(StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut r = said(status);
    r.headers_mut().insert("link-have", HeaderValue::from(have));
    r
}

/// What was added and waits, for a device of the member whose links they are.
async fn waits_here(State(to): State<Arc<Served>>, Path(account): Path<String>, headers: HeaderMap) -> Response {
    let Some((account, _, by, _)) = signed(&to, &account, waiting("list"), &headers).await else { return said(StatusCode::NOT_FOUND) };
    let mut r = axum::Json(to.door.inbox.waiting(&account, &by, to.now())).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// Which of a member's links that open so many times were opened, for a device
/// of theirs.
async fn opened(State(to): State<Arc<Served>>, Path(account): Path<String>, headers: HeaderMap) -> Response {
    let Some((account, ..)) = signed(&to, &account, waiting("opened"), &headers).await else { return said(StatusCode::NOT_FOUND) };
    let mut r = axum::Json(to.door.opened(&account)).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

type Added = (String, String, String);

async fn fetch(State(to): State<Arc<Served>>, Path((account, link, file)): Path<Added>, Query(span): Query<Span>, headers: HeaderMap) -> Response {
    let Some((account, _, by, _)) = signed(&to, &account, waiting(&format!("get {link} {file}")), &headers).await else { return said(StatusCode::NOT_FOUND) };
    let (Some(link), Some(file)) = (key(&link), key(&file)) else { return said(StatusCode::NOT_FOUND) };
    let reading = to.clone();
    match tokio::task::spawn_blocking(move || reading.door.inbox.read(&account, &link, &file, &by, (span.from, span.to), reading.now())).await {
        Ok(Ok(bytes)) => answer(StatusCode::OK, Body::from(bytes), "application/octet-stream", "no-store, no-transform"),
        Ok(Err(why)) => refused(why),
        Err(_) => said(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

async fn collected(State(to): State<Arc<Served>>, Path((account, link, file)): Path<Added>, headers: HeaderMap) -> Response {
    let Some((account, ..)) = signed(&to, &account, waiting(&format!("drop {link} {file}")), &headers).await else { return said(StatusCode::NOT_FOUND) };
    let (Some(link), Some(file)) = (key(&link), key(&file)) else { return said(StatusCode::NOT_FOUND) };
    match tokio::task::spawn_blocking(move || to.door.inbox.collected(&account, &link, &file)).await {
        Ok(Ok(())) => said(StatusCode::NO_CONTENT),
        Ok(Err(why)) => refused(why),
        Err(_) => said(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// Serves on `listener` until it fails.
pub async fn run(config: Config, users: Box<dyn Transport>, listener: tokio::net::TcpListener) -> Result<(), String> {
    let held = |what: &str, text: &str| key(text).ok_or_else(|| format!("{what}: not a key of 64 hex digits"));
    let users = Users::new(users, held("fleet", &config.fleet)?, config.admins.clone());
    users.set_names_key(Some(held("names_key", &config.names_key)?));
    let asked = Asked::new(Arc::new(users));
    let from = Box::new(FromBoxes(reading(&config.boxes)?));
    let state = config.state.clone();
    let room = Room { most: config.added_bytes, spare: config.spare_bytes, free: Box::new(move || disk_space(&state).map(|(free, _)| free)) };
    let served = Arc::new(Served {
        page: Page::read(&config.page)?,
        door: Door::new(config.state.clone(), room, Box::new(asked.clone())).map_err(|e| format!("its state: {e}"))?,
        pieces: Pieces::new(config.cache.clone(), config.cache_bytes, config.boxes.len(), from).map_err(|e| format!("its cache: {e}"))?,
        asked,
        receiving: Semaphore::new(RECEIVING),
        adding: Semaphore::new(ADDING),
        refusing: Semaphore::new(ADDING),
        began: Instant::now(),
    });
    let tidying = served.clone();
    let tidy = tokio::spawn(async move {
        loop {
            let to = tidying.clone();
            let _ = tokio::task::spawn_blocking(move || {
                to.door.tidy(to.now());
                to.pieces.keep_only(&to.door.chunks());
            })
            .await;
            tokio::time::sleep(TIDY).await;
        }
    });
    let mut routes = Router::new()
        .route("/", get(page))
        .route("/_/{*name}", get(file))
        .route("/v1/packs/{id}/{pack}", get(pack))
        .route("/v1/index/{account}/{digest}", get(index_again).put(index))
        .route("/v1/parts/{account}/{digest}", put(parts))
        .route("/v1/opened/{account}", get(opened))
        .route("/v1/added/{id}/{file}", put(add))
        .route("/v1/waiting/{account}", get(waits_here))
        .route("/v1/waiting/{account}/{link}/{file}", get(fetch).delete(collected))
        // each handler reads its body itself, to its own limit
        .layer(axum::extract::DefaultBodyLimit::disable())
        .fallback(|| async { said(StatusCode::NOT_FOUND) })
        .with_state(served);
    if config.tunnelled {
        routes = routes.layer(axum::middleware::from_fn(through_tunnel));
    }
    let app = routes.into_make_service_with_connect_info::<SocketAddr>();
    let done = axum::serve(listener, app).await.map_err(|e| e.to_string());
    tidy.abort();
    done
}
